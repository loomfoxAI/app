//! Terminal colors (named, 256-indexed and truecolor) resolved against a palette.

use alacritty_terminal::vte::ansi::{Color, NamedColor};

/// An 8-bit-per-channel color.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rgb {
    pub r: u8,
    pub g: u8,
    pub b: u8,
}

pub const fn rgb(hex: u32) -> Rgb {
    Rgb { r: (hex >> 16) as u8, g: (hex >> 8) as u8, b: hex as u8 }
}

/// A cell color before it meets a palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum TermColor {
    Foreground,
    Background,
    /// 0-15 are the ANSI colors, 16-231 the 6x6x6 cube, 232-255 the gray ramp.
    Indexed(u8),
    Rgb(Rgb),
    /// A named color drawn at reduced intensity (SGR 2 on a palette color).
    Dim(u8),
    DimForeground,
}

impl From<Color> for TermColor {
    fn from(color: Color) -> Self {
        match color {
            Color::Spec(spec) => TermColor::Rgb(Rgb { r: spec.r, g: spec.g, b: spec.b }),
            Color::Indexed(index) => TermColor::Indexed(index),
            Color::Named(named) => match named {
                NamedColor::Foreground | NamedColor::BrightForeground | NamedColor::Cursor => TermColor::Foreground,
                NamedColor::Background => TermColor::Background,
                NamedColor::DimForeground => TermColor::DimForeground,
                NamedColor::DimBlack => TermColor::Dim(0),
                NamedColor::DimRed => TermColor::Dim(1),
                NamedColor::DimGreen => TermColor::Dim(2),
                NamedColor::DimYellow => TermColor::Dim(3),
                NamedColor::DimBlue => TermColor::Dim(4),
                NamedColor::DimMagenta => TermColor::Dim(5),
                NamedColor::DimCyan => TermColor::Dim(6),
                NamedColor::DimWhite => TermColor::Dim(7),
                // Black..BrightWhite are 0..15.
                other => TermColor::Indexed(other as u8),
            },
        }
    }
}

/// The colors a terminal is drawn with.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Palette {
    pub foreground: Rgb,
    pub background: Rgb,
    pub cursor: Rgb,
    pub selection: Rgb,
    /// Black, red, green, yellow, blue, magenta, cyan, white, then the bright eight.
    pub ansi: [Rgb; 16],
}

impl Palette {
    /// The Loomfox brandbook: night background, chalk text, fox orange and apricot for the
    /// warm hues, the brand's green for success.
    pub fn loomfox() -> Self {
        Self {
            foreground: rgb(0xf6f5f4),
            background: rgb(0x0b0b0c),
            cursor: rgb(0xff9a4b),
            selection: rgb(0x3a2a1e),
            ansi: [
                rgb(0x1c1c1f), // black
                rgb(0xff6467), // red
                rgb(0x7ad9a0), // green
                rgb(0xff9a4b), // yellow: fox orange
                rgb(0x7aa7ff), // blue
                rgb(0xc792ea), // magenta
                rgb(0x6fd3d3), // cyan
                rgb(0xd8d7d5), // white
                rgb(0x6b6a70), // bright black
                rgb(0xff8a8c), // bright red
                rgb(0x9ee8bb), // bright green
                rgb(0xffc28c), // bright yellow: apricot
                rgb(0xa3c2ff), // bright blue
                rgb(0xdcb6f2), // bright magenta
                rgb(0x96e3e3), // bright cyan
                rgb(0xf6f5f4), // bright white: chalk
            ],
        }
    }

    pub fn resolve(&self, color: TermColor) -> Rgb {
        match color {
            TermColor::Foreground => self.foreground,
            TermColor::Background => self.background,
            TermColor::Rgb(rgb) => rgb,
            TermColor::Indexed(index) => self.indexed(index),
            TermColor::Dim(index) => dim(self.ansi[index as usize % 16]),
            TermColor::DimForeground => dim(self.foreground),
        }
    }

    /// xterm's 256-color table, with the first 16 from this palette.
    pub fn indexed(&self, index: u8) -> Rgb {
        match index {
            0..=15 => self.ansi[index as usize],
            16..=231 => {
                let n = index - 16;
                let level = |v: u8| if v == 0 { 0 } else { 55 + v * 40 };
                Rgb { r: level(n / 36), g: level((n / 6) % 6), b: level(n % 6) }
            },
            232..=255 => {
                let gray = 8 + (index - 232) * 10;
                Rgb { r: gray, g: gray, b: gray }
            },
        }
    }
}

/// Two thirds of the intensity, as most terminals draw SGR 2.
fn dim(color: Rgb) -> Rgb {
    let scale = |v: u8| (v as u16 * 2 / 3) as u8;
    Rgb { r: scale(color.r), g: scale(color.g), b: scale(color.b) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use alacritty_terminal::vte::ansi::Rgb as VteRgb;

    #[test]
    fn named_colors_map_to_palette_slots() {
        let palette = Palette::loomfox();
        assert_eq!(palette.resolve(Color::Named(NamedColor::Red).into()), palette.ansi[1]);
        assert_eq!(palette.resolve(Color::Named(NamedColor::BrightYellow).into()), rgb(0xffc28c));
        assert_eq!(palette.resolve(Color::Named(NamedColor::Foreground).into()), palette.foreground);
        assert_eq!(palette.resolve(Color::Named(NamedColor::Background).into()), palette.background);
        assert_eq!(TermColor::from(Color::Named(NamedColor::DimGreen)), TermColor::Dim(2));
    }

    #[test]
    fn indexed_colors_follow_xterm() {
        let palette = Palette::loomfox();
        assert_eq!(palette.resolve(Color::Indexed(3).into()), palette.ansi[3]);
        assert_eq!(palette.indexed(16), rgb(0x000000));
        assert_eq!(palette.indexed(196), rgb(0xff0000));
        assert_eq!(palette.indexed(231), rgb(0xffffff));
        assert_eq!(palette.indexed(21), rgb(0x0000ff));
        assert_eq!(palette.indexed(232), rgb(0x080808));
        assert_eq!(palette.indexed(255), rgb(0xeeeeee));
    }

    #[test]
    fn truecolor_passes_through() {
        let palette = Palette::loomfox();
        let color = Color::Spec(VteRgb { r: 1, g: 2, b: 3 });
        assert_eq!(palette.resolve(color.into()), Rgb { r: 1, g: 2, b: 3 });
    }

    #[test]
    fn dim_reduces_intensity() {
        let palette = Palette::loomfox();
        let dimmed = palette.resolve(TermColor::Dim(15));
        assert!(dimmed.r < palette.ansi[15].r);
    }
}
