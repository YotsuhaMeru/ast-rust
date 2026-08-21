use serde::{Deserialize, Serialize};
use std::{fs, path::Path};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub(super) struct Settings {
    pub bgm_volume: f32,
    pub voice_volume: f32,
    pub se_volume: f32,
    pub instant_text: bool,
    pub text_characters_per_second: f32,
    pub auto_no_voice_wait: f64,
    pub show_debug_info: bool,
    /// Native `conf.finish01`: 0 = inside, 1 = outside, 2 = ask the player.
    pub finish01: u8,
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            bgm_volume: 0.8,
            voice_volume: 1.0,
            se_volume: 0.9,
            instant_text: false,
            text_characters_per_second: 40.0,
            auto_no_voice_wait: 2.0,
            show_debug_info: false,
            finish01: 2,
        }
    }
}

impl Settings {
    pub(super) fn load(path: &Path) -> Self {
        fs::read(path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .map(Self::sanitized)
            .unwrap_or_default()
    }

    pub(super) fn save(&self, path: &Path) -> std::io::Result<()> {
        let bytes =
            serde_json::to_vec_pretty(&self.clone().sanitized()).map_err(std::io::Error::other)?;
        fs::write(path, bytes)
    }

    pub(super) fn sanitized(mut self) -> Self {
        self.bgm_volume = self.bgm_volume.clamp(0.0, 1.0);
        self.voice_volume = self.voice_volume.clamp(0.0, 1.0);
        self.se_volume = self.se_volume.clamp(0.0, 1.0);
        self.text_characters_per_second = self.text_characters_per_second.clamp(5.0, 120.0);
        self.auto_no_voice_wait = self.auto_no_voice_wait.clamp(0.0, 10.0);
        if self.finish01 > 2 {
            self.finish01 = 2;
        }
        self
    }
}

#[cfg(test)]
mod tests {
    use super::Settings;

    #[test]
    fn sanitizes_out_of_range_values() {
        let settings = Settings {
            bgm_volume: 2.0,
            voice_volume: -1.0,
            text_characters_per_second: 1.0,
            auto_no_voice_wait: 99.0,
            finish01: 3,
            ..Settings::default()
        }
        .sanitized();
        assert_eq!(settings.bgm_volume, 1.0);
        assert_eq!(settings.voice_volume, 0.0);
        assert_eq!(settings.text_characters_per_second, 5.0);
        assert_eq!(settings.auto_no_voice_wait, 10.0);
        assert_eq!(settings.finish01, 2);
    }
}
