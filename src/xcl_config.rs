//! The part of XCL's per-title `xcl.toml` a player cares about. Edited in
//! place (comments and the keys we do not show are kept); a file that does
//! not exist yet is created with just these keys, XCL fills in the rest.

use std::path::Path;

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, value};

#[derive(Debug, Clone, PartialEq)]
pub struct XclOptions {
    pub gamertag: String,
    pub keyboard_mouse: bool,
    pub mouse_sensitivity: f64,
    pub window_width: i64,
    pub window_height: i64,
    /// "auto", "warp", an index, or part of the adapter's name.
    pub d3d12_adapter: String,
}

impl Default for XclOptions {
    // XCL's own defaults (crates/xcl/src/config.rs)
    fn default() -> Self {
        XclOptions {
            gamertag: "Player1".into(),
            keyboard_mouse: true,
            mouse_sensitivity: 1.0,
            window_width: 1280,
            window_height: 720,
            d3d12_adapter: "auto".into(),
        }
    }
}

const HEADER: &str =
    "# XCL – title configuration. Created by vi-launcher; XCL adds the other settings.\n";

pub fn load(path: &Path) -> XclOptions {
    let d = XclOptions::default();
    let Ok(doc) = std::fs::read_to_string(path).map(|t| t.parse::<DocumentMut>()) else {
        return d;
    };
    let Ok(doc) = doc else { return d };
    let s = |k: &str, def: &str| {
        doc.get(k)
            .and_then(|v| v.as_str())
            .unwrap_or(def)
            .to_owned()
    };
    let i = |k: &str, def: i64| doc.get(k).and_then(|v| v.as_integer()).unwrap_or(def);
    XclOptions {
        gamertag: s("gamertag", &d.gamertag),
        keyboard_mouse: doc
            .get("keyboard_mouse")
            .and_then(|v| v.as_bool())
            .unwrap_or(d.keyboard_mouse),
        mouse_sensitivity: doc
            .get("mouse_sensitivity")
            .and_then(|v| v.as_float().or_else(|| v.as_integer().map(|i| i as f64)))
            .unwrap_or(d.mouse_sensitivity),
        window_width: i("window_width", d.window_width),
        window_height: i("window_height", d.window_height),
        d3d12_adapter: s("d3d12_adapter", &d.d3d12_adapter),
    }
}

/// Writes the options and the console model (`device_type`).
pub fn save(path: &Path, o: &XclOptions, device_type: &str) -> Result<()> {
    let text = std::fs::read_to_string(path).unwrap_or_else(|_| HEADER.to_owned());
    let mut doc: DocumentMut = text
        .parse()
        .with_context(|| format!("{} is not valid TOML; fix or delete it", path.display()))?;
    doc["device_type"] = value(device_type);
    doc["gamertag"] = value(o.gamertag.as_str());
    doc["keyboard_mouse"] = value(o.keyboard_mouse);
    doc["mouse_sensitivity"] = value(o.mouse_sensitivity);
    doc["window_width"] = value(o.window_width);
    doc["window_height"] = value(o.window_height);
    doc["d3d12_adapter"] = value(o.d3d12_adapter.as_str());
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    std::fs::write(path, doc.to_string())?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn keeps_other_keys_and_comments() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("xcl.toml");
        std::fs::write(
            &p,
            "# mine\nlog_level = \"debug\"\ngamertag = \"Old\"\n\n[mounts]\n\"G:\" = \"{game}\"\n",
        )
        .unwrap();
        let mut o = load(&p);
        assert_eq!(o.gamertag, "Old");
        o.gamertag = "New".into();
        o.mouse_sensitivity = 2.5;
        save(&p, &o, "lockhart").unwrap();
        let text = std::fs::read_to_string(&p).unwrap();
        assert!(text.starts_with("# mine"));
        assert!(text.contains("log_level = \"debug\""));
        assert!(text.contains("\"G:\" = \"{game}\""));
        let back = load(&p);
        assert_eq!(back.gamertag, "New");
        assert_eq!(back.mouse_sensitivity, 2.5);
        let doc: DocumentMut = text.parse().unwrap();
        assert_eq!(doc["device_type"].as_str(), Some("lockhart"));
        // the new keys are top-level, not inside [mounts]
        assert!(doc["mounts"].get("gamertag").is_none());
    }

    #[test]
    fn missing_file_gives_defaults_and_is_created() {
        let dir = tempfile::tempdir().unwrap();
        let p = dir.path().join("t").join("xcl.toml");
        assert_eq!(load(&p), XclOptions::default());
        save(&p, &XclOptions::default(), "anaconda").unwrap();
        assert_eq!(load(&p), XclOptions::default());
    }
}
