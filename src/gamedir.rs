//! Reading an unpacked game folder the way XCL and VIctory do:
//! `MicrosoftGame.config` names the executable and the package identity.

use std::path::{Path, PathBuf};

use crate::model::Runtime;

/// What a game folder tells us.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct GameInfo {
    /// `ShellVisuals DefaultDisplayName`, unless it is a resource reference.
    pub display_name: Option<String>,
    /// `Identity Name` (XCL names its per-title data folder after it).
    pub identity: Option<String>,
    /// `Executable Name` entries, relative to the folder.
    pub executables: Vec<String>,
    /// The folder looks like the title VIctory is made for.
    pub victory_files: bool,
}

pub fn read(folder: &Path) -> GameInfo {
    let xml = config_xml(folder).unwrap_or_default();
    GameInfo {
        display_name: xml_attr(&xml, "ShellVisuals", "DefaultDisplayName")
            .filter(|n| !n.trim().is_empty() && !n.starts_with("ms-resource:")),
        identity: xml_attr(&xml, "Identity", "Name"),
        executables: xml_attrs(&xml, "Executable", "Name"),
        victory_files: ["shaders.rpf", "XboxBvhBuilder.dll"]
            .iter()
            .all(|f| folder.join(f).is_file()),
    }
}

impl GameInfo {
    pub fn suggested_runtime(&self) -> Runtime {
        if self.victory_files {
            Runtime::Victory
        } else {
            Runtime::Xcl
        }
    }

    pub fn suggested_name(&self, folder: &Path) -> String {
        self.display_name
            .clone()
            .or_else(|| self.identity.clone())
            .or_else(|| folder.file_name().map(|n| n.to_string_lossy().into_owned()))
            .unwrap_or_else(|| "Game".into())
    }
}

/// The game executable: the one MicrosoftGame.config names, else the only
/// `.exe` at the top of the folder.
pub fn find_exe(folder: &Path, info: &GameInfo) -> Result<PathBuf, String> {
    for e in &info.executables {
        let p = folder.join(e);
        if is_exe(&p) {
            return Ok(p);
        }
    }
    if !info.executables.is_empty() {
        return Err(format!(
            "MicrosoftGame.config names {}, but it is not in the folder",
            info.executables.join(", ")
        ));
    }
    let mut exes: Vec<PathBuf> = std::fs::read_dir(folder)
        .map_err(|e| format!("{}: {e}", folder.display()))?
        .flatten()
        .map(|e| e.path())
        .filter(|p| is_exe(p) && !is_runtime_exe(p))
        .collect();
    exes.sort();
    match exes.len() {
        1 => Ok(exes.remove(0)),
        0 => Err("no .exe in the game folder".into()),
        _ => Err(format!(
            "several .exe files ({}); pick the game's in its settings",
            exes.iter()
                .filter_map(|p| p.file_name())
                .map(|n| n.to_string_lossy())
                .collect::<Vec<_>>()
                .join(", ")
        )),
    }
}

fn is_exe(p: &Path) -> bool {
    p.is_file() && p.extension().is_some_and(|x| x.eq_ignore_ascii_case("exe"))
}

fn is_runtime_exe(p: &Path) -> bool {
    p.file_name().is_some_and(|n| {
        let n = n.to_string_lossy();
        n.eq_ignore_ascii_case("xcl.exe") || n.eq_ignore_ascii_case("victory.exe")
    })
}

/// XCL's per-title folder name: the identity, or the folder name, with
/// everything but `[A-Za-z0-9._-]` replaced by `_` (as `xcl::launcher::sanitize`).
pub fn xcl_title(folder: &Path, info: &GameInfo) -> String {
    let raw = info.identity.clone().unwrap_or_else(|| {
        folder
            .file_name()
            .map(|n| n.to_string_lossy().into_owned())
            .unwrap_or_default()
    });
    let t: String = raw
        .chars()
        .map(|c| {
            if c.is_alphanumeric() || "._-".contains(c) {
                c
            } else {
                '_'
            }
        })
        .collect();
    if t.is_empty() { "title".into() } else { t }
}

/// `<TitleId>` of MicrosoftGame.config (VIctory keeps data under it).
pub fn title_id(folder: &Path) -> Option<u32> {
    let xml = config_xml(folder)?;
    let start = xml.find("<TitleId>")? + "<TitleId>".len();
    let end = xml[start..].find("</TitleId>")? + start;
    let s = xml[start..end].trim();
    u32::from_str_radix(s.trim_start_matches("0x").trim_start_matches("0X"), 16).ok()
}

/// MicrosoftGame.config without comments. Dumps spell the name in either
/// case (`MicrosoftGame.Config`), which matters off Windows.
fn config_xml(folder: &Path) -> Option<String> {
    let path = std::fs::read_dir(folder)
        .ok()?
        .flatten()
        .map(|e| e.path())
        .find(|p| {
            p.file_name()
                .is_some_and(|n| n.eq_ignore_ascii_case("MicrosoftGame.config"))
        })?;
    let raw = std::fs::read(path).ok()?;
    decode_text(&raw).map(|x| without_comments(&x))
}

fn xml_attr(xml: &str, tag: &str, attr: &str) -> Option<String> {
    xml_attrs(xml, tag, attr).into_iter().next()
}

