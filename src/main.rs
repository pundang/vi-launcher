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

fn main() {
    gpui_kit::application()
        .with_assets(gpui_kit::assets::Assets)
        .run(|cx| {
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
