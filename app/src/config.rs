//! User settings, stored as TOML in the user's AppData folder.

use serde::{Deserialize, Serialize};
use std::path::PathBuf;
use std::{env, fs, io};

const APP_DIR_NAME: &str = "Usul";
const CONFIG_FILE_NAME: &str = "config.toml";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// Part of the microphone's name. Empty means the Windows default microphone.
    pub input_device: String,
    /// Part of the virtual cable's playback device name.
    pub output_device: String,
    /// 1 keeps the model's own decision; higher values push noise further down.
    pub strength: f32,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            input_device: String::new(),
            output_device: "CABLE Input".to_owned(),
            strength: 2.0,
        }
    }
}

impl Config {
    /// Loads the settings, writing a default file on first run.
    pub fn load_or_create() -> io::Result<Self> {
        let path = path()?;
        if path.exists() {
            let text = fs::read_to_string(&path)?;
            return toml::from_str(&text).map_err(io::Error::other);
        }

        let config = Self::default();
        config.save()?;
        Ok(config)
    }

    pub fn save(&self) -> io::Result<()> {
        let path = path()?;
        fs::create_dir_all(path.parent().expect("config path has a parent"))?;
        fs::write(
            &path,
            toml::to_string_pretty(self).map_err(io::Error::other)?,
        )
    }
}

pub fn path() -> io::Result<PathBuf> {
    Ok(dir()?.join(CONFIG_FILE_NAME))
}

/// Usul's folder in the user's AppData, holding the settings and the log.
pub fn dir() -> io::Result<PathBuf> {
    let app_data = env::var_os("APPDATA").ok_or_else(|| io::Error::other("APPDATA is not set"))?;
    Ok(PathBuf::from(app_data).join(APP_DIR_NAME))
}
