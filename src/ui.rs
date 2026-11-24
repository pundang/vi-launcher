//! The launcher window: a library of games on the left, the selected game
//! (or the settings) on the right, and the runtime's output underneath.

use std::path::PathBuf;
use std::time::Duration;

use gpui_kit::assets::IconName;
use gpui_kit::component::{
    ActiveTheme, Disableable, Selectable, Sizable, StyledExt, TitleBar, WindowExt,
    button::{Button, ButtonVariant, ButtonVariants},
    h_flex,
    input::{Input, InputEvent, InputState, Textarea, TextareaState},
    notification::Notification,
    scroll::ScrollableElement,
    switch::Switch,
    tag::Tag,
    v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;

use crate::backend::{self, Action, Launch};
use crate::gamedir;
use crate::model::{Console, Game, Runtime, Settings};
use crate::runner::{Exit, Running};
use crate::syscheck;
use crate::xcl_config::{self, XclOptions};

const MAX_LOG: usize = 10_000;

#[derive(Clone, Copy, PartialEq)]
enum Page {
    Game,
    Settings,
}

/// The text fields of one game.
struct GameForm {
    name: Entity<InputState>,
    exe: Entity<InputState>,
    args: Entity<InputState>,
    env: Entity<TextareaState>,
}

/// XCL's per-title options (xcl.toml).
struct XclForm {
    gamertag: Entity<InputState>,
    sensitivity: Entity<InputState>,
    width: Entity<InputState>,
    height: Entity<InputState>,
    adapter: Entity<InputState>,
    keyboard_mouse: bool,
    /// As last read from or written to disk: only real edits are written.
    on_disk: XclOptions,
}

struct SettingsForm {
    victory_exe: Entity<InputState>,
    xcl_exe: Entity<InputState>,
    victory_cache: Entity<InputState>,
    victory_data: Entity<InputState>,
    fidelityfx: Entity<InputState>,
    xcl_data: Entity<InputState>,
    xcl_dxc: Entity<InputState>,
    prefix: Entity<InputState>,
    jobs: Entity<InputState>,
}

/// Which text field a file picker fills.
#[derive(Clone, Copy)]
enum PathField {
    GameExe,
    VictoryExe,
    XclExe,
    VictoryCache,
    VictoryData,
    FidelityFx,
    XclData,
    XclDxc,
}

pub struct Launcher {
    settings: Settings,
    selected: Option<usize>,
    page: Page,
    game_form: GameForm,
    xcl_form: XclForm,
    settings_form: SettingsForm,
    pipelines: bool,
    running: Option<Running>,
    seen: usize,
    log: Vec<SharedString>,
    log_title: SharedString,
    last_exit: Option<Exit>,
    log_scroll: UniformListScrollHandle,
    _subscriptions: Vec<Subscription>,
}

impl Launcher {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = Settings::load();
        let input = |placeholder: &str, window: &mut Window, cx: &mut Context<Self>| {
            let p = SharedString::from(placeholder.to_owned());
            cx.new(|cx| InputState::new(window, cx).placeholder(p))
        };
        let game_form = GameForm {
            name: input("Game name", window, cx),
            exe: input("Detected from MicrosoftGame.config", window, cx),
            args: input("Arguments passed to the game (optional)", window, cx),
            env: cx.new(|cx| {
                TextareaState::new(window, cx)
                    .rows(3)
                    .placeholder("One KEY=VALUE per line, e.g. VICTORY_LOG=info")
            }),
        };
        let xcl_form = XclForm {
            gamertag: input("Player1", window, cx),
            sensitivity: input("1.0", window, cx),
            width: input("1280", window, cx),
            height: input("720", window, cx),
            adapter: input("auto, warp, 0, 1 or part of the GPU name", window, cx),
            keyboard_mouse: true,
            on_disk: XclOptions::default(),
        };
        let settings_form = SettingsForm {
            victory_exe: input("…\\VIctory\\target\\release\\victory.exe", window, cx),
            xcl_exe: input("…\\xcl\\target\\release\\xcl.exe", window, cx),
            victory_cache: input("Default: %LOCALAPPDATA%\\victory\\cache", window, cx),
            victory_data: input("Default: %LOCALAPPDATA%\\victory\\data", window, cx),
            fidelityfx: input(
                "FidelityFX SDK Kits\\FidelityFX\\signedbin (optional)",
                window,
                cx,
            ),
            xcl_data: input("Default: %LOCALAPPDATA%\\XCL", window, cx),
            xcl_dxc: input("DXC bin\\x64 (optional, default: Windows SDK)", window, cx),
            prefix: input(
                if cfg!(windows) {
                    "Not needed on Windows"
                } else {
                    "e.g. wine"
                },
                window,
                cx,
            ),
            jobs: input("0 = every core", window, cx),
        };

        let mut subs = Vec::new();
        for e in [&game_form.name, &game_form.exe, &game_form.args] {
            subs.push(cx.subscribe(e, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.commit_game(cx);
                }
            }));
        }
        subs.push(
            cx.subscribe(&game_form.env, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.commit_game(cx);
                }
            }),
        );
        for e in [
            &xcl_form.gamertag,
            &xcl_form.sensitivity,
            &xcl_form.width,
            &xcl_form.height,
            &xcl_form.adapter,
        ] {
            subs.push(cx.subscribe(e, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.commit_xcl(cx);
                }
            }));
        }
        for e in [
            &settings_form.victory_exe,
            &settings_form.xcl_exe,
            &settings_form.victory_cache,
            &settings_form.victory_data,
            &settings_form.fidelityfx,
            &settings_form.xcl_data,
            &settings_form.xcl_dxc,
            &settings_form.prefix,
            &settings_form.jobs,
        ] {
            subs.push(cx.subscribe(e, |this, _, ev: &InputEvent, cx| {
                if matches!(ev, InputEvent::Change) {
                    this.commit_settings(cx);
                }
            }));
        }

        let first_run = settings.victory_exe.is_none() && settings.xcl_exe.is_none();
        let mut this = Launcher {
            selected: (!settings.games.is_empty()).then_some(0),
            page: if first_run {
                Page::Settings
            } else {
                Page::Game
            },
            settings,
            game_form,
            xcl_form,
            settings_form,
            pipelines: true,
            running: None,
            seen: 0,
            log: Vec::new(),
            log_title: "Output".into(),
            last_exit: None,
            log_scroll: UniformListScrollHandle::new(),
            _subscriptions: subs,
        };
        this.fill_settings_form(window, cx);
        this.fill_game_form(window, cx);
        this
    }

    fn game(&self) -> Option<&Game> {
        self.selected.and_then(|i| self.settings.games.get(i))
    }

    fn save(&self, window: &mut Window, cx: &mut App) {
        if let Err(e) = self.settings.save() {
            window.push_notification(
                Notification::error(format!("Could not save settings: {e:#}")),
                cx,
            );
        }
    }

    fn save_quiet(&self) {
        // edits are saved as they are typed; an error shows on the next explicit action
        let _ = self.settings.save();
    }

    // ---- moving data between the model and the fields ---------------------

    fn fill_game_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let game = self.game().cloned().unwrap_or_default();
        let set =
            |e: &Entity<InputState>, v: String, window: &mut Window, cx: &mut Context<Self>| {
                e.update(cx, |s, cx| s.set_value(v, window, cx));
            };
        set(&self.game_form.name, game.name.clone(), window, cx);
        set(
            &self.game_form.exe,
            game.exe
                .as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default(),
            window,
            cx,
        );
        set(&self.game_form.args, game.args.clone(), window, cx);
        self.game_form
            .env
            .update(cx, |s, cx| s.set_value(game.env.clone(), window, cx));

        let opts = if self.game().is_some() {
            xcl_config::load(&backend::xcl_toml(&self.settings, &game))
        } else {
            XclOptions::default()
        };
        set(&self.xcl_form.gamertag, opts.gamertag.clone(), window, cx);
        set(
            &self.xcl_form.sensitivity,
            opts.mouse_sensitivity.to_string(),
            window,
            cx,
        );
        set(
            &self.xcl_form.width,
            opts.window_width.to_string(),
            window,
            cx,
        );
        set(
            &self.xcl_form.height,
            opts.window_height.to_string(),
            window,
            cx,
        );
        set(
            &self.xcl_form.adapter,
            opts.d3d12_adapter.clone(),
            window,
            cx,
        );
        self.xcl_form.keyboard_mouse = opts.keyboard_mouse;
        self.xcl_form.on_disk = opts;
    }

    fn fill_settings_form(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let s = &self.settings;
        let path = |p: &Option<PathBuf>| {
            p.as_ref()
                .map(|p| p.display().to_string())
                .unwrap_or_default()
        };
        let values = [
            (&self.settings_form.victory_exe, path(&s.victory_exe)),
            (&self.settings_form.xcl_exe, path(&s.xcl_exe)),
            (
                &self.settings_form.victory_cache,
                path(&s.victory_cache_dir),
            ),
            (&self.settings_form.victory_data, path(&s.victory_data_dir)),
            (&self.settings_form.fidelityfx, path(&s.fidelityfx_dir)),
            (&self.settings_form.xcl_data, path(&s.xcl_data_root)),
            (&self.settings_form.xcl_dxc, path(&s.xcl_dxc_dir)),
            (&self.settings_form.prefix, s.launch_prefix.clone()),
            (
                &self.settings_form.jobs,
                if s.jobs == 0 {
                    String::new()
                } else {
                    s.jobs.to_string()
                },
            ),
        ];
        for (e, v) in values {
            e.update(cx, |st, cx| st.set_value(v, window, cx));
        }
    }

    fn commit_game(&mut self, cx: &mut Context<Self>) {
        let name = self.game_form.name.read(cx).value().to_string();
        let exe = self.game_form.exe.read(cx).value().trim().to_string();
        let args = self.game_form.args.read(cx).value().to_string();
        let env = self.game_form.env.read(cx).value().to_string();
        let Some(game) = self.selected.and_then(|i| self.settings.games.get_mut(i)) else {
            return;
        };
        let exe = (!exe.is_empty()).then(|| PathBuf::from(exe));
        if game.name == name && game.exe == exe && game.args == args && game.env == env {
            return;
        }
        game.name = name;
        game.exe = exe;
        game.args = args;
        game.env = env;
        self.save_quiet();
        cx.notify();
    }

    fn xcl_options(&self, cx: &App) -> XclOptions {
        let d = &self.xcl_form.on_disk;
        let text = |e: &Entity<InputState>| e.read(cx).value().trim().to_string();
        XclOptions {
            gamertag: Some(text(&self.xcl_form.gamertag))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "Player1".into()),
            keyboard_mouse: self.xcl_form.keyboard_mouse,
            mouse_sensitivity: text(&self.xcl_form.sensitivity)
                .parse()
                .unwrap_or(d.mouse_sensitivity),
            window_width: text(&self.xcl_form.width).parse().unwrap_or(d.window_width),
            window_height: text(&self.xcl_form.height)
                .parse()
                .unwrap_or(d.window_height),
            d3d12_adapter: Some(text(&self.xcl_form.adapter))
                .filter(|s| !s.is_empty())
                .unwrap_or_else(|| "auto".into()),
        }
    }

    /// Writes xcl.toml if the options differ from what is there.
    fn commit_xcl(&mut self, cx: &mut Context<Self>) {
        let Some(game) = self.game().cloned() else {
            return;
        };
        if game.runtime != Runtime::Xcl {
            return;
        }
        let opts = self.xcl_options(cx);
        if opts == self.xcl_form.on_disk {
            return;
        }
        if xcl_config::save(
            &backend::xcl_toml(&self.settings, &game),
            &opts,
            game.console.xcl_device_type(),
        )
        .is_ok()
        {
            self.xcl_form.on_disk = opts;
        }
        cx.notify();
    }

    fn commit_settings(&mut self, cx: &mut Context<Self>) {
        let f = &self.settings_form;
        let path = |e: &Entity<InputState>| {
            let v = e.read(cx).value().trim().trim_matches('"').to_string();
            (!v.is_empty()).then(|| PathBuf::from(v))
        };
        let mut s = self.settings.clone();
        s.victory_exe = path(&f.victory_exe);
        s.xcl_exe = path(&f.xcl_exe);
        s.victory_cache_dir = path(&f.victory_cache);
        s.victory_data_dir = path(&f.victory_data);
        s.fidelityfx_dir = path(&f.fidelityfx);
        s.xcl_data_root = path(&f.xcl_data);
        s.xcl_dxc_dir = path(&f.xcl_dxc);
        s.launch_prefix = f.prefix.read(cx).value().trim().to_string();
        s.jobs = f.jobs.read(cx).value().trim().parse().unwrap_or(0);
        if s != self.settings {
            self.settings = s;
            self.save_quiet();
            cx.notify();
        }
    }

    // ---- actions ----------------------------------------------------------

    fn select(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        self.selected = Some(ix);
        self.page = Page::Game;
        self.fill_game_form(window, cx);
        cx.notify();
    }

    fn add_game(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some("Add game folder".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(folder) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| this.add_folder(folder, window, cx));
        })
        .detach();
    }

    fn add_folder(&mut self, folder: PathBuf, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(i) = self.settings.games.iter().position(|g| g.folder == folder) {
            self.select(i, window, cx);
            return;
        }
        let info = gamedir::read(&folder);
        let game = Game {
            name: info.suggested_name(&folder),
            runtime: info.suggested_runtime(),
            folder: folder.clone(),
            ..Game::default()
        };
        let note = match gamedir::find_exe(&folder, &info) {
            Ok(exe) => Notification::success(format!(
                "Added {} ({}, runs with {})",
                game.name,
                exe.file_name().unwrap_or_default().to_string_lossy(),
                game.runtime.label()
            )),
            Err(e) => Notification::warning(format!("Added {}, but: {e}", game.name)),
        };
        self.settings.games.push(game);
        self.save(window, cx);
        window.push_notification(note, cx);
        self.select(self.settings.games.len() - 1, window, cx);
    }

    /// Asks before removing game `ix` from the library.
    fn confirm_remove(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        let Some(game) = self.settings.games.get(ix) else {
            return;
        };
        let (name, folder) = (game.name.clone(), game.folder.clone());
        let this = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |dialog, _, _| {
            let (this, folder) = (this.clone(), folder.clone());
            dialog
                .confirm()
                .title(format!("Remove {name}?"))
                .description(format!(
                    "It leaves the library only; the files in {} are untouched.",
                    folder.display()
                ))
                .ok_text("Remove")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    let _ = this.update(cx, |this, cx| {
                        // by folder, not index: the list may change while the dialog is open
                        if let Some(i) = this.settings.games.iter().position(|g| g.folder == folder)
                        {
                            this.remove_game(i, window, cx);
                        }
                    });
                    true
                })
        });
    }

    fn remove_game(&mut self, ix: usize, window: &mut Window, cx: &mut Context<Self>) {
        if ix >= self.settings.games.len() {
            return;
        }
        let name = self.settings.games.remove(ix).name;

        self.selected = match self.selected {
            _ if self.settings.games.is_empty() => None,
            Some(s) if s > ix => Some(s - 1),
            Some(s) if s == ix => Some(s.saturating_sub(1)),
            s => s,
        };
        self.save(window, cx);
        self.fill_game_form(window, cx);
        window.push_notification(
            Notification::info(format!(
                "Removed {name} from the library (its files are untouched)"
            )),
            cx,
        );
        cx.notify();
    }

    fn update_game(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        f: impl FnOnce(&mut Game),
    ) {
        let Some(game) = self.selected.and_then(|i| self.settings.games.get_mut(i)) else {
            return;
        };
        let before = game.runtime;
        f(game);
        let switched_runtime = before != game.runtime;
        self.save(window, cx);
        if switched_runtime {
            // the XCL options belong to XCL's data folder
            self.fill_game_form(window, cx);
        }
        cx.notify();
    }

    fn browse(&mut self, field: PathField, window: &mut Window, cx: &mut Context<Self>) {
        let files = matches!(
            field,
            PathField::GameExe | PathField::VictoryExe | PathField::XclExe
        );
        let picked = cx.prompt_for_paths(PathPromptOptions {
            files,
            directories: !files,
            multiple: false,
            prompt: Some("Select".into()),
        });
        cx.spawn_in(window, async move |this, cx| {
            let Ok(Ok(Some(paths))) = picked.await else {
                return;
            };
            let Some(path) = paths.into_iter().next() else {
                return;
            };
            let _ = this.update_in(cx, |this, window, cx| {
                let f = &this.settings_form;
                let target = match field {
                    PathField::GameExe => &this.game_form.exe,
                    PathField::VictoryExe => &f.victory_exe,
                    PathField::XclExe => &f.xcl_exe,
                    PathField::VictoryCache => &f.victory_cache,
                    PathField::VictoryData => &f.victory_data,
                    PathField::FidelityFx => &f.fidelityfx,
                    PathField::XclData => &f.xcl_data,
                    PathField::XclDxc => &f.xcl_dxc,
                }
                .clone();
                target.update(cx, |s, cx| {
                    s.set_value(path.display().to_string(), window, cx)
                });
            });
        })
        .detach();
    }

    fn start(&mut self, action: Action, window: &mut Window, cx: &mut Context<Self>) {
        if self.running.is_some() {
            window.push_notification(
                Notification::warning("Something is already running; stop it first."),
                cx,
            );
            return;
        }
        let Some(game) = self.game().cloned() else {
            return;
        };
        if game.runtime == Runtime::Xcl && action == Action::Play {
            // the console model goes through xcl.toml
            let opts = self.xcl_options(cx);
            if let Err(e) = xcl_config::save(
                &backend::xcl_toml(&self.settings, &game),
                &opts,
                game.console.xcl_device_type(),
            ) {
                window.push_notification(Notification::error(format!("xcl.toml: {e:#}")), cx);
                return;
            }
            self.xcl_form.on_disk = opts;
        }
        let launch = match backend::build(&self.settings, &game, action) {
            Ok(l) => l,
            Err(e) => {
                window.push_notification(Notification::error(e), cx);
                return;
            }
        };
        self.log.clear();
        self.seen = 0;
        self.last_exit = None;
        self.log_title = format!("{} · {}", game.name, action.label()).into();
        self.push_log(format!("> {}", launch.display()));
        match Running::start(&launch) {
            Ok(r) => self.running = Some(r),
            Err(e) => {
                self.push_log(format!("could not start {}: {e}", launch.program.display()));
                window.push_notification(Notification::error(format!("Could not start: {e}")), cx);
                cx.notify();
                return;
            }
        }
        cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor()
                    .timer(Duration::from_millis(100))
                    .await;
                let keep_going = this.update(cx, |this, cx| this.poll(cx));
                if !matches!(keep_going, Ok(true)) {
                    break;
                }
            }
        })
        .detach();
        cx.notify();
    }

    /// Moves new output into the log; false once the process is gone.
    fn poll(&mut self, cx: &mut Context<Self>) -> bool {
        let Some(running) = self.running.as_mut() else {
            return false;
        };
        let exit = running.try_exit();
        if exit.is_some() {
            // let the reader threads catch the last lines
            std::thread::sleep(Duration::from_millis(30));
        }
        let (lines, total) = running.lines_since(self.seen);
        self.seen = total;
        let had = !lines.is_empty();
        for l in lines {
            self.push_log(l);
        }
        if let Some(exit) = exit {
            self.push_log(match &exit {
                Exit::Code(0) => "— finished".to_owned(),
                Exit::Code(c) => format!("— exited with code {c}"),
                Exit::Killed => "— stopped".to_owned(),
            });
            self.last_exit = Some(exit);
            self.running = None;
            cx.notify();
            return false;
        }
        if had {
            cx.notify();
        }
        true
    }

    fn push_log(&mut self, line: String) {
        self.log.push(line.into());
        if self.log.len() > MAX_LOG {
            let extra = self.log.len() - MAX_LOG;
            self.log.drain(..extra);
        }
        self.log_scroll
            .scroll_to_item(self.log.len() - 1, ScrollStrategy::Bottom);
    }

    fn stop(&mut self, cx: &mut Context<Self>) {
        if let Some(r) = self.running.as_mut() {
            r.kill();
        }
        cx.notify();
    }

    fn open_path(&self, path: PathBuf, window: &mut Window, cx: &mut App) {
        if path.exists() {
            cx.open_with_system(&path);
        } else {
            window.push_notification(
                Notification::info(format!(
                    "{} does not exist yet; it appears after the first run.",
                    path.display()
                )),
                cx,
            );
        }
    }

    // ---- rendering --------------------------------------------------------

    fn render_sidebar(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let busy = self.running.is_some();
        let games = self.settings.games.iter().enumerate().map(|(i, g)| {
            let active = self.page == Page::Game && self.selected == Some(i);
            let name: SharedString = if g.name.trim().is_empty() {
                "Untitled".into()
            } else {
                g.name.clone().into()
            };
            h_flex()
                .id(("game", i))
                .group("game-row")
                .pl_3()
                .pr_1()
                .py_1()
                .gap_2()
                .rounded(theme.radius)
                .cursor_pointer()
                .when(active, |d| {
                    d.bg(theme.accent).text_color(theme.accent_foreground)
                })
                .hover(|d| d.bg(theme.accent.opacity(0.6)))
                .child(
                    div()
                        .flex_1()
                        .overflow_hidden()
                        .text_ellipsis()
                        .whitespace_nowrap()
                        .child(name),
                )
                .child(
                    // appears while the game row is hovered
                    div()
                        .opacity(0.)
                        .group_hover("game-row", |s| s.opacity(1.))
                        .child(
                            Button::new(("remove-game", i))
                                .icon(IconName::Trash)
                                .ghost()
                                .xsmall()
                                .tooltip("Remove from library")
                                .disabled(busy)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.confirm_remove(i, window, cx);
                                })),
                        ),
                )
                .on_click(cx.listener(move |this, _, window, cx| this.select(i, window, cx)))
        });
        v_flex()
            .w(px(250.))
            .h_full()
            .flex_none()
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            .p_3()
            .gap_1()
            .child(
                div()
                    .px_3()
                    .pb_2()
                    .text_xs()
                    .font_semibold()
                    .text_color(theme.muted_foreground)
                    .child("LIBRARY"),
            )
            .child(
                v_flex()
                    .id("games")
                    .flex_1()
                    .gap_1()
                    .overflow_y_scrollbar()
                    .children(games)
                    .when(self.settings.games.is_empty(), |d| {
                        d.child(
                            div()
                                .px_3()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child("No games yet."),
                        )
                    }),
            )
            .child(
                h_flex()
                    .pt_2()
                    .gap_1()
                    .border_t_1()
                    .border_color(theme.sidebar_border)
                    .child(
                        Button::new("settings")
                            .icon(IconName::Settings)
                            .label("Settings")
                            .ghost()
                            .flex_1()
                            .selected(self.page == Page::Settings)
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.page = Page::Settings;
                                cx.notify();
                            })),
                    )
                    .child(
                        Button::new("add-game")
                            .icon(IconName::Plus)
                            .outline()
                            .tooltip("Add game folder (the one with MicrosoftGame.config)")
                            .on_click(cx.listener(|this, _, window, cx| this.add_game(window, cx))),
                    ),
            )
    }

    fn render_game(&mut self, cx: &mut Context<Self>) -> AnyElement {
        let Some(game) = self.game().cloned() else {
            return self.render_empty(cx).into_any_element();
        };
        let theme = cx.theme().clone();
        let busy = self.running.is_some();
        let launch = backend::build(&self.settings, &game, Action::Play);
        let exe = backend::game_exe(&game);

        let header = v_flex()
            .gap_1()
            .child(
                h_flex()
                    .gap_2()
                    .child(div().text_2xl().font_bold().child(if game.name.is_empty() {
                        "Untitled".to_owned()
                    } else {
                        game.name.clone()
                    }))
                    .child(Tag::primary().child(game.runtime.label()))
                    .child(Tag::secondary().child(game.console.label())),
            )
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(game.folder.display().to_string()),
            );

        let play = if busy {
            Button::new("stop")
                .icon(IconName::Square)
                .label("Stop")
                .danger()
                .large()
                .on_click(cx.listener(|this, _, _, cx| this.stop(cx)))
        } else {
            Button::new("play")
                .icon(IconName::ChevronRight)
                .label("Play")
                .primary()
                .large()
                .disabled(launch.is_err())
                .on_click(cx.listener(|this, _, window, cx| this.start(Action::Play, window, cx)))
        };

        let mut actions = h_flex().gap_2().flex_wrap().items_center().child(play);
        if game.runtime == Runtime::Victory {
            let pipelines = self.pipelines;
            actions = actions
                .child(
                    Button::new("warm")
                        .icon(IconName::RefreshCw)
                        .label("Build shader cache")
                        .outline()
                        .disabled(busy || launch.is_err())
                        .tooltip("victory translate --cache: translates every shader ahead of time so the game does not stall on them (minutes)")
                        .on_click(cx.listener(move |this, _, window, cx| {
                            this.start(Action::WarmCache { pipelines }, window, cx)
                        })),
                )
                .child(
                    Switch::new("pipelines")
                        .checked(pipelines)
                        .label("with pipelines (~20 min, per GPU)")
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.pipelines = *checked;
                            cx.notify();
                        })),
                );
        }
        actions = actions
            .child(
                Button::new("check")
                    .icon(IconName::Search)
                    .label(if game.runtime == Runtime::Victory {
                        "Check config"
                    } else {
                        "Inspect exe"
                    })
                    .ghost()
                    .disabled(busy || launch.is_err())
                    .on_click(
                        cx.listener(|this, _, window, cx| this.start(Action::Check, window, cx)),
                    ),
            )
            .child({
                let data = backend::data_folder(&self.settings, &game);
                Button::new("data")
                    .icon(IconName::ExternalLink)
                    .label("Saves & logs")
                    .ghost()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_path(data.clone(), window, cx)
                    }))
            })
            .child({
                let diag = backend::diagnostics_file(&self.settings, &game);
                Button::new("diag")
                    .icon(IconName::TriangleAlert)
                    .label(if game.runtime == Runtime::Victory {
                        "crashes.log"
                    } else {
                        "report.json"
                    })
                    .ghost()
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.open_path(diag.clone(), window, cx)
                    }))
            });

        let problem = launch
            .as_ref()
            .err()
            .cloned()
            .or_else(|| exe.as_ref().err().cloned());

        let runtime_choice = h_flex()
            .gap_1()
            .child(segment(
                "rt-victory",
                "VIctory",
                game.runtime == Runtime::Victory,
                cx.listener(|this, _, window, cx| {
                    this.update_game(window, cx, |g| g.runtime = Runtime::Victory)
                }),
            ))
            .child(segment(
                "rt-xcl",
                "XCL",
                game.runtime == Runtime::Xcl,
                cx.listener(|this, _, window, cx| {
                    this.update_game(window, cx, |g| g.runtime = Runtime::Xcl)
                }),
            ));
        let console_choice = h_flex()
            .gap_1()
            .child(segment(
                "c-x",
                "Series X",
                game.console == Console::SeriesX,
                cx.listener(|this, _, window, cx| {
                    this.update_game(window, cx, |g| g.console = Console::SeriesX)
                }),
            ))
            .child(segment(
                "c-s",
                "Series S",
                game.console == Console::SeriesS,
                cx.listener(|this, _, window, cx| {
                    this.update_game(window, cx, |g| g.console = Console::SeriesS)
                }),
            ));

        let game_section = section("Game")
            .child(field("Runs with", runtime_choice, Some(match game.runtime {
                Runtime::Victory => "VIctory is made for Grand Theft Auto VI.",
                Runtime::Xcl => "XCL runs other Xbox Series X|S titles.",
            })))
            .child(field("Console", console_choice, None))
            .child(field("Name", Input::new(&self.game_form.name), None))
            .child(field(
                "Executable",
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(&self.game_form.exe)))
                    .child(browse_button("browse-exe", PathField::GameExe, cx)),
                Some(match &exe {
                    Ok(p) if game.exe.is_none() => format!("Detected: {}", p.display()),
                    _ => String::new(),
                })
                .filter(|s| !s.is_empty())
                .as_deref(),
            ))
            .child(field("Arguments", Input::new(&self.game_form.args), None))
            .child(field(
                "Environment",
                Textarea::new(&self.game_form.env),
                Some("Debug switches from the runtime's README, e.g. VICTORY_D3D12_DEBUG=1 or XCL_DRED=1."),
            ))
            .child(
                h_flex().justify_end().child(
                    Button::new("remove")
                        .label("Remove from library")
                        .ghost()
                        .small()
                        .disabled(busy)
                        .on_click(cx.listener(|this, _, window, cx| {
                            if let Some(i) = this.selected {
                                this.confirm_remove(i, window, cx);
                            }
                        })),
                ),
            );

        let xcl_section = (game.runtime == Runtime::Xcl).then(|| {
            let km = self.xcl_form.keyboard_mouse;
            section("XCL options")
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(format!("Saved to {}", backend::xcl_toml(&self.settings, &game).display())),
                )
                .child(field("Gamertag", Input::new(&self.xcl_form.gamertag), None))
                .child(field(
                    "Keyboard & mouse",
                    Switch::new("kbm")
                        .checked(km)
                        .label("Play with keyboard and mouse as a gamepad")
                        .on_click(cx.listener(|this, checked: &bool, _, cx| {
                            this.xcl_form.keyboard_mouse = *checked;
                            this.commit_xcl(cx);
                        })),
                    Some("WASD left stick, mouse right stick, Enter/Space A, Esc B, Tab View, P Menu."),
                ))
                .child(field("Mouse sensitivity", Input::new(&self.xcl_form.sensitivity), None))
                .child(field(
                    "Window size",
                    h_flex()
                        .gap_2()
                        .items_center()
                        .child(div().w(px(100.)).child(Input::new(&self.xcl_form.width)))
                        .child("×")
                        .child(div().w(px(100.)).child(Input::new(&self.xcl_form.height))),
                    None,
                ))
                .child(field("GPU", Input::new(&self.xcl_form.adapter), None))
        });

        let command = section("Command").child(match &launch {
            Ok(l) => command_box(l, &theme).into_any_element(),
            Err(e) => div()
                .text_sm()
                .text_color(theme.muted_foreground)
                .child(e.clone())
                .into_any_element(),
        });

        v_flex()
            .id("game-page")
            .size_full()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(header)
            .child(actions)
            .children(problem.map(|p| banner(p, &theme)))
            .child(game_section)
            .children(xcl_section)
            .child(command)
            .into_any_element()
    }

    fn render_empty(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        v_flex()
            .size_full()
            .items_center()
            .justify_center()
            .gap_3()
            .child(div().text_xl().font_semibold().child("Your library is empty"))
            .child(
                div()
                    .max_w(px(460.))
                    .text_center()
                    .text_color(theme.muted_foreground)
                    .child("Add the folder of a game you have unpacked (the one with MicrosoftGame.config). The launcher picks the runtime and the executable for you."),
            )
            .child(
                Button::new("add-empty")
                    .icon(IconName::Plus)
                    .label("Add game folder…")
                    .primary()
                    .on_click(cx.listener(|this, _, window, cx| this.add_game(window, cx))),
            )
    }

    fn render_settings(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let f = &self.settings_form;
        let status = |p: &Option<PathBuf>| -> AnyElement {
            match p {
                Some(p) if p.is_file() => Tag::success().child("found").into_any_element(),
                Some(_) => Tag::danger().child("not found").into_any_element(),
                None => Tag::warning().child("not set").into_any_element(),
            }
        };
        let path_row = |label: &'static str,
                        id: &'static str,
                        input: &Entity<InputState>,
                        which: PathField,
                        hint: Option<&str>,
                        extra: Option<AnyElement>,
                        cx: &mut Context<Self>| {
            field(
                label,
                h_flex()
                    .gap_2()
                    .child(div().flex_1().min_w_0().child(Input::new(input)))
                    .children(extra)
                    .child(browse_button(id, which, cx)),
                hint,
            )
        };

        let cpu = match syscheck::missing_cpu_features() {
            Some(m) if m.is_empty() => Tag::success()
                .child("This CPU has every console extension")
                .into_any_element(),
            Some(m) => Tag::danger()
                .child(format!(
                    "This CPU lacks {}: titles would crash",
                    m.join(", ")
                ))
                .into_any_element(),
            None => Tag::danger().child("Not an x86-64 CPU").into_any_element(),
        };

        v_flex()
            .id("settings-page")
            .size_full()
            .overflow_y_scrollbar()
            .p_6()
            .gap_5()
            .child(div().text_2xl().font_bold().child("Settings"))
            .child(
                div().text_sm().text_color(theme.muted_foreground).child(
                    "Point the launcher at the runtimes you built. VIctory: cargo build --release -p victory. XCL: cargo build --release --workspace.",
                ),
            )
            .child(
                section("Runtimes")
                    .child(path_row("victory.exe", "b-victory", &f.victory_exe, PathField::VictoryExe, None, Some(status(&self.settings.victory_exe)), cx))
                    .child(path_row("xcl.exe", "b-xcl", &f.xcl_exe, PathField::XclExe, None, Some(status(&self.settings.xcl_exe)), cx))
                    .when(!cfg!(windows), |d| {
                        d.child(field(
                            "Launch prefix",
                            Input::new(&f.prefix),
                            Some("Both runtimes are Windows programs; elsewhere they need a prefix such as wine."),
                        ))
                    }),
            )
            .child(
                section("VIctory")
                    .child(path_row("Cache folder", "b-vcache", &f.victory_cache, PathField::VictoryCache, Some("Translated shaders (~1.3 GB) and the pipeline library."), None, cx))
                    .child(path_row("Data folder", "b-vdata", &f.victory_data, PathField::VictoryData, Some("Saves, settings and crashes.log."), None, cx))
                    .child(path_row("FidelityFX", "b-ffx", &f.fidelityfx, PathField::FidelityFx, Some("PC upscaler instead of the console build (Series S mode)."), None, cx))
                    .child(field("Shader workers", Input::new(&f.jobs), Some("Threads for Build shader cache."))),
            )
            .child(
                section("XCL")
                    .child(path_row("Data root", "b-xdata", &f.xcl_data, PathField::XclData, Some("Per-game xcl.toml, saves, overlay and logs."), None, cx))
                    .child(path_row("DXC", "b-dxc", &f.xcl_dxc, PathField::XclDxc, Some("DXC 1.8 or newer is recommended (DirectXShaderCompiler releases, bin\\x64)."), None, cx)),
            )
            .child(
                section("This PC")
                    .child(h_flex().child(cpu))
                    .child(
                        div().text_sm().text_color(theme.muted_foreground).child(
                            "Both runtimes need Windows 10/11 x64 and a Direct3D 12 GPU with shader model 6.6 and mesh shaders. The game needs several GiB of free commit: if crashes.log reports error 1455, enlarge the paging file.",
                        ),
                    ),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(theme.muted_foreground)
                    .child(format!("Launcher settings: {}", Settings::path().display())),
            )
    }

    fn render_log(&mut self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let status = match (&self.running, &self.last_exit) {
            (Some(_), _) => Tag::info().child("running").into_any_element(),
            (None, Some(Exit::Code(0))) => Tag::success().child("finished").into_any_element(),
            (None, Some(Exit::Code(c))) => {
                Tag::danger().child(format!("exit {c}")).into_any_element()
            }
            (None, Some(Exit::Killed)) => Tag::warning().child("stopped").into_any_element(),
            (None, None) => div().into_any_element(),
        };
        let count = self.log.len();
        let mono = mono_font();
        v_flex()
            .h(px(230.))
            .flex_none()
            .border_t_1()
            .border_color(theme.border)
            .child(
                h_flex()
                    .px_4()
                    .py_1p5()
                    .gap_2()
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .text_sm()
                            .font_semibold()
                            .child(self.log_title.clone()),
                    )
                    .child(status)
                    .child(div().flex_1())
                    .child(
                        Button::new("copy-log")
                            .label("Copy")
                            .ghost()
                            .xsmall()
                            .disabled(count == 0)
                            .on_click(cx.listener(|this, _, window, cx| {
                                let text = this
                                    .log
                                    .iter()
                                    .map(|l| l.as_ref())
                                    .collect::<Vec<_>>()
                                    .join("\n");
                                cx.write_to_clipboard(ClipboardItem::new_string(text));
                                window.push_notification(Notification::info("Output copied"), cx);
                            })),
                    )
                    .child(
                        Button::new("clear-log")
                            .label("Clear")
                            .ghost()
                            .xsmall()
                            .disabled(count == 0 || self.running.is_some())
                            .on_click(cx.listener(|this, _, _, cx| {
                                this.log.clear();
                                this.last_exit = None;
                                cx.notify();
                            })),
                    ),
            )
            .child(
                div().flex_1().bg(theme.muted.opacity(0.4)).child(
                    uniform_list(
                        "log",
                        count,
                        cx.processor(move |this, range: std::ops::Range<usize>, _, cx| {
                            let fg = cx.theme().foreground;
                            range
                                .map(|i| {
                                    div()
                                        .px_4()
                                        .text_xs()
                                        .text_color(fg)
                                        .whitespace_nowrap()
                                        .child(this.log[i].clone())
                                })
                                .collect()
                        }),
                    )
                    .font_family(mono)
                    .size_full()
                    .py_1()
                    .track_scroll(&self.log_scroll),
                ),
            )
    }
}

