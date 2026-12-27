use iced::Color;
use serde::{Deserialize, Serialize};

pub const ROLES: [&str; 6] = ["Background", "Panels", "Text", "Accent", "My bubble", "Their bubble"];

/// An RGB color, written as "#rrggbb" in the settings file.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(try_from = "String", into = "String")]
pub struct Hex(pub u32);

impl Hex {
    pub fn channel(self, i: usize) -> u8 {
        self.0.to_be_bytes()[i + 1]
    }

    pub fn with_channel(self, i: usize, value: u8) -> Self {
        let mut bytes = self.0.to_be_bytes();
        bytes[i + 1] = value;
        Self(u32::from_be_bytes(bytes))
    }

    pub fn color(self) -> Color {
        Color::from_rgb8(self.channel(0), self.channel(1), self.channel(2))
    }
}

impl From<Hex> for String {
    fn from(hex: Hex) -> Self {
        format!("#{:06x}", hex.0)
    }
}

impl TryFrom<String> for Hex {
    type Error = String;

    fn try_from(s: String) -> Result<Self, String> {
        let digits = s.trim().trim_start_matches('#');
        if digits.len() == 6 && digits.bytes().all(|b| b.is_ascii_hexdigit()) {
            Ok(Self(u32::from_str_radix(digits, 16).expect("six hex digits")))
        } else {
            Err(format!("{s:?} is not a color like #5b3fd6"))
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Theme {
    pub name: String,
    /// In the order of `ROLES`.
    pub colors: [Hex; 6],
}

/// The theme's colors, ready for drawing.
#[derive(Debug, Clone, Copy)]
pub struct Colors {
    pub background: Color,
    pub panel: Color,
    pub text: Color,
    pub accent: Color,
    pub mine: Color,
    pub theirs: Color,
}

impl Theme {
    pub fn colors(&self) -> Colors {
        let [background, panel, text, accent, mine, theirs] = self.colors.map(Hex::color);
        Colors { background, panel, text, accent, mine, theirs }
    }

    /// The surfaces where this theme's text is hard to read.
    pub fn unreadable(&self) -> Vec<&'static str> {
        [0, 1, 4, 5]
            .into_iter()
            .filter(|&i| contrast(self.colors[2].color(), self.colors[i].color()) < 4.5)
            .map(|i| ROLES[i])
            .collect()
    }
}

pub fn presets() -> [Theme; 4] {
    [
        ("Light", [0xf3f1fa, 0xffffff, 0x221f33, 0x5b3fd6, 0xdcd4ff, 0xffffff]),
        ("Dark", [0x191822, 0x23212f, 0xeceaf6, 0xa996ff, 0x46378c, 0x302d40]),
        ("Midnight", [0x000000, 0x0c0d14, 0xe3e8f5, 0x6fb1ff, 0x12396b, 0x1a1d29]),
        ("Forest", [0x101a16, 0x18251f, 0xe6f2ea, 0x7ed9a0, 0x1f5a3c, 0x24362d]),
    ]
    .map(|(name, colors)| Theme { name: name.into(), colors: colors.map(Hex) })
}

/// WCAG contrast ratio, 1 to 21. Body text needs at least 4.5.
pub fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (a.relative_luminance(), b.relative_luminance());
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Black or white, whichever reads better on `on`.
pub fn ink(on: Color) -> Color {
    if contrast(Color::BLACK, on) > contrast(Color::WHITE, on) { Color::BLACK } else { Color::WHITE }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn presets_are_readable() {
        assert!((contrast(Color::BLACK, Color::WHITE) - 21.0).abs() < 0.1);
        for p in presets() {
            assert!(p.unreadable().is_empty(), "{}", p.name);
            assert!(contrast(p.colors().accent, p.colors().panel) >= 4.5, "{}", p.name);
        }
        let mut bad = presets()[0].clone();
        bad.colors[4] = bad.colors[2];
        assert_eq!(bad.unreadable(), ["My bubble"]);
    }

    #[test]
    fn hex_colors_parse_strictly() {
        assert_eq!(Hex::try_from(" #5B3fd6".to_string()), Ok(Hex(0x5b3fd6)));
        for bad in ["", "#12345", "#12345g", "+12345", "#1234567", "é1234"] {
            assert!(Hex::try_from(bad.to_string()).is_err(), "{bad}");
        }
        assert_eq!(Hex(0x112233).with_channel(1, 0xff), Hex(0x11ff33));
        assert_eq!(String::from(Hex(0xff)), "#0000ff");
    }
}
