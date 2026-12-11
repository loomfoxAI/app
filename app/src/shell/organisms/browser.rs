//! Browser tabs: a WKWebView (through wry) placed as a child view of the app window, over the
//! tab's content area. GPUI draws the URL bar and the blank page; the web page itself is a
//! native view on top, so it is hidden whenever the tab isn't the one showing or an overlay
//! (menu, dialog) would sit under it.

use std::cell::{Cell, RefCell};
use std::path::PathBuf;
use std::rc::Rc;
use std::time::Duration;

use gpui::{
    App, Bounds, Context, Entity, EventEmitter, FocusHandle, Focusable, Pixels, SharedString, Subscription, Task,
    Window, canvas, div, prelude::*, px,
};

use crate::tokens::brand;
use crate::tokens::theme::ActiveTheme;
use crate::ui::button::{Button, ButtonSize, ButtonVariant};
use crate::ui::input::{InputEvent, TextInput};

const MAX_RECENT: usize = 12;

thread_local! {
    /// URLs opened this run, newest first. Kept in memory only.
    static RECENT: RefCell<Vec<String>> = const { RefCell::new(Vec::new()) };
}

/// What the URL bar's text means: a URL as typed, `http://localhost:PORT` for a bare port,
/// `https://` added to something that looks like a host, and a web search for anything else.
pub fn normalize_url(input: &str) -> Option<String> {
    let text = input.trim();
    if text.is_empty() {
        return None;
    }
    if let Ok(port) = text.parse::<u16>()
        && port > 0
    {
        return Some(format!("http://localhost:{port}"));
    }
    if text.contains("://") || text.starts_with("about:") || text.starts_with("data:") {
        return Some(text.to_string());
    }
    let host = text.split(['/', '?', '#']).next().unwrap_or(text);
    let local = host == "localhost"
        || host.starts_with("localhost:")
        || host.starts_with("127.0.0.1")
        || host.starts_with("0.0.0.0")
        || host.starts_with("[::1]");
    if local {
        return Some(format!("http://{text}"));
    }
    if !text.contains(char::is_whitespace) && host.contains('.') && !host.starts_with('.') && !host.ends_with('.') {
        return Some(format!("https://{text}"));
    }
    let mut query = String::new();
    for byte in text.bytes() {
        match byte {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => query.push(byte as char),
            b' ' => query.push('+'),
            _ => query.push_str(&format!("%{byte:02X}")),
        }
    }
    Some(format!("https://www.google.com/search?q={query}"))
}

/// Whether the web view may load `url`. Pages can't send it to other apps (`vscode:`, `file:`,
/// system settings links): only web pages and in-page content load.
pub fn web_allowed(url: &str) -> bool {
    url::Url::parse(url).is_ok_and(|url| {
        matches!(url.scheme().to_ascii_lowercase().as_str(), "http" | "https" | "about" | "data" | "blob")
    })
}

fn remember(url: &str) {
    RECENT.with(|recent| {
        let mut recent = recent.borrow_mut();
        recent.retain(|old| old != url);
        recent.insert(0, url.to_string());
        recent.truncate(MAX_RECENT);
    });
}

pub fn recent_urls() -> Vec<String> {
    RECENT.with(|recent| recent.borrow().clone())
}

/// What the page reported, written by wry's callbacks and read by a polling task.
#[derive(Default)]
struct PageState {
    title: Option<String>,
    url: Option<String>,
    loading: bool,
    changed: bool,
}

/// The bot a Browser tab belongs to, when one drives it (`loomfox browser`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Driver {
    pub company: PathBuf,
    pub fox: String,
    pub name: String,
    pub task: Option<String>,
}

/// What a bot's tab lets a page do on its own: links and redirects follow the bot's rules.
#[derive(Default)]
struct Guard {
    driver: Option<Driver>,
    /// The site of the last step that opened a page or used an approval, which the pages it
    /// leads to may stay on.
    pass_host: Option<String>,
    /// The last address the page was kept from going to.
    blocked: Option<String>,
}

