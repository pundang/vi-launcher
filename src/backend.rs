//! The command lines XCL and VIctory expect, built from the launcher's
//! settings so nobody has to type them.
//!
//! VIctory (`apps/victory/src/main.rs`):
//!   victory translate --cache [--pipelines] [--jobs N] <shaders.rpf> <exe> <dlls...>
//!   victory run <exe> --execute --console series-x|series-s [-- args]
//!   victory config
//!   paths through VICTORY_GAME_DIR / _CACHE_DIR / _DATA_DIR / _FIDELITYFX_DIR
//!
//! XCL (`crates/xcl/src/main.rs`):
//!   xcl run <game folder | exe> [-- args]
//!   xcl inspect <exe>
//!   data under %XCL_DATA_ROOT% or %LOCALAPPDATA%\XCL\<title>\

use std::path::{Path, PathBuf};

use crate::gamedir;
use crate::model::{Game, Runtime, Settings, parse_env, split_args};

/// One process to start.
#[derive(Debug, Clone, PartialEq)]
pub struct Launch {
    pub program: PathBuf,
    pub args: Vec<String>,
    pub env: Vec<(String, String)>,
    pub cwd: Option<PathBuf>,
}

impl Launch {
    /// The same thing as a command line someone could paste into PowerShell.
    pub fn display(&self) -> String {
        let mut s = String::new();
        for (k, v) in &self.env {
            s.push_str(&format!("$env:{k}={}; ", quote(v)));
        }
        s.push_str(&quote(&self.program.to_string_lossy()));
        for a in &self.args {
            s.push(' ');
            s.push_str(&quote(a));
        }
        s
    }
}

fn quote(a: &str) -> String {
    if !a.is_empty() && !a.contains([' ', '\t', '"', ';']) {
        a.to_owned()
    } else {
        format!("\"{}\"", a.replace('"', "`\""))
    }
}

/// What the user asked for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Action {
    Play,
    /// VIctory: translate every shader (and with `pipelines`, build every
    /// pipeline) ahead of time so a run does not stall on them.
    WarmCache {
        pipelines: bool,
    },
    /// Check without running: `victory config` / `xcl inspect`.
    Check,
}

impl Action {
    pub fn label(self) -> &'static str {
        match self {
            Action::Play => "Play",
            Action::WarmCache { .. } => "Shader cache",
            Action::Check => "Check",
        }
    }
}

pub fn runtime_exe(settings: &Settings, runtime: Runtime) -> Result<PathBuf, String> {
    let (exe, name) = match runtime {
        Runtime::Victory => (&settings.victory_exe, "victory.exe"),
        Runtime::Xcl => (&settings.xcl_exe, "xcl.exe"),
    };
    match exe {
        Some(p) if p.is_file() => Ok(p.clone()),
        Some(p) => Err(format!("{name} not found at {}", p.display())),
        None => Err(format!("set the path to {name} in Settings")),
    }
}

/// The game's executable: the one set for it, else detected.
pub fn game_exe(game: &Game) -> Result<PathBuf, String> {
    match &game.exe {
        Some(p) if p.is_file() => Ok(p.clone()),
        Some(p) => Err(format!("{} does not exist", p.display())),
        None => gamedir::find_exe(&game.folder, &gamedir::read(&game.folder)),
    }
}

pub fn build(settings: &Settings, game: &Game, action: Action) -> Result<Launch, String> {
    if !game.folder.is_dir() {
        return Err(format!(
            "game folder {} does not exist",
            game.folder.display()
        ));
    }
    let program = runtime_exe(settings, game.runtime)?;
    let mut env = runtime_env(settings, game);
    let title_args = split_args(&game.args);
    let args: Vec<String> = match (game.runtime, action) {
        (Runtime::Victory, Action::Play) => {
            let exe = game_exe(game)?;
            let mut a = vec![
                "run".into(),
                path_arg(&exe),
                "--execute".into(),
                "--console".into(),
                game.console.victory_arg().into(),
            ];
            if !title_args.is_empty() {
                a.push("--".into());
                a.extend(title_args);
            }
            a
        }
        (Runtime::Victory, Action::WarmCache { pipelines }) => {
            let exe = game_exe(game)?;
            let mut a = vec!["translate".into(), "--cache".into()];
            if pipelines {
                a.push("--pipelines".into());
            }
            if settings.jobs > 0 {
                a.push("--jobs".into());
                a.push(settings.jobs.to_string());
            }
            // the shader pack, the title, and the console DLLs that carry shaders
            let pack = game.folder.join("shaders.rpf");
            if !pack.is_file() {
                return Err(format!("no shaders.rpf in {}", game.folder.display()));
            }
            a.push(path_arg(&pack));
            a.push(path_arg(&exe));
            for dll in ["XboxBvhBuilder.dll", "amd_fidelityfx_upscaler_xbox.dll"] {
                let p = game.folder.join(dll);
                if p.is_file() {
                    a.push(path_arg(&p));
                }
            }
            a
        }
        (Runtime::Victory, Action::Check) => vec!["config".into()],
        (Runtime::Xcl, Action::Play) => {
            // XCL picks the exe itself from the folder unless one was set
            let target = game.exe.clone().unwrap_or_else(|| game.folder.clone());
            let mut a = vec!["run".into(), path_arg(&target)];
            if !title_args.is_empty() {
                a.push("--".into());
                a.extend(title_args);
            }
            a
        }
        (Runtime::Xcl, Action::Check) => vec!["inspect".into(), path_arg(&game_exe(game)?)],
        (Runtime::Xcl, Action::WarmCache { .. }) => {
            return Err("XCL builds its shader cache while the game runs".into());
        }
    };
    env.extend(parse_env(&game.env));
    let cwd = program.parent().map(Path::to_path_buf);
    Ok(with_prefix(
        settings,
        Launch {
            program,
            args,
            env,
            cwd,
        },
    ))
}

