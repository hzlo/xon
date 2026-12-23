#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod app;
mod hotkey;
mod json_highlight;
mod launcher;
mod launcher_tools;
mod log_pane;
mod modals;
mod scenario_drawer;
mod sidebar;
mod state;
mod theme;
mod tray;

use std::{cell::RefCell, rc::Rc};

use gpui_kit::{
    AnyWindowHandle, AppContext as _, Bounds, Entity, TaskExt as _, TitlebarOptions,
    WindowBounds, WindowOptions, point, px, size,
};
use tokio::sync::mpsc;

use crate::{
    launcher::{LauncherView, open_launcher_window},
    state::XonApp,
    tray::TrayAction,
};

fn main() {
    if !tray::acquire_single_instance() {
        return;
    }

    let initial_cfg = xon_core::config::load_config().unwrap_or_default();
    let (tray_tx, mut tray_rx) = mpsc::unbounded_channel::<TrayAction>();
    tray::start_tray(
        tray_tx.clone(),
        initial_cfg.settings.launcher_enabled,
        initial_cfg.settings.launcher_hotkey,
    );

    gpui_kit::application()
        .with_assets(gpui_kit::assets::AllAssets)
        .run(move |cx| {
            gpui_kit::init(cx);

            let options = WindowOptions {
                window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                    None,
                    size(px(1340.), px(780.)),
                    cx,
                ))),
                window_min_size: Some(size(px(960.), px(620.))),
                titlebar: Some(TitlebarOptions {
                    title: Some("XON".into()),
                    appears_transparent: true,
                    traffic_light_position: Some(point(px(9.), px(9.))),
                }),
                ..Default::default()
            };

            let tx_for_app = tray_tx.clone();
            gpui_kit::open_window(options, cx, move |window, cx| {
                let view = cx.new(|cx| XonApp::new(window, tx_for_app.clone(), cx));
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

                let launcher_slot: Rc<RefCell<Option<(AnyWindowHandle, Entity<LauncherView>)>>> =
                    Rc::new(RefCell::new(None));
                let tray_view = view.clone();
                cx.spawn(async move |cx| {
                    while let Some(act) = tray_rx.recv().await {
                        match act {
                            TrayAction::Show => tray::show_main_window(),
                            TrayAction::ToggleLauncher => {
                                let app_weak = tray_view.downgrade();
                                let slot = Rc::clone(&launcher_slot);
                                let existing = slot.borrow().as_ref().map(|(h, v)| (*h, v.clone()));
                                if let Some((handle, lview)) = existing {
                                    let _ = cx.update(move |cx| {
                                        if tray::is_launcher_visible() {
                                            tray::hide_launcher_window();
                                        } else {
                                            let pinned = lview.read(cx).pinned;
                                            tray::show_launcher_window(pinned);
                                            let _ = handle.update(cx, |_root, win, cx| {
                                                lview.update(cx, |v, cx| v.on_summon(win, cx));
                                            });
                                        }
                                    });
                                } else {
                                    let open_task =
                                        cx.update(move |cx| open_launcher_window(app_weak, cx));
                                    if let Ok((handle, lv)) = open_task.await {
                                        *slot.borrow_mut() = Some((handle, lv));
                                        tray::capture_launcher_hwnd();
                                    }
                                }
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