impl Guard {
    fn allows(&mut self, url: &str) -> bool {
        if !web_allowed(url) {
            return false;
        }
        let Some(driver) = &self.driver else { return true };
        let passed = self
            .pass_host
            .as_deref()
            .is_some_and(|pass| loomfox_core::browser::host_of(url).is_ok_and(|host| host == pass));
        let allowed = passed || loomfox_core::browser::may_go(&driver.company, &driver.fox, url);
        if !allowed {
            self.blocked = Some(url.to_string());
        }
        allowed
    }
}

/// A browser step of the tab's bot that waits for the user (a browser approval).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Asking {
    pub n: u32,
    pub title: String,
    pub detail: String,
    /// The bot waits for the user to sign in on the page.
    pub signs_in: bool,
    /// "Always on this site" can answer it (not paying, not a sign-in).
    pub always: bool,
}

/// What the user chose on the tab's approval strip.
pub enum BrowserEvent {
    Allow(u32),
    Deny(u32),
    /// The user does the step themselves: declined for the bot.
    TakeOver(u32),
    /// Approved, and the bot takes this action on this site from now on without asking.
    Always(u32),
}

impl EventEmitter<BrowserEvent> for BrowserView {}

pub struct BrowserView {
    url_bar: Entity<TextInput>,
    /// The page to show; None shows the blank page.
    url: Option<String>,
    webview: Rc<RefCell<Option<wry::WebView>>>,
    page: Rc<RefCell<PageState>>,
    /// Set by the shell while a menu or dialog is open.
    suppressed: Rc<Cell<bool>>,
    /// Why the page can't be embedded, if it can't.
    error: Rc<RefCell<Option<String>>>,
    guard: Rc<RefCell<Guard>>,
    /// The bot's steps waiting for the user, shown on the strip above the page.
    asking: Vec<Asking>,
    focus: FocusHandle,
    _submit: Subscription,
    _poll: Task<()>,
}

