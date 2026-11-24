# VI Launcher

A native Windows front end (Rust, `gpui-kit`) for two Xbox Series X|S
compatibility layers, so users never type their command lines:

- **VIctory** (Marvisak/VIctory): made for Grand Theft Auto VI.
- **XCL** (xcl-dev/xcl): the general Xbox Series layer.

The user adds an unpacked game folder (the one holding `MicrosoftGame.config`),
the launcher detects the name, executable and runtime, and runs it.

## Rules

1. **Keep this file up to date.** In every chat, new or continued, update
   AGENTS.md in the same change whenever you add, move or remove a module,
   change a convention, a command, or a setting, or learn something the next
   agent would need. Stale notes here are a bug.
2. **Do not build.** Do not run `cargo build`, `cargo run`, `cargo test`,
   `cargo check` or anything else that compiles or launches the app. The user
   builds and runs it. Say what to run instead.
3. Commit only when asked.
4. **Always use semantic commits** (Conventional Commits) when the user asks
   to commit: `type(scope): summary`, where type is `feat`, `fix`, `refactor`,
   `test`, `docs`, `chore`, `perf` or `style`, and scope is the module
   (`feat(ui): …`, `fix(gamedir): …`, `docs(agents): …`). Split unrelated
   changes into separate commits.

## Layout

| File | What it does |
| --- | --- |
| `src/main.rs` | Opens the window (1180×820, min 820×560). `AppAssets` = gpui-kit's default icons + `ExtraIcons`. |
| `src/ui.rs` | The whole window: `Launcher` view. Left sidebar (game list, rows show only the game name (the runtime tag is on the game page header); each row has a trash button that appears while the row is hovered and asks for confirmation through `open_alert_dialog`, footer with Settings and a `+` button that opens a folder picker), game page or settings page on the right, runtime output log at the bottom. |
| `src/model.rs` | `Settings` and `Game`, saved as TOML at `%APPDATA%\vi-launcher\settings.toml` (write, then rename). `Runtime`, `Console`, `parse_env`, `split_args`. |
| `src/gamedir.rs` | Reads a game folder: `MicrosoftGame.config` (UTF-8 or UTF-16, name matched case-insensitively, since real dumps use `MicrosoftGame.Config`), the executable, the title id, XCL's per-title folder name. `shaders.rpf` + `XboxBvhBuilder.dll` means VIctory. |
| `src/backend.rs` | Builds the command line (`Launch`) for each runtime and action (Play, WarmCache, Check), plus the data, diagnostics and `xcl.toml` paths. The header comment lists both runtimes' CLIs. |
| `src/runner.rs` | Starts a `Launch`, captures stdout and stderr lines, kills it. |
| `src/xcl_config.rs` | Edits XCL's per-title `xcl.toml` in place (`toml_edit`, keeps comments). |
| `src/syscheck.rs` | Checks that the CPU has the console's instruction set extensions. |

## Conventions

- UI uses `gpui-kit` components (`Button`, `Input`, `Tag`, `Switch`, `h_flex`/`v_flex`) and theme colors from `cx.theme()`. Reuse the helpers at the bottom of `ui.rs` (`section`, `field`, `segment`, `browse_button`, `banner`).
- Icons: `gpui_kit::assets::Assets` only bundles gpui-kit's default icons (`default-icons.txt` in gpui-kit-assets). Any other Lucide icon (e.g. `IconName::Trash`) compiles but renders blank unless added to `icon_assets!(ExtraIcons, [...])` in `main.rs`.
- Text fields save as the user types (`commit_*`); explicit actions use `save()`, which shows an error notification.
- Errors shown to users are plain sentences (`Result<_, String>` in backend and gamedir).

## Tests

- Unit tests sit in each module and use `tempfile` folders.
- `backend::tests::real_game` is `#[ignore]`d. It runs against a real game and
  the real runtimes, and needs `VI_GAME_DIR`, `VI_VICTORY_EXE` and `VI_XCL_EXE`.
  The user runs it with `cargo test real_game -- --ignored --nocapture`.
- On this machine: game at `D:\Games\Pirated\GTA 6`, runtimes at
  `C:\Users\pundang\Downloads\victory\target\release\victory.exe` and
  `C:\Users\pundang\Downloads\xcl\target\release\xcl.exe`. Both repos have their
  own AGENTS.md.

## Open issues

- When the app was started from an agent's sandboxed shell, it reported the
  game folder as missing (`Directory.Exists` was false from that shell too), but
  the test run from another shell read it. This is probably the sandbox, not
  the app. Confirm by starting the app normally.
