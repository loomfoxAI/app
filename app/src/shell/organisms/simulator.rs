//! Mobile tabs: an iOS Simulator device through `xcrun simctl`. The tab lists the devices,
//! boots the one picked, and shows its screen by polling `simctl io <udid> screenshot`. simctl
//! has no way to send taps, so input goes through the Simulator app ("Open in Simulator").

use std::sync::Arc;
use std::time::Duration;

use gpui::{
    App, Context, FocusHandle, Focusable, ImageSource, ObjectFit, RenderImage, SharedString, Task, Window, div, img,
    prelude::*, px,
};
use serde_json::Value;

use crate::tokens::theme::ActiveTheme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};

/// Time between screen captures. Each capture also waits for the previous one to finish.
const FRAME_INTERVAL: Duration = Duration::from_millis(250);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Device {
    pub udid: String,
    pub name: String,
    /// "iOS 18.6"
    pub runtime: String,
    pub booted: bool,
}

/// The available devices in `xcrun simctl list devices available --json`, booted first, then
/// by runtime (newest first) and name.
pub fn parse_devices(json: &str) -> Vec<Device> {
    let Ok(value) = serde_json::from_str::<Value>(json) else { return Vec::new() };
    let Some(runtimes) = value.get("devices").and_then(Value::as_object) else { return Vec::new() };
    let mut devices = Vec::new();
    for (runtime, list) in runtimes {
        // com.apple.CoreSimulator.SimRuntime.iOS-18-6 → iOS 18.6
        let short = runtime.rsplit('.').next().unwrap_or(runtime);
        let runtime = match short.split_once('-') {
            Some((os, version)) => format!("{os} {}", version.replace('-', ".")),
            None => short.to_string(),
        };
        for device in list.as_array().into_iter().flatten() {
            if device.get("isAvailable").and_then(Value::as_bool) == Some(false) {
                continue;
            }
            let field = |key: &str| device.get(key).and_then(Value::as_str).unwrap_or_default().to_string();
            devices.push(Device {
                udid: field("udid"),
                name: field("name"),
                runtime: runtime.clone(),
                booted: field("state") == "Booted",
            });
        }
    }
    devices.sort_by(|a, b| {
        b.booted
            .cmp(&a.booted)
            .then_with(|| version_key(&b.runtime).cmp(&version_key(&a.runtime)))
            .then(a.name.cmp(&b.name))
    });
    devices
}

fn version_key(runtime: &str) -> (String, Vec<u32>) {
    let (os, version) = runtime.split_once(' ').unwrap_or((runtime, ""));
    (os.to_string(), version.split('.').filter_map(|part| part.parse().ok()).collect())
}

fn simctl(args: &[&str]) -> Result<Vec<u8>, String> {
    let output = loomfox_core::platform::command("xcrun").arg("simctl").args(args).output().map_err(|error| error.to_string())?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_string())
    }
}

/// One screen capture as PNG bytes. simctl's `-` (stdout) target is taken as a file name in
/// the working directory, so it writes to a temp file and reads that back.
fn capture(udid: &str) -> Result<Vec<u8>, String> {
    let path = std::env::temp_dir().join(format!("loomfox-sim-{}-{udid}.png", std::process::id()));
    let target = path.to_string_lossy().to_string();
    let result = simctl(&["io", udid, "screenshot", "--type=png", &target])
        .and_then(|_| std::fs::read(&path).map_err(|error| error.to_string()));
    let _ = std::fs::remove_file(&path);
    result
}

/// A PNG as the BGRA image GPUI draws.
fn decode(png: &[u8]) -> Option<Arc<RenderImage>> {
    let mut rgba = image::load_from_memory_with_format(png, image::ImageFormat::Png).ok()?.into_rgba8();
    for pixel in rgba.pixels_mut() {
        pixel.0.swap(0, 2);
    }
    Some(Arc::new(RenderImage::new(vec![image::Frame::new(rgba)])))
}

pub struct SimulatorView {
    devices: Option<Vec<Device>>,
    device: Option<Device>,
    /// The tab booted the device, so it shuts it down when closed.
    booted_here: bool,
    frame: Option<Arc<RenderImage>>,
    /// Frames replaced since the last paint, to free from the GPU.
    stale: Vec<Arc<RenderImage>>,
    status: Option<String>,
    focus: FocusHandle,
    _poll: Option<Task<()>>,
}

impl SimulatorView {
    pub fn new(cx: &mut Context<Self>) -> Self {
        cx.spawn(async move |this, cx| {
            let json =
                cx.background_executor().spawn(async { simctl(&["list", "devices", "available", "--json"]) }).await;
            let _ = this.update(cx, |this, cx| {
                match json {
                    Ok(json) => this.devices = Some(parse_devices(&String::from_utf8_lossy(&json))),
                    Err(error) => {
                        this.devices = Some(Vec::new());
                        this.status = Some(format!("xcrun simctl failed: {error}"));
                    },
                }
                cx.notify();
            });
        })
        .detach();
        Self {
            devices: None,
            device: None,
            booted_here: false,
            frame: None,
            stale: Vec::new(),
            status: None,
            focus: cx.focus_handle(),
            _poll: None,
        }
    }