impl BrowserView {
    pub fn new(url: Option<String>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let url = url.filter(|url| web_allowed(url));
        let url_bar = cx.new(|cx| TextInput::new(cx).placeholder("Search or enter address, or a port like 3000"));
        if let Some(url) = &url {
            url_bar.update(cx, |input, cx| input.set_text(url.clone(), window, cx));
        }
        let submit = cx.subscribe_in(&url_bar, window, |this, _, event: &InputEvent, window, cx| {
            if let InputEvent::Submit(text) = event
                && let Some(url) = normalize_url(text)
            {
                // The user may take a bot's tab anywhere by typing the address.
                this.pass_host(loomfox_core::browser::host_of(&url).ok());
                this.navigate(url, window, cx);
            }
        });
        let page = Rc::new(RefCell::new(PageState::default()));
        let poll_page = page.clone();
        let poll = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(300)).await;
                let changed = std::mem::take(&mut poll_page.borrow_mut().changed);
                if changed && std::env::var_os("LOOMFOX_LOG_PAGES").is_some() {
                    let page = poll_page.borrow();
                    eprintln!("loomfox: page {:?} title {:?} loading={}", page.url, page.title, page.loading);
                }
                if changed {
                    let url = poll_page.borrow().url.clone();
                    let alive = this.update_in(cx, |this, window, cx| {
                        if let Some(url) = url
                            && Some(&url) != this.url.as_ref()
                            && !url.starts_with("about:")
                        {
                            this.url = Some(url.clone());
                            remember(&url);
                            if !this.url_bar.read(cx).is_focused(window) {
                                this.url_bar.update(cx, |input, cx| input.set_text(url, window, cx));
                            }
                        }
                        cx.notify();
                    });
                    if alive.is_err() {
                        break;
                    }
                }
            }
        });
        if let Some(url) = &url {
            remember(url);
        }
        Self {
            url_bar,
            url,
            webview: Rc::default(),
            page,
            suppressed: Rc::default(),
            error: Rc::default(),
            guard: Rc::default(),
            asking: Vec::new(),
            focus: cx.focus_handle(),
            _submit: submit,
            _poll: poll,
        }
    }

    /// A Browser tab a bot drives: links and redirects in it follow the bot's browser rules.
    pub fn for_bot(driver: Driver, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let view = Self::new(None, window, cx);
        view.guard.borrow_mut().driver = Some(driver);
        view
    }

    pub fn set_asking(&mut self, asking: Vec<Asking>, cx: &mut Context<Self>) {
        if self.asking != asking {
            self.asking = asking;
            cx.notify();
        }
    }

    pub fn driver(&self) -> Option<Driver> {
        self.guard.borrow().driver.clone()
    }

    /// The task the bot browses for now (its approvals open sites for that task).
    pub fn set_task(&self, task: Option<String>) {
        if let Some(driver) = self.guard.borrow_mut().driver.as_mut() {
            driver.task = task;
        }
    }

    /// Lets the page go to `host` (redirects of a step the rules allowed), until the next step.
    pub fn pass_host(&self, host: Option<String>) {
        self.guard.borrow_mut().pass_host = host;
    }

    /// The address the page was last kept from going to, cleared.
    pub fn take_blocked(&self) -> Option<String> {
        self.guard.borrow_mut().blocked.take()
    }

    pub fn page_url(&self) -> Option<String> {
        self.page.borrow().url.clone().filter(|url| !url.is_empty()).or_else(|| self.url.clone())
    }

    pub fn loading(&self) -> bool {
        self.page.borrow().loading
    }

    pub fn embed_error(&self) -> Option<String> {
        self.error.borrow().clone()
    }

    /// Runs `js` in the page; its result comes as JSON on the receiver. None without a page.
    pub fn eval(&self, js: &str) -> Option<async_channel::Receiver<String>> {
        let (send, receive) = async_channel::bounded(1);
        let webview = self.webview.borrow();
        webview
            .as_ref()?
            .evaluate_script_with_callback(js, move |result| {
                let _ = send.try_send(result);
            })
            .ok()?;
        Some(receive)
    }

    /// Builds the native page hidden if this tab hasn't shown yet, so a bot can use a tab it
    /// isn't looking at. It shows when the tab is next drawn.
    pub fn ensure_webview(&self, window: &mut Window) {
        let Some(url) = self.url.clone() else { return };
        if self.webview.borrow().is_some() {
            return;
        }
        let bounds = Bounds::new(gpui::point(px(0.0), px(0.0)), gpui::size(px(1280.0), px(800.0)));
        Self::place(bounds, &url, &self.webview, &self.page, &self.error, &self.guard, window);
        self.hide();
    }

    pub fn title(&self) -> String {
        let title = self.page_title();
        match self.guard.borrow().driver.as_ref() {
            Some(driver) => format!("{} · {title}", driver.name),
            None => title,
        }
    }

    fn page_title(&self) -> String {
        let page = self.page.borrow();
        if let Some(title) = page.title.as_ref().filter(|title| !title.trim().is_empty()) {
            return title.clone();
        }
        match &self.url {
            Some(url) => url.split("://").nth(1).unwrap_or(url).trim_end_matches('/').to_string(),
            None => "New tab".into(),
        }
    }

    pub fn navigate(&mut self, url: String, window: &mut Window, cx: &mut Context<Self>) {
        if !web_allowed(&url) {
            self.url_bar.update(cx, |input, cx| input.set_invalid(true, cx));
            return;
        }
        self.url_bar.update(cx, |input, cx| input.set_invalid(false, cx));
        remember(&url);
        self.url = Some(url.clone());
        {
            let mut page = self.page.borrow_mut();
            page.title = None;
            page.loading = true;
        }
        if let Some(webview) = self.webview.borrow().as_ref() {
            let _ = webview.load_url(&url);
        }
        self.url_bar.update(cx, |input, cx| input.set_text(url, window, cx));
        cx.notify();
    }

    pub fn script(&self, js: &str) {
        if let Some(webview) = self.webview.borrow().as_ref() {
            let _ = webview.evaluate_script(js);
        }
    }

    fn reload(&self) {
        if let Some(webview) = self.webview.borrow().as_ref() {
            let _ = webview.reload();
        }
    }

    /// Hides the native page. The tab's canvas shows it again when it next paints.
    pub fn hide(&self) {
        if let Some(webview) = self.webview.borrow().as_ref() {
            let _ = webview.set_visible(false);
        }
    }

    pub fn set_suppressed(&self, suppressed: bool) {
        self.suppressed.set(suppressed);
        if suppressed {
            self.hide();
        }
    }

    pub fn focus_handle(&self, cx: &App) -> FocusHandle {
        if self.url.is_none() { self.url_bar.read(cx).focus_handle(cx) } else { self.focus.clone() }
    }

    /// The native view's frame for `bounds`, built on first use.
    fn place(
        bounds: Bounds<Pixels>,
        url: &str,
        slot: &Rc<RefCell<Option<wry::WebView>>>,
        page: &Rc<RefCell<PageState>>,
        error: &Rc<RefCell<Option<String>>>,
        guard: &Rc<RefCell<Guard>>,
        window: &mut Window,
    ) {
        let rect = wry::Rect {
            position: wry::dpi::LogicalPosition::new(f64::from(bounds.origin.x), f64::from(bounds.origin.y)).into(),
            size: wry::dpi::LogicalSize::new(f64::from(bounds.size.width), f64::from(bounds.size.height)).into(),
        };
        if let Some(webview) = slot.borrow().as_ref() {
            let _ = webview.set_bounds(rect);
            let _ = webview.set_visible(true);
            return;
        }
        if error.borrow().is_some() {
            return;
        }
        let title_page = page.clone();
        let load_page = page.clone();
        let guard = guard.clone();
        let built = wry::WebViewBuilder::new()
            .with_url(url)
            .with_bounds(rect)
            .with_navigation_handler(move |url| guard.borrow_mut().allows(&url))
            .with_document_title_changed_handler(move |title| {
                let mut page = title_page.borrow_mut();
                page.title = Some(title);
                page.changed = true;
            })
            .with_on_page_load_handler(move |event, url| {
                let mut page = load_page.borrow_mut();
                page.loading = matches!(event, wry::PageLoadEvent::Started);
                page.url = Some(url);
                page.changed = true;
            })
            .build_as_child(window);
        match built {
            Ok(webview) => {
                if std::env::var_os("LOOMFOX_LOG_PAGES").is_some() {
                    eprintln!("loomfox: web view embedded at {bounds:?}, frame {:?}", webview.bounds().ok());
                }
                *slot.borrow_mut() = Some(webview);
            },
            Err(failure) => {
                let message = format!("Couldn't embed a web view: {failure}");
                if std::env::var_os("LOOMFOX_LOG_PAGES").is_some() {
                    eprintln!("loomfox: {message}");
                }
                *error.borrow_mut() = Some(message);
            },
        }
    }
}

