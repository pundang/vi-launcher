//! VI Launcher: a native front end for the VIctory and XCL Xbox Series
//! compatibility layers, so nobody needs their command lines.

#![cfg_attr(windows, windows_subsystem = "windows")]

mod backend;
mod gamedir;
mod model;
mod runner;
mod syscheck;
mod ui;
mod xcl_config;

use gpui_kit::component::TitleBar;
use gpui_kit::*;

// Assets only bundles gpui-kit's default icons; any other Lucide icon the UI
// uses must be listed here or it renders blank.
gpui_kit::assets::icon_assets!(ExtraIcons, [Trash]);

struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<std::borrow::Cow<'static, [u8]>>> {
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

fn main() {
    gpui_kit::application().with_assets(AppAssets).run(|cx| {
        gpui_kit::init(cx);
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(1180.), px(820.)),
                cx,
            ))),
            titlebar: Some(TitleBar::title_bar_options()),
            window_min_size: Some(size(px(820.), px(560.))),
            app_id: Some("vi-launcher".into()),
            ..WindowOptions::default()
        };
        gpui_kit::open_window(options, cx, |window, cx| {
            cx.new(|cx| ui::Launcher::new(window, cx))
        })
        .expect("failed to open the launcher window");
        cx.activate(true);
    });
}