/// Values of `attr` on every `<tag ...>` element (so `<Executable` is not `<ExecutableList`).
fn xml_attrs(xml: &str, tag: &str, attr: &str) -> Vec<String> {
    let open = format!("<{tag}");
    let key = format!("{attr}=\"");
    let mut out = Vec::new();
    let mut from = 0;
    while let Some(i) = xml[from..].find(&open).map(|i| from + i) {
        from = i + open.len();
        let Some(next) = xml[from..].chars().next() else {
            break;
        };
        if !(next.is_whitespace() || next == '/' || next == '>') {
            continue;
        }
        let Some(end) = xml[from..].find('>') else {
            break;
        };
        let t = &xml[from..from + end];
        let mut pos = 0;
        while let Some(k) = t[pos..].find(&key).map(|k| pos + k) {
            if k == 0 || t[..k].ends_with(char::is_whitespace) {
                let a = k + key.len();
                if let Some(b) = t[a..].find('"') {
                    out.push(unescape(&t[a..a + b]));
                }
                break;
            }
            pos = k + key.len();
        }
    }
    out
}

fn unescape(v: &str) -> String {
    v.replace("&lt;", "<")
        .replace("&gt;", ">")
        .replace("&quot;", "\"")
        .replace("&apos;", "'")
        .replace("&amp;", "&")
}

fn without_comments(xml: &str) -> String {
    let mut out = String::with_capacity(xml.len());
    let mut rest = xml;
    while let Some(i) = rest.find("<!--") {
        out.push_str(&rest[..i]);
        match rest[i + 4..].find("-->") {
            Some(j) => rest = &rest[i + 4 + j + 3..],
            None => return out,
        }
    }
    out.push_str(rest);
    out
}

/// UTF-8, or UTF-16 with a byte-order mark (consoles write both).
fn decode_text(raw: &[u8]) -> Option<String> {
    let (body, le) = if let Some(b) = raw.strip_prefix(&[0xFF, 0xFE]) {
        (b, true)
    } else if let Some(b) = raw.strip_prefix(&[0xFE, 0xFF]) {
        (b, false)
    } else {
        let s = raw.strip_prefix(&[0xEF, 0xBB, 0xBF]).unwrap_or(raw);
        return String::from_utf8(s.to_vec()).ok();
    };
    if body.len() % 2 != 0 {
        return None;
    }
    let units: Vec<u16> = body
        .chunks_exact(2)
        .map(|b| {
            if le {
                u16::from_le_bytes([b[0], b[1]])
            } else {
                u16::from_be_bytes([b[0], b[1]])
            }
        })
        .collect();
    String::from_utf16(&units).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = r#"<?xml version="1.0"?>
<Game configVersion="1">
  <Identity Name="Studio.Game_Thing" Publisher="CN=x" Version="1.0.0.0"/>
  <!-- <Executable Name="old.exe"/> -->
  <ExecutableList>
    <Executable Name="Game.exe" Id="Game"/>
  </ExecutableList>
  <TitleId>1A2B3C4D</TitleId>
  <ShellVisuals DefaultDisplayName="Ratchet &amp; Co" />
</Game>"#;

    #[test]
    fn reads_config() {
        let dir = tempfile::tempdir().unwrap();
        // spelled as real dumps spell it
        std::fs::write(dir.path().join("MicrosoftGame.Config"), CONFIG).unwrap();
        std::fs::write(dir.path().join("Game.exe"), b"MZ").unwrap();
        let info = read(dir.path());
        assert_eq!(info.display_name.as_deref(), Some("Ratchet & Co"));
        assert_eq!(info.identity.as_deref(), Some("Studio.Game_Thing"));
        assert_eq!(info.executables, vec!["Game.exe"]);
        assert_eq!(info.suggested_runtime(), Runtime::Xcl);
        assert_eq!(
            find_exe(dir.path(), &info).unwrap(),
            dir.path().join("Game.exe")
        );
        assert_eq!(title_id(dir.path()), Some(0x1A2B3C4D));
        assert_eq!(xcl_title(dir.path(), &info), "Studio.Game_Thing");
    }

    #[test]
    fn utf16_config() {
        let dir = tempfile::tempdir().unwrap();
        let mut raw = vec![0xFF, 0xFE];
        raw.extend(CONFIG.encode_utf16().flat_map(u16::to_le_bytes));
        std::fs::write(dir.path().join("MicrosoftGame.config"), raw).unwrap();
        assert_eq!(
            read(dir.path()).identity.as_deref(),
            Some("Studio.Game_Thing")
        );
    }

    #[test]
    fn victory_detection_and_fallback_exe() {
        let dir = tempfile::tempdir().unwrap();
        for f in ["shaders.rpf", "XboxBvhBuilder.dll", "title.exe", "xcl.exe"] {
            std::fs::write(dir.path().join(f), b"").unwrap();
        }
        let info = read(dir.path());
        assert_eq!(info.suggested_runtime(), Runtime::Victory);
        assert_eq!(
            find_exe(dir.path(), &info).unwrap(),
            dir.path().join("title.exe")
        );
    }

    #[test]
    fn sanitizes_title() {
        let info = GameInfo {
            identity: Some("a b/c".into()),
            ..Default::default()
        };
        assert_eq!(xcl_title(Path::new("x"), &info), "a_b_c");
    }
}
