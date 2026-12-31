#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod actions;
mod app;
mod log_pane;
mod modals;
mod rail;
mod scenario_drawer;
mod sidebar;
mod state;
mod theme;
mod titlebar;
mod tray;
mod ui;

use gpui_kit::{
    AppContext as _, Bounds, TaskExt as _, TitlebarOptions, WindowBounds, WindowOptions, point,
    px, size,
};
use tokio::sync::mpsc;

use crate::{state::XonApp, tray::TrayAction};

fn main() {
    if !tray::acquire_single_instance() {
        return;
    }

    let (tray_tx, mut tray_rx) = mpsc::unbounded_channel::<TrayAction>();
    tray::start_tray(tray_tx);

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1380.), px(820.)),
                    cx,
                ))),
                window_min_size: Some(size(px(960.), px(620.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("XON".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(12.), px(12.))),
                }),
                ..Default::default()
            };

            gpui_kit::open_window(options, cx, |window, cx| {
                let view = cx.new(|cx| XonApp::new(window, cx));
                let close_view = view.clone();
                window.on_window_should_close(cx, move |_window, cx| {
                    let close_action = close_view.read(cx).config.settings.close_action.clone();
                    if close_action == "exit" {
                        close_view.read(cx).shutdown();
                        tray::remove_tray();
                        cx.quit();
                        true
                    } else {
                        tray::hide_main_window();
                        close_view.update(cx, |app, cx| {
                            app.window_visible = false;
                            cx.notify();
                        });
                        false
                    }
                });

                let quit_view = view.clone();
                cx.on_app_quit(move |cx| {
                    quit_view.read(cx).shutdown();
                    tray::remove_tray();
                    std::future::ready(())
                })
                .detach();

                let tray_view = view.clone();
                cx.spawn(async move |cx| {
                    while let Some(act) = tray_rx.recv().await {
                        match act {
                            TrayAction::Show => {
                                tray::show_main_window();
                                let _ = tray_view.update(cx, |app, cx| {
                                    app.window_visible = true;
                                    app.now_ms = xon_core::config::now_ms();
                                    cx.notify();
                                });
                            }
                            TrayAction::StopAll => {
                                let _ = tray_view.update(cx, |app, cx| {
                                    app.stop_all_running(cx);
                                });
                            }
                            TrayAction::Exit => {
                                let _ = cx.update(|cx| {
                                    tray_view.read(cx).shutdown();
                                    tray::remove_tray();
                                    cx.quit();
                                });
                                break;
                            }
                        }
                    }
                })
                .detach();

                tray::capture_main_hwnd();
                view
            })
            .detach_and_log_err(cx);
        });
}
