use gpui_kit::{
    App, Context, Focusable as _, KeyBinding, Menu, MenuItem, OsAction, Window, actions,
    base::{
        Root,
        input::{Copy, Cut, Paste, Redo, SelectAll, Undo},
    },
};

use crate::{Browser, BrowserLaunch, close_browser_window, open_browser, open_settings};

actions!(
    browser,
    [
        Quit,
        Hide,
        Settings,
        NewWindow,
        NewTab,
        NewPrivateTab,
        CloseTab,
        CloseWindow,
        FocusAddress,
        Reload,
        FullScreen,
        Minimize,
        PreviousTab,
        NextTab,
        ZoomIn,
        ZoomOut,
        ZoomReset,
        History,
        ReopenLastClosedTab,
    ]
);

pub(crate) fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-h", Hide, None),
        KeyBinding::new("cmd-,", Settings, None),
        KeyBinding::new("cmd-n", NewWindow, None),
        KeyBinding::new("cmd-t", NewTab, None),
        KeyBinding::new("cmd-shift-n", NewPrivateTab, None),
        KeyBinding::new("cmd-w", CloseTab, None),
        KeyBinding::new("cmd-shift-w", CloseWindow, None),
        KeyBinding::new("cmd-l", FocusAddress, None),
        KeyBinding::new("cmd-r", Reload, None),
        KeyBinding::new("ctrl-cmd-f", FullScreen, None),
        KeyBinding::new("cmd-m", Minimize, None),
        KeyBinding::new("ctrl-shift-tab", PreviousTab, None),
        KeyBinding::new("ctrl-tab", NextTab, None),
        KeyBinding::new("cmd-z", Undo, None),
        KeyBinding::new("cmd-shift-z", Redo, None),
        KeyBinding::new("cmd-x", Cut, None),
        KeyBinding::new("cmd-c", Copy, None),
        KeyBinding::new("cmd-v", Paste, None),
        KeyBinding::new("cmd-a", SelectAll, None),
        KeyBinding::new("cmd-=", ZoomIn, None),
        KeyBinding::new("cmd--", ZoomOut, None),
        KeyBinding::new("cmd-0", ZoomReset, None),
        KeyBinding::new("cmd-y", History, None),
        KeyBinding::new("cmd-shift-t", ReopenLastClosedTab, None),
    ]);

    cx.on_action(|_: &Quit, cx| cx.quit());
    cx.on_action(|_: &Hide, cx| cx.hide());
    cx.on_action(|_: &Settings, cx| open_settings(cx));
    cx.on_action(|_: &NewWindow, cx| open_browser(cx, BrowserLaunch::Blank));
    cx.on_action(|_: &CloseWindow, cx| with_active_window(cx, close_browser_window));
    cx.on_action(|_: &Minimize, cx| with_active_window(cx, |window, _| window.minimize_window()));
    cx.on_action(|_: &FullScreen, cx| with_active_window(cx, |window, _| window.toggle_fullscreen()));
    on_browser_action::<History>(cx, |browser, window, cx| {
        browser.open_tab_at(window, cx, true, Some("ox://history"));
        window.focus(&browser.input.read(cx).focus_handle(cx), cx);
    });
        on_browser_action::<ReopenLastClosedTab>(cx, |browser, window, cx| {
        if browser.last_opened_url.is_none() {
            return;
        }
        let url = browser.last_opened_url.take().unwrap();
        browser.open_tab_at(window, cx, true, Some(&url));
    });
    on_browser_action::<ZoomIn>(cx, |browser, _, cx| {
        zoom_active_tab(browser, cx, |zoom| zoom + 0.1);
    });
    on_browser_action::<ZoomOut>(cx, |browser, _, cx| {
        zoom_active_tab(browser, cx, |zoom| zoom - 0.1);
    });
    on_browser_action::<ZoomReset>(cx, |browser, _, cx| {
        zoom_active_tab(browser, cx, |_| 1.0);
    });

    on_browser_action::<NewTab>(cx, |browser, window, cx| {
        browser.open_tab(window, cx, true);
        window.focus(&browser.input.read(cx).focus_handle(cx), cx);
    });
    on_browser_action::<NewPrivateTab>(cx, |browser, window, cx| {
        browser.open_tab(window, cx, false);
        window.focus(&browser.input.read(cx).focus_handle(cx), cx);
    });
    on_browser_action::<CloseTab>(cx, |browser, window, cx| {
        if browser.tabs.len() == 1 {
            close_browser_window(window, cx);
        } else {
            let id = browser.tabs[browser.active_tab].webview.entity_id();
            browser.close_tab(id, window, cx);
        }
    });
    on_browser_action::<FocusAddress>(cx, |browser, window, cx| {
        window.focus(&browser.input.read(cx).focus_handle(cx), cx);
        browser
            .input
            .update(cx, |input, cx| input.select_all(window, cx));
    });
    on_browser_action::<Reload>(cx, |browser, _, cx| browser.reload_tab(cx));
    on_browser_action::<PreviousTab>(cx, |browser, window, cx| {
        let count = browser.tabs.len();
        browser.activate_tab((browser.active_tab + count - 1) % count, window, cx);
    });
    on_browser_action::<NextTab>(cx, |browser, window, cx| {
        browser.activate_tab((browser.active_tab + 1) % browser.tabs.len(), window, cx);
    });

    cx.set_menus([
        Menu::new("Oxidized").items([
            MenuItem::action("Settings…", Settings),
            MenuItem::separator(),
            MenuItem::action("History", History),
            MenuItem::separator(),
            MenuItem::action("Hide Oxidized", Hide),
            MenuItem::action("Quit Oxidized", Quit),
        ]),
        Menu::new("File").items([
            MenuItem::action("New Window", NewWindow),
            MenuItem::action("New Tab", NewTab),
            MenuItem::action("New Private Tab", NewPrivateTab),
            MenuItem::separator(),
            MenuItem::action("Reopen Closed Tab", ReopenLastClosedTab),
            MenuItem::separator(),
            MenuItem::action("Close Tab", CloseTab),
            MenuItem::action("Close Window", CloseWindow),
        ]),
        Menu::new("Edit").items([
            MenuItem::os_action("Undo", Undo, OsAction::Undo),
            MenuItem::os_action("Redo", Redo, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action("Cut", Cut, OsAction::Cut),
            MenuItem::os_action("Copy", Copy, OsAction::Copy),
            MenuItem::os_action("Paste", Paste, OsAction::Paste),
            MenuItem::os_action("Select All", SelectAll, OsAction::SelectAll),
        ]),
        Menu::new("View").items([
            MenuItem::action("Reload Page", Reload),
            MenuItem::action("Focus Address Bar", FocusAddress),
            MenuItem::separator(),
            MenuItem::action("Zoom In", ZoomIn),
            MenuItem::action("Zoom Out", ZoomOut),
            MenuItem::action("Reset Zoom", ZoomReset),
            MenuItem::separator(),
            MenuItem::action("Toggle Full Screen", FullScreen),
        ]),
        Menu::new("Window").items([
            MenuItem::action("Minimize", Minimize),
            MenuItem::separator(),
            MenuItem::action("Select Previous Tab", PreviousTab),
            MenuItem::action("Select Next Tab", NextTab),
        ]),
    ]);
}