/// Environment the runtime reads its paths from.
fn runtime_env(settings: &Settings, game: &Game) -> Vec<(String, String)> {
    let mut env = Vec::new();
    let mut put = |k: &str, v: &Option<PathBuf>| {
        if let Some(v) = v.as_ref().filter(|v| !v.as_os_str().is_empty()) {
            env.push((k.to_owned(), v.to_string_lossy().into_owned()));
        }
    };
    match game.runtime {
        Runtime::Victory => {
            put("VICTORY_GAME_DIR", &Some(game.folder.clone()));
            put("VICTORY_CACHE_DIR", &settings.victory_cache_dir);
            put("VICTORY_DATA_DIR", &settings.victory_data_dir);
            put("VICTORY_FIDELITYFX_DIR", &settings.fidelityfx_dir);
        }
        Runtime::Xcl => {
            put("XCL_DATA_ROOT", &settings.xcl_data_root);
            put("XCL_DXC_DIR", &settings.xcl_dxc_dir);
        }
    }
    env
}

/// On Linux/macOS a prefix such as `wine` runs the Windows executable.
fn with_prefix(settings: &Settings, launch: Launch) -> Launch {
    let prefix = split_args(&settings.launch_prefix);
    if cfg!(windows) || prefix.is_empty() {
        return launch;
    }
    let mut args: Vec<String> = prefix[1..].to_vec();
    args.push(launch.program.to_string_lossy().into_owned());
    args.extend(launch.args);
    Launch {
        program: PathBuf::from(&prefix[0]),
        args,
        ..launch
    }
}

fn path_arg(p: &Path) -> String {
    p.to_string_lossy().into_owned()
}

fn local_app_data() -> PathBuf {
    std::env::var_os("LOCALAPPDATA")
        .map(PathBuf::from)
        .or_else(dirs::data_local_dir)
        .unwrap_or_else(std::env::temp_dir)
}

/// Where the runtime keeps this game's saves, logs and settings.
pub fn data_folder(settings: &Settings, game: &Game) -> PathBuf {
    match game.runtime {
        Runtime::Victory => {
            let root = settings
                .victory_data_dir
                .clone()
                .unwrap_or_else(|| local_app_data().join("victory").join("data"));
            match gamedir::title_id(&game.folder) {
                Some(id) => root.join(format!("{id:08X}")),
                None => root,
            }
        }
        Runtime::Xcl => {
            let root = settings
                .xcl_data_root
                .clone()
                .unwrap_or_else(|| local_app_data().join("XCL"));
            root.join(gamedir::xcl_title(
                &game.folder,
                &gamedir::read(&game.folder),
            ))
        }
    }
}

/// The file that explains the last failure: VIctory's crashes.log, XCL's report.json.
pub fn diagnostics_file(settings: &Settings, game: &Game) -> PathBuf {
    let data = data_folder(settings, game);
    match game.runtime {
        Runtime::Victory => data.join("crashes.log"),
        Runtime::Xcl => data.join("logs").join("report.json"),
    }
}