impl BrowserView {
    /// Above a bot's page: whose tab it is, and its first step waiting for you with Allow once,
    /// Always on this site, Take over and Deny.
    fn strip(&self, driver: &Driver, theme: &crate::tokens::theme::Theme, cx: &mut Context<Self>) -> gpui::AnyElement {
        let bar = div().flex_none().px_3().py_1p5().flex().items_center().gap_2().border_b_1().border_color(theme.border).text_xs();
        let Some(first) = self.asking.first() else {
            return bar
                .text_color(theme.muted_foreground)
                .child(format!("{}'s browser. Links and redirects follow its browser rules.", driver.name))
                .into_any_element();
        };
        let n = first.n;
        let more = self.asking.len() - 1;
        let small = |id: &'static str, label: &'static str, variant: ButtonVariant| {
            Button::new(id, label).variant(variant).size(ButtonSize::Xs)
        };
        bar.bg(brand::fox_orange().opacity(0.12))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_col()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .truncate()
                            .child(format!("{} asks: {} (#{n})", driver.name, first.title)),
                    )
                    .when(!first.detail.is_empty() || more > 0, |this| {
                        let mut line = first.detail.clone();
                        if more > 0 {
                            if !line.is_empty() {
                                line.push_str(" · ");
                            }
                            line.push_str(&format!("{more} more waiting"));
                        }
                        this.child(div().truncate().text_color(theme.muted_foreground).child(line))
                    }),
            )
            .child(
                small("web-ask-deny", "Deny", ButtonVariant::Ghost)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(BrowserEvent::Deny(n)))),
            )
            .when(!first.signs_in, |this| {
                this.child(
                    small("web-ask-take", "Take over", ButtonVariant::Outline)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(BrowserEvent::TakeOver(n)))),
                )
            })
            .when(first.always, |this| {
                this.child(
                    small("web-ask-always", "Always on this site", ButtonVariant::Outline)
                        .on_click(cx.listener(move |_, _, _, cx| cx.emit(BrowserEvent::Always(n)))),
                )
            })
            .child(
                small("web-ask-allow", if first.signs_in { "I signed in" } else { "Allow once" }, ButtonVariant::Default)
                    .on_click(cx.listener(move |_, _, _, cx| cx.emit(BrowserEvent::Allow(n)))),
            )
            .into_any_element()
    }
}