impl Render for Launcher {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().clone();
        let main: AnyElement = match self.page {
            Page::Game => self.render_game(cx),
            Page::Settings => self.render_settings(cx).into_any_element(),
        };
        v_flex()
            .size_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                TitleBar::new().child(
                    h_flex()
                        .gap_2()
                        .child(div().text_sm().font_semibold().child("VI Launcher"))
                        .child(
                            div()
                                .text_xs()
                                .text_color(theme.muted_foreground)
                                .child("for VIctory and XCL"),
                        ),
                ),
            )
            .child(
                h_flex()
                    .flex_1()
                    .min_h_0()
                    .child(self.render_sidebar(cx))
                    .child(
                        v_flex()
                            .flex_1()
                            .min_w_0()
                            .h_full()
                            .child(div().flex_1().min_h_0().child(main))
                            .child(self.render_log(cx)),
                    ),
            )
    }
}

// ---- small building blocks ---------------------------------------------------

fn mono_font() -> SharedString {
    if cfg!(windows) {
        "Consolas".into()
    } else if cfg!(target_os = "macos") {
        "Menlo".into()
    } else {
        "DejaVu Sans Mono".into()
    }
}

fn section(title: &'static str) -> Div {
    v_flex()
        .gap_3()
        .max_w(px(820.))
        .child(div().text_lg().font_semibold().child(title))
}