/// XCL's per-title config, created by XCL on first run.
pub fn xcl_toml(settings: &Settings, game: &Game) -> PathBuf {
    data_folder(
        settings,
        &Game {
            runtime: Runtime::Xcl,
            ..game.clone()
        },
    )
    .join("xcl.toml")
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::Console;

    fn setup() -> (tempfile::TempDir, Settings, Game) {
        let dir = tempfile::tempdir().unwrap();
        let game_dir = dir.path().join("game");
        std::fs::create_dir(&game_dir).unwrap();
        for f in ["title.exe", "shaders.rpf", "XboxBvhBuilder.dll"] {
            std::fs::write(game_dir.join(f), b"").unwrap();
        }
        let victory = dir.path().join("victory.exe");
        let xcl = dir.path().join("xcl.exe");
        std::fs::write(&victory, b"").unwrap();
        std::fs::write(&xcl, b"").unwrap();
        let settings = Settings {
            victory_exe: Some(victory),
            xcl_exe: Some(xcl),
            jobs: 8,
            ..Settings::default()
        };
        let game = Game {
            name: "t".into(),
            folder: game_dir,
            runtime: Runtime::Victory,
            console: Console::SeriesS,
            args: "-foo \"a b\"".into(),
            env: "VICTORY_LOG=debug".into(),
            ..Game::default()
        };
        (dir, settings, game)
    }

    #[test]
    fn victory_play() {
        let (_d, s, g) = setup();
        let l = build(&s, &g, Action::Play).unwrap();
        assert_eq!(l.args[0], "run");
        assert!(l.args[1].ends_with("title.exe"));
        assert_eq!(&l.args[2..5], ["--execute", "--console", "series-s"]);
        assert_eq!(&l.args[5..], ["--", "-foo", "a b"]);
        assert!(l.env.iter().any(|(k, _)| k == "VICTORY_GAME_DIR"));
        assert!(l.env.contains(&("VICTORY_LOG".into(), "debug".into())));
    }

    #[test]
    fn victory_warm() {
        let (_d, s, g) = setup();
        let l = build(&s, &g, Action::WarmCache { pipelines: true }).unwrap();
        assert_eq!(
            &l.args[..5],
            ["translate", "--cache", "--pipelines", "--jobs", "8"]
        );
        assert!(l.args[5].ends_with("shaders.rpf"));
        assert!(l.args[6].ends_with("title.exe"));
        assert!(l.args[7].ends_with("XboxBvhBuilder.dll"));
        assert_eq!(l.args.len(), 8, "absent DLLs are left out");
    }

    #[test]
    fn xcl_play_uses_folder() {
        let (_d, s, mut g) = setup();
        g.runtime = Runtime::Xcl;
        g.args.clear();
        let l = build(&s, &g, Action::Play).unwrap();
        assert_eq!(
            l.args,
            vec!["run".to_owned(), g.folder.to_string_lossy().into_owned()]
        );
        assert!(build(&s, &g, Action::WarmCache { pipelines: false }).is_err());
    }

    #[test]
    fn missing_runtime_is_explained() {
        let (_d, mut s, g) = setup();
        s.victory_exe = None;
        assert!(
            build(&s, &g, Action::Play)
                .unwrap_err()
                .contains("Settings")
        );
    }

    #[test]
    fn display_quotes() {
        let l = Launch {
            program: "C:\\a b\\x.exe".into(),
            args: vec!["run".into(), "D:\\g".into()],
            env: vec![("K".into(), "v".into())],
            cwd: None,
        };
        assert_eq!(l.display(), "$env:K=v; \"C:\\a b\\x.exe\" run D:\\g");
    }

    /// Against a real unpacked game and the real runtimes, which cannot live
    /// in the repo. Run with:
    ///   $env:VI_GAME_DIR='D:\Games\…'; $env:VI_VICTORY_EXE='…\victory.exe';
    ///   $env:VI_XCL_EXE='…\xcl.exe'; cargo test real_game -- --ignored --nocapture
    #[test]
    #[ignore = "needs VI_GAME_DIR, VI_VICTORY_EXE and VI_XCL_EXE"]
    fn real_game() {
        use crate::runner::{Exit, Running};
        let var = |k: &str| PathBuf::from(std::env::var(k).unwrap_or_else(|_| panic!("set {k}")));
        let folder = var("VI_GAME_DIR");
        let settings = Settings {
            victory_exe: Some(var("VI_VICTORY_EXE")),
            xcl_exe: Some(var("VI_XCL_EXE")),
            ..Settings::default()
        };
        // what "Add game folder" does
        let info = gamedir::read(&folder);
        let mut game = Game {
            name: info.suggested_name(&folder),
            runtime: info.suggested_runtime(),
            folder: folder.clone(),
            ..Game::default()
        };
        let exe = game_exe(&game).expect("game exe detected");
        println!("{} ({:?}) -> {}", game.name, game.runtime, exe.display());
        assert!(info.identity.is_some(), "MicrosoftGame.config not read");
        assert!(gamedir::title_id(&folder).is_some());

        for runtime in [Runtime::Victory, Runtime::Xcl] {
            game.runtime = runtime;
            let play = build(&settings, &game, Action::Play).unwrap();
            println!("{}", play.display());
            // the read-only check runs the real runtime end to end
            let check = build(&settings, &game, Action::Check).unwrap();
            let mut r = Running::start(&check).unwrap();
            let deadline = std::time::Instant::now() + std::time::Duration::from_secs(60);
            let exit = loop {
                if let Some(e) = r.try_exit() {
                    break e;
                }
                assert!(std::time::Instant::now() < deadline, "{runtime:?} check hung");
                std::thread::sleep(std::time::Duration::from_millis(20));
            };
            std::thread::sleep(std::time::Duration::from_millis(100));
            let (lines, _) = r.lines_since(0);
            assert_eq!(exit, Exit::Code(0), "{runtime:?}: {lines:#?}");
            assert!(!lines.is_empty(), "{runtime:?} printed nothing");
        }
    }
}