fn zoom_active_tab(browser: &Browser, cx: &App, adjust: impl FnOnce(f64) -> f64) {
    let webview = browser.tabs[browser.active_tab].webview.read(cx);
    let zoom = ((adjust(webview.zoom()) * 10.0).round() / 10.0).clamp(0.5, 3.0);
    if let Err(error) = webview.set_zoom(zoom) {
        eprintln!("Could not change page zoom: {error}");
    }
}

fn with_active_window(cx: &mut App, action: impl FnOnce(&mut Window, &mut App) + 'static) {
    if let Some(handle) = cx.active_window() {
        // Global actions can run while GPUI is dispatching through this window.
        cx.defer(move |cx| {
            let _ = handle.update(cx, |_, window, cx| action(window, cx));
        });
    }
}

// Browser commands also need to work when the native page or no GPUI element has focus.
fn on_browser_action<A: gpui_kit::Action>(
    cx: &mut App,
    action: fn(&mut Browser, &mut Window, &mut Context<Browser>),
) {
    cx.on_action(move |_: &A, cx| {
        if let Some(handle) = cx.active_window() {
            cx.defer(move |cx| {
                let _ = handle.update(cx, |_, window, cx| {
                    if let Some(Some(root)) = window.root::<Root>()
                        && let Ok(browser) = root.read(cx).view().clone().downcast::<Browser>()
                    {
                        browser.update(cx, |browser, cx| action(browser, window, cx));
                    }
                });
            });
        }
    });
}