    pub fn title(&self) -> String {
        self.device.as_ref().map(|device| device.name.clone()).unwrap_or_else(|| "Mobile".into())
    }

    /// Boots `device` if needed, then shows its screen.
    pub fn choose(&mut self, device: Device, cx: &mut Context<Self>) {
        let udid = device.udid.clone();
        let needs_boot = !device.booted;
        self.status = Some(if needs_boot { format!("Booting {}…", device.name) } else { "Connecting…".into() });
        self.device = Some(device);
        self.booted_here = needs_boot;
        cx.notify();
        self._poll = Some(cx.spawn(async move |this, cx| {
            if needs_boot {
                let boot_udid = udid.clone();
                let booted = cx
                    .background_executor()
                    .spawn(async move { simctl(&["bootstatus", &boot_udid, "-b"]).map(|_| ()) })
                    .await;
                if let Err(error) = booted {
                    let _ = this.update(cx, |this, cx| {
                        this.status = Some(format!("Couldn't boot: {error}"));
                        this.booted_here = false;
                        cx.notify();
                    });
                    return;
                }
            }
            loop {
                let shot_udid = udid.clone();
                let shot = cx.background_executor().spawn(async move { capture(&shot_udid) }).await;
                let frame = match &shot {
                    Ok(png) => decode(png),
                    Err(_) => None,
                };
                let alive = this.update(cx, |this, cx| {
                    match (frame, shot) {
                        (Some(frame), _) => {
                            if let Some(old) = this.frame.replace(frame) {
                                this.stale.push(old);
                            }
                            this.status = None;
                        },
                        (None, Err(error)) => this.status = Some(format!("No screen yet: {error}")),
                        (None, Ok(_)) => this.status = Some("Couldn't read the screen image.".into()),
                    }
                    cx.notify();
                });
                if alive.is_err() {
                    break;
                }
                cx.background_executor().timer(FRAME_INTERVAL).await;
            }
        }));
    }

    #[cfg(feature = "screenshot")]
    pub fn choose_named(&mut self, needle: &str, cx: &mut Context<Self>) -> Option<String> {
        let device = self.devices.as_ref()?.iter().find(|device| device.name.contains(needle))?.clone();
        let name = device.name.clone();
        self.choose(device, cx);
        Some(name)
    }

    fn run(&mut self, args: Vec<String>, cx: &mut Context<Self>) {
        cx.spawn(async move |this, cx| {
            let result = cx
                .background_executor()
                .spawn(async move {
                    let args: Vec<&str> = args.iter().map(String::as_str).collect();
                    simctl(&args)
                })
                .await;
            if let Err(error) = result {
                let _ = this.update(cx, |this, cx| {
                    this.status = Some(error);
                    cx.notify();
                });
            }
        })
        .detach();
    }

    fn open_in_simulator(&self) {
        if let Some(device) = &self.device {
            let _ =
                loomfox_core::platform::command("open").args(["-a", "Simulator", "--args", "-CurrentDeviceUDID", &device.udid]).spawn();
        }
    }

    fn save_screenshot(&mut self, cx: &mut Context<Self>) {
        let Some(device) = &self.device else { return };
        let home = std::env::var("HOME").unwrap_or_default();
        let stamp = chrono_stamp();
        let path = format!("{home}/Desktop/{} {stamp}.png", device.name);
        self.status = Some(format!("Saved to {}", crate::shell::display_path(std::path::Path::new(&path))));
        self.run(vec!["io".into(), device.udid.clone(), "screenshot".into(), path], cx);
        cx.notify();
    }

    fn back_to_list(&mut self, cx: &mut Context<Self>) {
        self.shut_down_if_ours();
        self._poll = None;
        self.device = None;
        if let Some(frame) = self.frame.take() {
            self.stale.push(frame);
        }
        self.status = None;
        cx.notify();
    }

    fn shut_down_if_ours(&mut self) {
        if self.booted_here
            && let Some(device) = &self.device
        {
            let udid = device.udid.clone();
            std::thread::spawn(move || simctl(&["shutdown", &udid]));
            self.booted_here = false;
        }
    }
}

/// Seconds since the epoch, for file names; no date crate needed.
fn chrono_stamp() -> String {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|elapsed| elapsed.as_secs().to_string())
        .unwrap_or_default()
}

impl Drop for SimulatorView {
    fn drop(&mut self) {
        self.shut_down_if_ours();
    }
}

