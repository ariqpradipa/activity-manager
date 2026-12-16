//! Activity Manager — Next-generation native cross-platform Activity Monitor
//! for macOS, Linux (Wayland & X11), and Windows built with Rust & GPUI.

#![cfg_attr(
    all(target_os = "windows", not(debug_assertions)),
    windows_subsystem = "windows"
)]

use activity_manager::ui::app_view::{
    ActivityManagerView, CycleTheme, FocusSearch, ForceQuitSelected, QuitApp, QuitSelected,
    RefreshNow, ResetColumns, ShowPerformance, ShowPorts, ShowProcesses, ToggleInspector,
    TogglePause, ViewFlat, ViewGrouped, ViewTree, bind_app_keys,
};
use activity_manager::ui::search_input::bind_search_keys;
use gpui::{
    App, Bounds, Menu, MenuItem, SystemMenuType, TitlebarOptions, WindowBackgroundAppearance,
    WindowBounds, WindowDecorations, WindowOptions, point, prelude::*, px, size,
};
use gpui_platform::application;

fn open_main_window(cx: &mut App) {
    let minimum = size(px(960.), px(600.));
    let mut initial = size(px(1320.), px(820.));
    if let Some(display) = cx.primary_display() {
        let work_area = display.visible_bounds().size;
        initial.width = initial
            .width
            .min(work_area.width - px(32.))
            .max(minimum.width);
        initial.height = initial
            .height
            .min(work_area.height - px(32.))
            .max(minimum.height);
    }
    let bounds = Bounds::centered(None, initial, cx);

    #[cfg(target_os = "macos")]
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(minimum),
        titlebar: Some(TitlebarOptions {
            title: Some("Activity Manager".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.0), px(20.0))),
        }),
        window_background: WindowBackgroundAppearance::Blurred,
        focus: true,
        ..Default::default()
    };

    #[cfg(target_os = "windows")]
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(minimum),
        titlebar: Some(TitlebarOptions {
            title: Some("Activity Manager".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_background: WindowBackgroundAppearance::MicaBackdrop,
        focus: true,
        ..Default::default()
    };

    #[cfg(target_os = "linux")]
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(minimum),
        // Wayland resolves the desktop entry by app ID. X11 also needs _NET_WM_ICON.
        icon: Some(std::sync::Arc::new(
            image::load_from_memory(include_bytes!("../assets/icon.png"))
                .expect("bundled Activity Manager icon")
                .thumbnail(128, 128)
                .to_rgba8(),
        )),
        app_id: Some("dev.activitymanager.ActivityManager".into()),
        titlebar: Some(TitlebarOptions {
            title: Some("Activity Manager".into()),
            appears_transparent: true,
            traffic_light_position: None,
        }),
        window_decorations: Some(WindowDecorations::Client),
        window_background: WindowBackgroundAppearance::Opaque,
        focus: true,
        ..Default::default()
    };

    cx.open_window(options, |window, cx| {
        cx.new(|cx| ActivityManagerView::new(window, cx))
    })
    .detach_and_log_err(cx);
}

fn main() {
    let app = application();

    #[cfg(target_os = "macos")]
    app.on_reopen(|cx: &mut App| {
        if cx.windows().is_empty() {
            open_main_window(cx);
        }
        cx.activate(true);
    });

    app.run(|cx: &mut App| {
        // Cargo runs outside the .app bundle, where Finder cannot provide the Dock icon.
        #[cfg(target_os = "macos")]
        if let Some(main) = objc2::MainThreadMarker::new() {
            use objc2::AnyThread;
            use objc2_app_kit::{NSApplication, NSImage};
            use objc2_foundation::NSData;
            let data = NSData::with_bytes(include_bytes!(concat!(
                env!("CARGO_MANIFEST_DIR"),
                "/assets/icon.png"
            )));
            if let Some(icon) = NSImage::initWithData(NSImage::alloc(), &data) {
                // SAFETY: this runs on the main thread with a non-null NSImage.
                unsafe {
                    NSApplication::sharedApplication(main).setApplicationIconImage(Some(&icon))
                };
            }
        }
        bind_app_keys(cx);
        bind_search_keys(cx);

        cx.on_action(|_: &QuitApp, cx: &mut App| {
            cx.quit();
        });

        // On Linux and Windows, closing the main window quits the app cleanly.
        // On macOS, clicking the Dock icon reopens the window via `on_reopen`.
        #[cfg(not(target_os = "macos"))]
        cx.on_window_closed(|cx: &mut App, _window_id| {
            if cx.windows().is_empty() {
                cx.quit();
            }
        })
        .detach();

        #[cfg(target_os = "macos")]
        let app_menu = Menu::new("Activity Manager").items([
            MenuItem::os_submenu("Services", SystemMenuType::Services),
            MenuItem::separator(),
            MenuItem::action("Cycle Appearance (Auto / Dark / Light)", CycleTheme),
            MenuItem::separator(),
            MenuItem::action("Quit Activity Manager", QuitApp),
        ]);

        #[cfg(not(target_os = "macos"))]
        let app_menu = Menu::new("Activity Manager").items([
            MenuItem::action("Cycle Appearance (Auto / Dark / Light)", CycleTheme),
            MenuItem::separator(),
            MenuItem::action("Quit Activity Manager", QuitApp),
        ]);

        let (quit_label, force_quit_label) = if cfg!(windows) {
            ("End Selected Process", "Force Terminate Selected Process")
        } else {
            (
                "Quit Selected Process (SIGTERM)",
                "Force Quit Selected Process (SIGKILL)",
            )
        };

        cx.set_menus([
            app_menu,
            Menu::new("View").items([
                MenuItem::action("Processes", ShowProcesses),
                MenuItem::action("Performance", ShowPerformance),
                MenuItem::action("Ports & Sockets", ShowPorts),
                MenuItem::separator(),
                MenuItem::action("Flat Process List", ViewFlat),
                MenuItem::action("Grouped Apps & Helpers", ViewGrouped),
                MenuItem::action("Process Tree Hierarchy", ViewTree),
                MenuItem::separator(),
                MenuItem::action("Toggle Process Inspector", ToggleInspector),
                MenuItem::action("Reset Column Widths", ResetColumns),
                MenuItem::action("Search Processes", FocusSearch),
                MenuItem::action("Pause / Resume Updates", TogglePause),
                MenuItem::action("Refresh Now", RefreshNow),
            ]),
            Menu::new("Process").items([
                MenuItem::action(quit_label, QuitSelected),
                MenuItem::action(force_quit_label, ForceQuitSelected),
            ]),
        ]);

        // Suppress unused import warning on non-Linux/non-macOS platforms where one of these isn't used.
        let _ = (
            point::<gpui::Pixels>,
            WindowDecorations::Client,
            SystemMenuType::Services,
        );

        open_main_window(cx);
        cx.activate(true);
    });
}