fn field(label: &'static str, control: impl IntoElement, hint: Option<&str>) -> Div {
    h_flex()
        .items_start()
        .gap_4()
        .child(
            div()
                .w(px(150.))
                .flex_none()
                .pt_1p5()
                .text_sm()
                .child(label),
        )
        .child(
            v_flex()
                .flex_1()
                .min_w_0()
                .gap_1()
                .child(control)
                .children(hint.map(|h| {
                    div()
                        .text_xs()
                        .opacity(0.65)
                        .overflow_hidden()
                        .text_ellipsis()
                        .child(h.to_owned())
                })),
        )
}

fn segment(
    id: &'static str,
    label: &'static str,
    active: bool,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> Button {
    let b = Button::new(id).label(label).small().on_click(on_click);
    if active { b.primary() } else { b.outline() }
}

fn browse_button(id: &'static str, which: PathField, cx: &mut Context<Launcher>) -> Button {
    Button::new(id)
        .label("Browse…")
        .outline()
        .on_click(cx.listener(move |this, _, window, cx| this.browse(which, window, cx)))
}

fn banner(text: String, theme: &gpui_kit::component::Theme) -> impl IntoElement {
    h_flex()
        .max_w(px(820.))
        .gap_2()
        .px_3()
        .py_2()
        .rounded(theme.radius)
        .border_1()
        .border_color(theme.warning)
        .bg(theme.warning.opacity(0.12))
        .text_sm()
        .child(text)
}

fn command_box(launch: &Launch, theme: &gpui_kit::component::Theme) -> impl IntoElement {
    let text = launch.display();
    let copy = text.clone();
    v_flex()
        .gap_2()
        .child(
            div()
                .id("command")
                .p_3()
                .rounded(theme.radius)
                .bg(theme.muted)
                .text_xs()
                .font_family(mono_font())
                .child(text),
        )
        .child(
            h_flex().gap_2().child(
                Button::new("copy-cmd")
                    .label("Copy command")
                    .ghost()
                    .xsmall()
                    .on_click(move |_, window, cx| {
                        cx.write_to_clipboard(ClipboardItem::new_string(copy.clone()));
                        window.push_notification(Notification::info("Command copied"), cx);
                    }),
            ),
        )
        .child(
            div()
                .text_xs()
                .opacity(0.65)
                .child("This is what the launcher runs for you; you never need to type it."),
        )
}
