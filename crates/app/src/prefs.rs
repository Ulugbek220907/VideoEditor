//! Choices remembered between sessions.

use serde::{Deserialize, Serialize};
use std::path::Path;

/// Where exported videos go on a phone.
#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Eq, Debug)]
pub enum SaveTo {
    /// The camera roll (DCIM/Camera), which every gallery app shows first.
    CameraRoll,
    /// An album of the app's own (Movies/<app name>).
    Album,
}

#[derive(Serialize, Deserialize, Clone, Copy, PartialEq, Debug)]
#[serde(default)]
pub struct Prefs {
    /// Snap moved and trimmed timeline items to nearby edges.
    pub snap: bool,
    pub save_to: SaveTo,
    /// The hint about dragging clips has been shown.
    pub tip_shown: bool,
}

impl Default for Prefs {
    fn default() -> Self {
        Prefs { snap: true, save_to: SaveTo::CameraRoll, tip_shown: false }
    }
}

impl Prefs {
    pub fn load(path: &Path) -> Prefs {
        std::fs::read_to_string(path).ok().and_then(|s| serde_json::from_str(&s).ok()).unwrap_or_default()
    }

    pub fn save(&self, path: &Path) {
        let json = serde_json::to_string_pretty(self).expect("prefs serialize");
        if let Err(e) = std::fs::write(path, json) {
            log::error!("saving {}: {e}", path.display());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn round_trip_and_defaults() {
        let path = std::env::temp_dir().join(format!("prefs-{}.json", std::process::id()));
        assert_eq!(Prefs::load(&path), Prefs::default());
        let p = Prefs { snap: false, save_to: SaveTo::Album, tip_shown: true };
        p.save(&path);
        assert_eq!(Prefs::load(&path), p);
        // Older files without newer fields still load.
        std::fs::write(&path, r#"{"snap": false}"#).unwrap();
        assert_eq!(Prefs::load(&path), Prefs { snap: false, ..Prefs::default() });
        std::fs::remove_file(path).unwrap();
    }
}