impl Drop for BrowserView {
    fn drop(&mut self) {
        self.hide();
    }
}

impl Focusable for BrowserView {
    fn focus_handle(&self, _cx: &App) -> FocusHandle {
        self.focus.clone()
    }
}

impl Render for BrowserView {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let nav = |id: &'static str, label: &'static str| {
            Button::new(id, label).variant(ButtonVariant::Ghost).size(ButtonSize::Sm)
        };
        let loading = self.page.borrow().loading;
        let toolbar = div()
            .flex_none()
            .h(px(40.0))
            .px_2()
            .flex()
            .items_center()
            .gap_1()
            .border_b_1()
            .border_color(theme.border)
            .child(nav("web-back", "←").on_click(cx.listener(|this, _, _, _| this.script("history.back()"))))
            .child(nav("web-forward", "→").on_click(cx.listener(|this, _, _, _| this.script("history.forward()"))))
            .child(nav("web-reload", if loading { "×" } else { "↻" }).on_click(cx.listener(|this, _, _, _| {
                if this.page.borrow().loading {
                    this.script("window.stop()");
                } else {
                    this.reload();
                }
            })))
            .child(div().flex_1().min_w_0().child(self.url_bar.clone()));
        let body = match self.url.clone() {
            None => {
                self.hide();
                let recent = recent_urls();
                div()
                    .id("web-blank")
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .p_8()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(div().pb_2().text_base().font_weight(gpui::FontWeight::SEMIBOLD).child("New tab"))
                    .child(
                        div()
                            .pb_4()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child("Type an address, a search, or just a port number (3000 opens localhost:3000)."),
                    )
                    .when(!recent.is_empty(), |this| {
                        this.child(div().pb_1().text_xs().text_color(theme.muted_foreground).child("Recent"))
                    })
                    .children(recent.into_iter().enumerate().map(|(ix, url)| {
                        let open = url.clone();
                        div()
                            .id(("web-recent", ix))
                            .max_w(px(560.0))
                            .h(px(30.0))
                            .px_2()
                            .flex()
                            .items_center()
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .hover(|style| style.bg(theme.accent))
                            .text_sm()
                            .truncate()
                            .on_click(cx.listener(move |this, _, window, cx| this.navigate(open.clone(), window, cx)))
                            .child(SharedString::from(url))
                    }))
                    .into_any_element()
            },
            Some(url) => {
                let slot = self.webview.clone();
                let page = self.page.clone();
                let error = self.error.clone();
                let guard = self.guard.clone();
                let suppressed = self.suppressed.clone();
                let failure = self.error.borrow().clone();
                div()
                    .flex_1()
                    .min_h_0()
                    .relative()
                    .child(
                        canvas(
                            |_, _, _| {},
                            move |bounds, _, window, _| {
                                if suppressed.get() {
                                    if let Some(webview) = slot.borrow().as_ref() {
                                        let _ = webview.set_visible(false);
                                    }
                                    return;
                                }
                                Self::place(bounds, &url, &slot, &page, &error, &guard, window);
                            },
                        )
                        .size_full(),
                    )
                    .when_some(failure, |this, failure| {
                        this.child(
                            div()
                                .absolute()
                                .inset_0()
                                .p_8()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(failure),
                        )
                    })
                    .into_any_element()
            },
        };
        let strip = self.guard.borrow().driver.clone().map(|driver| self.strip(&driver, &theme, cx));
        div()
            .track_focus(&self.focus)
            .flex_1()
            .min_h_0()
            .min_w_0()
            .flex()
            .flex_col()
            .bg(theme.background)
            .children(strip)
            .child(toolbar)
            .child(body)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_what_the_url_bar_gets() {
        assert_eq!(normalize_url("3000").as_deref(), Some("http://localhost:3000"));
        assert_eq!(normalize_url(" localhost:5173/app ").as_deref(), Some("http://localhost:5173/app"));
        assert_eq!(normalize_url("example.com").as_deref(), Some("https://example.com"));
        assert_eq!(normalize_url("https://x.dev/a?b=1").as_deref(), Some("https://x.dev/a?b=1"));
        assert_eq!(normalize_url("rust gpui").as_deref(), Some("https://www.google.com/search?q=rust+gpui"));
        assert_eq!(normalize_url("c++").as_deref(), Some("https://www.google.com/search?q=c%2B%2B"));
        assert_eq!(normalize_url("   "), None);
        assert_eq!(normalize_url("0").as_deref(), Some("https://www.google.com/search?q=0"));
    }

