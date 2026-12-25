//! How the colours of a layer and of what is under it become one.

use serde::{Deserialize, Serialize};
use std::sync::OnceLock;

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Hash, Debug, Default)]
pub enum Mix {
    /// The layer covers what is under it.
    #[default]
    Normal,
    // Lighter: black disappears.
    Screen,
    Lighten,
    Dodge,
    // Darker: white disappears.
    Multiply,
    Darken,
    Burn,
    // More contrast: grey disappears.
    Overlay,
    SoftLight,
    HardLight,
    Difference,
}

impl Mix {
    pub const ALL: [Mix; 11] =
        [Mix::Normal, Mix::Screen, Mix::Lighten, Mix::Dodge, Mix::Multiply, Mix::Darken, Mix::Burn, Mix::Overlay, Mix::SoftLight, Mix::HardLight, Mix::Difference];

    pub fn label(self) -> &'static str {
        match self {
            Mix::Normal => "Normal",
            Mix::Screen => "Screen",
            Mix::Lighten => "Lighten",
            Mix::Dodge => "Glow",
            Mix::Multiply => "Multiply",
            Mix::Darken => "Darken",
            Mix::Burn => "Burn",
            Mix::Overlay => "Contrast",
            Mix::SoftLight => "Soft light",
            Mix::HardLight => "Hard light",
            Mix::Difference => "Difference",
        }
    }

    /// What it is good for.
    pub fn about(self) -> &'static str {
        match self {
            Mix::Normal => "The layer covers what is under it.",
            Mix::Screen | Mix::Lighten | Mix::Dodge => "Only the bright parts show. Good for fire, light, rain and anything on black.",
            Mix::Multiply | Mix::Darken | Mix::Burn => "Only the dark parts show. Good for drawings, shadows and anything on white.",
            Mix::Overlay | Mix::SoftLight | Mix::HardLight => "Bright gets brighter, dark gets darker. Good for paper, dust and patterns.",
            Mix::Difference => "Shows how different the two are, for strange colours.",
        }
    }

    /// Both from 0 to 1.
    fn of(self, under: f32, over: f32) -> f32 {
        let (b, s) = (under, over);
        let hard = |b: f32, s: f32| if s <= 0.5 { 2.0 * b * s } else { 1.0 - 2.0 * (1.0 - b) * (1.0 - s) };
        match self {
            Mix::Normal => s,
            Mix::Screen => b + s - b * s,
            Mix::Lighten => b.max(s),
            Mix::Dodge if b <= 0.0 => 0.0,
            Mix::Dodge if s >= 1.0 => 1.0,
            Mix::Dodge => (b / (1.0 - s)).min(1.0),
            Mix::Multiply => b * s,
            Mix::Darken => b.min(s),
            Mix::Burn if b >= 1.0 => 1.0,
            Mix::Burn if s <= 0.0 => 0.0,
            Mix::Burn => 1.0 - ((1.0 - b) / s).min(1.0),
            Mix::Overlay => hard(s, b),
            Mix::HardLight => hard(b, s),
            Mix::SoftLight if s <= 0.5 => b - (1.0 - 2.0 * s) * b * (1.0 - b),
            Mix::SoftLight => {
                let d = if b <= 0.25 { ((16.0 * b - 12.0) * b + 4.0) * b } else { b.sqrt() };
                b + (2.0 * s - 1.0) * (d - b)
            }
            Mix::Difference => (b - s).abs(),
        }
    }

    /// The colour for every pair of values: what is under the layer times 256
    /// plus the layer's own. Nothing for [`Mix::Normal`].
    pub fn table(self) -> Option<&'static [u8]> {
        static TABLES: [OnceLock<Vec<u8>>; Mix::ALL.len()] = [const { OnceLock::new() }; Mix::ALL.len()];
        if self == Mix::Normal {
            return None;
        }
        let make = || (0..1usize << 16).map(|i| (self.of((i >> 8) as f32 / 255.0, (i & 255) as f32 / 255.0) * 255.0 + 0.5) as u8).collect();
        Some(TABLES[self as usize].get_or_init(make))
    }
}

/// The layer's colour as it shows on what is under it.
#[inline]
pub fn mixed(table: Option<&[u8]>, under: &[u8], over: [u8; 3]) -> [u8; 3] {
    match table {
        None => over,
        Some(t) => std::array::from_fn(|k| t[(under[k] as usize) << 8 | over[k] as usize]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn black_white_and_grey_disappear() {
        let at = |m: Mix, under: u8, over: u8| mixed(m.table(), &[under; 3], [over; 3])[0];
        for under in [0, 40, 128, 200, 255] {
            for m in [Mix::Screen, Mix::Lighten, Mix::Dodge, Mix::Difference] {
                assert_eq!(at(m, under, 0), under, "{m:?}: black leaves what is there");
            }
            for m in [Mix::Multiply, Mix::Darken, Mix::Burn] {
                assert_eq!(at(m, under, 255), under, "{m:?}: white leaves what is there");
            }
            for m in [Mix::SoftLight, Mix::HardLight] {
                assert!(at(m, under, 128).abs_diff(under) <= 1, "{m:?}: grey leaves what is there");
            }
            assert_eq!(at(Mix::Normal, under, 77), 77);
        }
        assert_eq!((at(Mix::Screen, 128, 128), at(Mix::Multiply, 128, 128)), (192, 64));
        assert!(at(Mix::Overlay, 60, 200) < 100 && at(Mix::Overlay, 200, 200) > 220);
        // The order of the tables is that of the list.
        for (i, m) in Mix::ALL.iter().enumerate() {
            assert_eq!(i, *m as usize);
        }
    }
}
