//! What the launcher remembers: where the runtimes are, and the user's games.
//!
//! Stored as TOML in the platform config dir
//! (`%APPDATA%\vi-launcher\settings.toml` on Windows).

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};

/// Which compatibility layer runs a game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "lowercase")]
pub enum Runtime {
    /// Marvisak/VIctory: made for Grand Theft Auto VI.
    Victory,
    /// xcl-dev/xcl: the general Xbox Series X|S layer.
    #[default]
    Xcl,
}

impl Runtime {
    pub fn label(self) -> &'static str {
        match self {
            Runtime::Victory => "VIctory",
            Runtime::Xcl => "XCL",
        }
    }
}

/// The console the title is told it runs on.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, Default)]
#[serde(rename_all = "kebab-case")]
pub enum Console {
    #[default]
    SeriesX,
    SeriesS,
}

impl Console {
    pub fn label(self) -> &'static str {
        match self {
            Console::SeriesX => "Series X",
            Console::SeriesS => "Series S",
        }
    }
    /// VIctory's `--console` value.
    pub fn victory_arg(self) -> &'static str {
        match self {
            Console::SeriesX => "series-x",
            Console::SeriesS => "series-s",
        }
    }
    /// XCL's `device_type` in xcl.toml.
    pub fn xcl_device_type(self) -> &'static str {
        match self {
            Console::SeriesX => "anaconda",
            Console::SeriesS => "lockhart",
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Game {
    pub name: String,
    /// The unpacked game folder (holds MicrosoftGame.config).
    pub folder: PathBuf,
    /// The title's executable; empty = detected from the folder.
    pub exe: Option<PathBuf>,
    pub runtime: Runtime,
    pub console: Console,
    /// Arguments passed to the title (after `--`).
    pub args: String,
    /// Extra environment, one `KEY=VALUE` per line (debug switches and such).
    pub env: String,
}

impl Default for Game {
    fn default() -> Self {
        Game {
            name: String::new(),
            folder: PathBuf::new(),
            exe: None,
            runtime: Runtime::Xcl,
            console: Console::SeriesX,
            args: String::new(),
            env: String::new(),
        }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, Default, PartialEq)]
#[serde(default)]
pub struct Settings {
    /// `victory.exe` (built with `cargo build --release -p victory`).
    pub victory_exe: Option<PathBuf>,
    /// `xcl.exe` (built with `cargo build --release --workspace`).
    pub xcl_exe: Option<PathBuf>,
    /// VIctory's derived data; empty = its default (`%LOCALAPPDATA%\victory\cache`).
    pub victory_cache_dir: Option<PathBuf>,
    /// VIctory's saves and crashes.log; empty = its default (`%LOCALAPPDATA%\victory\data`).
    pub victory_data_dir: Option<PathBuf>,
    /// FidelityFX SDK `signedbin` folder for PC upscaling (VIctory).
    pub fidelityfx_dir: Option<PathBuf>,
    /// XCL's data root; empty = `%LOCALAPPDATA%\XCL`.
    pub xcl_data_root: Option<PathBuf>,
    /// DXC's `bin\x64` for XCL; empty = Windows SDK lookup.
    pub xcl_dxc_dir: Option<PathBuf>,
    /// Command placed before the runtime on non-Windows hosts (e.g. `wine`).
    pub launch_prefix: String,
    /// Worker threads for shader warm-up; 0 = every core.
    pub jobs: usize,
    pub games: Vec<Game>,
}

impl Settings {
    pub fn path() -> PathBuf {
        dirs::config_dir()
            .unwrap_or_else(std::env::temp_dir)
            .join("vi-launcher")
            .join("settings.toml")
    }

    pub fn load() -> Settings {
        Self::load_from(&Self::path()).unwrap_or_default()
    }

    pub fn load_from(path: &Path) -> Result<Settings> {
        let text = std::fs::read_to_string(path)?;
        toml::from_str(&text).with_context(|| format!("parsing {}", path.display()))
    }

    pub fn save(&self) -> Result<()> {
        self.save_to(&Self::path())
    }

    pub fn save_to(&self, path: &Path) -> Result<()> {
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir)?;
        }
        let text = toml::to_string_pretty(self)?;
        // write-then-rename so a crash never leaves half a file
        let tmp = path.with_extension("toml.tmp");
        std::fs::write(&tmp, text)?;
        std::fs::rename(&tmp, path)?;
        Ok(())
    }
}

/// `KEY=VALUE` lines; blank lines and `#` comments are skipped.
pub fn parse_env(text: &str) -> Vec<(String, String)> {
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && !l.starts_with('#'))
        .filter_map(|l| {
            let (k, v) = l.split_once('=')?;
            let k = k.trim();
            (!k.is_empty()).then(|| (k.to_owned(), v.trim().to_owned()))
        })
        .collect()
}

/// Splits a command line the way a shell would for simple cases: whitespace
/// separates, double quotes group.
pub fn split_args(text: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut quoted = false;
    let mut any = false;
    for c in text.chars() {
        match c {
            '"' => {
                quoted = !quoted;
                any = true;
            }
            c if c.is_whitespace() && !quoted => {
                if any {
                    out.push(std::mem::take(&mut cur));
                    any = false;
                }
            }
            c => {
                cur.push(c);
                any = true;
            }
        }
    }
    if any {
        out.push(cur);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn settings_roundtrip() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("s.toml");
        let mut s = Settings::default();
        s.xcl_exe = Some("C:\\xcl\\xcl.exe".into());
        s.games.push(Game {
            name: "Test".into(),
            folder: "D:\\games\\test".into(),
            runtime: Runtime::Victory,
            console: Console::SeriesS,
            ..Game::default()
        });
        s.save_to(&path).unwrap();
        assert_eq!(Settings::load_from(&path).unwrap(), s);
    }

    #[test]
    fn env_lines() {
        let env = parse_env("# comment\nVICTORY_LOG=trace\n\n  XCL_DRED = 1 \nbad\n=x");
        assert_eq!(
            env,
            vec![
                ("VICTORY_LOG".into(), "trace".into()),
                ("XCL_DRED".into(), "1".into())
            ]
        );
    }

    #[test]
    fn args_split() {
        assert_eq!(split_args(r#"-a "b c" d"#), vec!["-a", "b c", "d"]);
        assert_eq!(split_args(r#""""#), vec![""]);
        assert!(split_args("   ").is_empty());
    }
}