    #[test]
    fn a_bots_tab_goes_only_where_its_rules_allow() {
        use loomfox_core::fox::{NewFox, create_fox};
        let dir = tempfile::tempdir().unwrap();
        let company = dir.path().join("acme");
        std::fs::create_dir_all(company.join("foxes")).unwrap();
        create_fox(&company, &NewFox { name: "rae".into(), role: "researcher".into(), ..NewFox::default() }).unwrap();
        loomfox_core::browser::add_site(&company, "rae", "shop.example.com").unwrap();

        let mut mine = Guard::default();
        assert!(mine.allows("https://other.example.org/"), "a tab the user drives goes anywhere on the web");
        assert!(!mine.allows("file:///etc/passwd"));

        let driver = Driver { company, fox: "rae".into(), name: "Rae".into(), task: None };
        let mut bots = Guard { driver: Some(driver), ..Guard::default() };
        assert!(bots.allows("https://shop.example.com/kilns"));
        assert!(bots.allows("about:blank"));
        assert!(!bots.allows("https://other.example.org/login"));
        assert_eq!(bots.blocked.take().as_deref(), Some("https://other.example.org/login"));
        bots.pass_host = Some("other.example.org".into());
        assert!(bots.allows("https://other.example.org/next"), "a step the rules let through keeps its redirects");
        assert!(!bots.allows("file:///etc/passwd"));
    }

    #[test]
    fn the_web_view_loads_only_web_pages() {
        assert!(web_allowed("https://example.com"));
        assert!(web_allowed("HTTP://localhost:3000"));
        assert!(web_allowed("about:blank"));
        for refused in ["file:///etc/passwd", "vscode://file/x", "javascript:alert(1)", "x-apple.systempreferences:x"] {
            assert!(!web_allowed(refused), "{refused}");
        }
    }
}