impl Focusable for SimulatorView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for SimulatorView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        for old in self.stale.drain(..) {
            cx.drop_image(old, Some(window));
        }
        let theme = cx.theme().clone();
        let root = div().track_focus(&self.focus).flex_1().min_h_0().min_w_0().flex().flex_col().bg(theme.background);
        let Some(device) = self.device.clone() else {
            let list: Vec<_> = match &self.devices {
                None => vec![
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child("Looking for simulators…")
                        .into_any_element(),
                ],
                Some(devices) if devices.is_empty() => vec![
                    div()
                        .text_sm()
                        .text_color(theme.muted_foreground)
                        .child(
                            self.status
                                .clone()
                                .unwrap_or_else(|| "No simulators. Add one in Xcode → Settings → Platforms.".into()),
                        )
                        .into_any_element(),
                ],
                Some(devices) => devices
                    .iter()
                    .enumerate()
                    .map(|(ix, device)| {
                        let pick = device.clone();
                        div()
                            .id(("sim-device", ix))
                            .h(px(34.0))
                            .px_3()
                            .flex()
                            .items_center()
                            .gap_3()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.accent))
                            .on_click(cx.listener(move |this, _, _, cx| this.choose(pick.clone(), cx)))
                            .child(div().flex_1().text_sm().child(device.name.clone()))
                            .child(div().text_xs().text_color(theme.muted_foreground).child(device.runtime.clone()))
                            .child(
                                div()
                                    .w(px(56.0))
                                    .text_xs()
                                    .text_color(if device.booted {
                                        crate::tokens::brand::success()
                                    } else {
                                        theme.muted_foreground
                                    })
                                    .child(if device.booted { "Booted" } else { "Off" }),
                            )
                            .into_any_element()
                    })
                    .collect(),
            };
            return root.child(
                div().id("sim-list").flex_1().min_h_0().overflow_y_scroll().p_6().child(
                    div()
                        .max_w(px(560.0))
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(
                            div().pb_2().text_base().font_weight(gpui::FontWeight::SEMIBOLD).child("Pick a simulator"),
                        )
                        .child(
                            div()
                                .pb_3()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("A device that is off is booted, and shut down again when this tab closes."),
                        )
                        .children(list),
                ),
            );
        };
        let button = |id: &'static str, label: &'static str| {
            Button::new(id, label).variant(ButtonVariant::Ghost).size(ButtonSize::Sm)
        };
        let toolbar = div()
            .flex_none()
            .h(px(36.0))
            .px_3()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(theme.border)
            .child(div().pr_2().text_sm().child(format!("{} · {}", device.name, device.runtime)))
            .child(
                button("sim-open", "Open in Simulator").on_click(cx.listener(|this, _, _, _| this.open_in_simulator())),
            )
            .child(button("sim-light", "Light").on_click(cx.listener(move |this, _, _, cx| {
                if let Some(device) = &this.device {
                    let udid = device.udid.clone();
                    this.run(vec!["ui".into(), udid, "appearance".into(), "light".into()], cx);
                }
            })))
            .child(button("sim-dark", "Dark").on_click(cx.listener(move |this, _, _, cx| {
                if let Some(device) = &this.device {
                    let udid = device.udid.clone();
                    this.run(vec!["ui".into(), udid, "appearance".into(), "dark".into()], cx);
                }
            })))
            .child(button("sim-shot", "Screenshot").on_click(cx.listener(|this, _, _, cx| this.save_screenshot(cx))))
            .child(div().flex_1())
            .when_some(self.status.clone(), |this, status| {
                this.child(div().text_xs().text_color(theme.muted_foreground).truncate().child(status))
            })
            .child(button("sim-devices", "Devices").on_click(cx.listener(|this, _, _, cx| this.back_to_list(cx))));
        let screen = match &self.frame {
            Some(frame) => div()
                .h_full()
                .max_w_full()
                .aspect_ratio({
                    // Width over height of the screen, plus the bezel's padding.
                    let size = frame.size(0);
                    (size.width.0 as f32 + 60.0) / (size.height.0 as f32 + 60.0).max(1.0)
                })
                .p(px(10.0))
                .rounded(px(44.0))
                .bg(gpui::black())
                .border_2()
                .border_color(theme.border)
                .child(
                    img(ImageSource::Render(frame.clone()))
                        .size_full()
                        .rounded(px(34.0))
                        .object_fit(ObjectFit::Contain),
                )
                .into_any_element(),
            None => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(SharedString::from("Waiting for the screen…"))
                .into_any_element(),
        };
        root.child(toolbar).child(
            div()
                .flex_1()
                .min_h_0()
                .p_6()
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .gap_3()
                .child(div().flex_1().min_h_0().flex().justify_center().child(screen))
                .child(
                    div()
                        .flex_none()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child("Live screen, about 4 frames a second. Taps and typing: use Open in Simulator."),
                ),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_simctl_devices() {
        let json = r#"{"devices":{
            "com.apple.CoreSimulator.SimRuntime.iOS-17-5":[{"udid":"A","name":"iPhone 15 Pro","state":"Booted","isAvailable":true}],
            "com.apple.CoreSimulator.SimRuntime.iOS-18-6":[
                {"udid":"B","name":"iPhone 16 Pro","state":"Shutdown","isAvailable":true},
                {"udid":"C","name":"iPad Air","state":"Shutdown","isAvailable":false}]}}"#;
        let devices = parse_devices(json);
        assert_eq!(devices.len(), 2);
        assert_eq!(
            devices[0],
            Device { udid: "A".into(), name: "iPhone 15 Pro".into(), runtime: "iOS 17.5".into(), booted: true }
        );
        assert_eq!(devices[1].runtime, "iOS 18.6");
        assert!(parse_devices("not json").is_empty());
    }
}
