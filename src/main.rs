use gpui_kit::component::{
    ActiveTheme, Disableable, IndexPath, Sizable, TITLE_BAR_HEIGHT, Theme, ThemeMode, TitleBar,
    button::{Button, ButtonVariants},
    searchable_list::SearchableVec,
    select::{Select, SelectEvent, SelectState},
};
use gpui_kit::*;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
pub mod prompt;
mod settings;
mod tabbar;
use gpui_webview::WebView;
use tabbar::Tab;
use settings::{Config, SettingsWindow};
use gpui_kit::assets::IconName;


use gpui_kit::{AppContext};
use std::time::{Duration};
use rusqlite::{Connection};

const HISTORY_RANGES: [(&str, Option<&str>); 5] = [
    ("All time", None),
    ("Last day", Some("-1 day")),
    ("Last week", Some("-7 days")),
    ("Last month", Some("-1 month")),
    ("Last year", Some("-1 year")),
];

struct Browser {
      tabs: Vec<Tab>,
      active_tab: usize,
      tab_scroll: ScrollHandle,
      input: Entity<InputState>,
      history_db: Connection,
      history_range: Entity<SelectState<SearchableVec<&'static str>>>,
      _history_range_subscription: Subscription,
      _input_subscription: Subscription,
      _appearance_subscription: Subscription,
      _address_sync: Task<()>,
      side_panel: Option<Entity<WebView>>,
      new_tab_menu: Option<EntityId>,
}

const BROWSER_TITLE_BAR_HEIGHT: Pixels = px(44.);

static BUILT_IN_PROTOCOL: &'static str = "rb://";

impl Browser {
    fn web_theme(window: &Window) -> wry::Theme {
        if ThemeMode::from(window.appearance()).is_dark() {
            wry::Theme::Dark
        } else {
            wry::Theme::Light
        }
    }

    fn web_user_agent() -> &'static str {
        match std::env::consts::OS {
            "windows" => "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",

            "macos" => "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",

            "linux" => "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",

            _ => "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",
        }
    }

    fn build_tab(window: &mut Window, cx: &mut App, add_to_history: bool) -> wry::Result<Tab> {
        let builder = wry::WebViewBuilder::new()
            .with_devtools(true)
            .with_user_agent(Self::web_user_agent())
            .with_back_forward_navigation_gestures(true);
        let builder = builder.with_incognito(!add_to_history);
        let tab = Tab::new(builder, Config::get_or_default("default_url"), add_to_history, window, cx)?;
        if let Err(error) = tab.webview.read(cx).set_theme(Self::web_theme(window)) {
            eprintln!("Could not update webview appearance: {error}");
        }
        Ok(tab)
    }

    fn show_active_tab(&self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = &self.tabs[self.active_tab];
        self.tab_scroll.scroll_to_item(self.active_tab);
        Self::set_tab_visibility(tab, self.new_tab_menu.is_none() && tab.built_in_url.is_none(), cx);
        self.input.update(cx, |input, cx| input.set_value(tab.address.clone(), window, cx));
        cx.notify();
    }

    fn set_tab_visibility(tab: &Tab, visible: bool, cx: &App) {
        if let Err(error) = tab.webview.read(cx).set_visible(visible) {
            eprintln!("Could not change webview visibility: {error}");
        }
    }

    fn activate_tab(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        if index == self.active_tab {
            return;
        }
        let previous = &mut self.tabs[self.active_tab];
        previous.address = self.input.read(cx).value();
        Self::set_tab_visibility(previous, false, cx);
        self.active_tab = index;
        self.show_active_tab(window, cx);
    }

    fn open_tab(&mut self, window: &mut Window, cx: &mut Context<Self>, add_to_history: bool) {
        match Self::build_tab(window, cx, add_to_history) {
            Ok(tab) => {
                self.tabs.push(tab);
                self.activate_tab(self.tabs.len() - 1, window, cx);
            }
            Err(error) => eprintln!("Could not open tab: {error}"),
        }
    }

    fn select_tab(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(index) = self.tabs.iter().position(|tab| tab.webview.entity_id() == id) {
            self.activate_tab(index, window, cx);
        }
    }

    fn close_tab(&mut self, id: EntityId, window: &mut Window, cx: &mut Context<Self>) {
        let Some(index) = self.tabs.iter().position(|tab| tab.webview.entity_id() == id) else {
            return;
        };
        if self.tabs.len() == 1 {
            self.open_tab(window, cx, self.tabs[index].add_to_history);
            if self.tabs.len() == 1 {
                return;
            }
        }

        if index == self.active_tab {
            Self::set_tab_visibility(&self.tabs[index], false, cx);
            self.tabs.remove(index);
            self.active_tab = index.min(self.tabs.len() - 1);
            self.show_active_tab(window, cx);
        } else {
            self.tabs.remove(index);
            if index < self.active_tab {
                self.active_tab -= 1;
            }
            cx.notify();
        }
    }

    fn open_side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side_panel.is_some() {
            return;
        }

        let builder = wry::WebViewBuilder::new()
            .with_user_agent(Self::web_user_agent())
            .with_visible(self.new_tab_menu.is_none())
            .with_url(Config::get_or_default("default_url"));
        match WebView::build(builder, window, cx) {
            Ok(webview) => {
                if self.new_tab_menu.is_some()
                    && let Err(error) = webview.set_visible(false)
                {
                    eprintln!("Could not hide split view behind menu: {error}");
                }
                if let Err(error) = webview.set_theme(Self::web_theme(window)) {
                    eprintln!("Could not update split view appearance: {error}");
                }
                self.side_panel = Some(cx.new(|_| webview));
                cx.notify();
            }
            Err(error) => eprintln!("Could not open split view: {error}"),
        }
    }

    fn set_new_tab_menu(&mut self, menu: Option<EntityId>, cx: &mut Context<Self>) {
        self.new_tab_menu = menu;
        // Native webviews are painted above GPUI popups on this backend.
        let showing_page = menu.is_none();
        let tab = &self.tabs[self.active_tab];
        Self::set_tab_visibility(tab, showing_page && tab.built_in_url.is_none(), cx);
        if let Some(panel) = &self.side_panel
            && let Err(error) = panel.read(cx).set_visible(showing_page)
        {
            eprintln!("Could not change split view visibility: {error}");
        }
        cx.notify();
    }

    pub fn new(window: &mut Window, cx: &mut App) -> Entity<Self> {
        Theme::sync_system_appearance(Some(window), cx);
        let tab = Self::build_tab(window, cx, true).expect("Failed to create initial tab");
        Self::set_tab_visibility(&tab, true, cx);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(tab.address.clone()));

        let history_range = cx.new(|cx| {
            let options = HISTORY_RANGES.map(|(label, _)| label).to_vec();
            let options = SearchableVec::new(options);
            SelectState::new(options, Some(IndexPath::default()), window, cx)
        });

        cx.new(|cx: &mut Context<Self>| {
            let history_range_subscription =
                cx.subscribe(&history_range, |_, _, _: &SelectEvent<_>, cx| cx.notify());
            let appearance_subscription = cx.observe_window_appearance(window, |browser, window, cx| {
                Theme::sync_system_appearance(Some(window), cx);
                let theme = Self::web_theme(window);
                for webview in browser.tabs.iter().map(|tab| &tab.webview).chain(browser.side_panel.iter()) {
                    if let Err(error) = webview.read(cx).set_theme(theme) {
                        eprintln!("Could not update webview appearance: {error}");
                    }
                }
            });
            let input_subscription = cx.subscribe_in(&input, window, |browser, state, event, window, cx| {
                match event {
                    InputEvent::Change => {}
                    InputEvent::PressEnter { secondary, .. } => {
                        println!("Enter pressed, secondary: {}", secondary);
                        let value = state.read(cx).value();
                        let address = value.trim();
                        let tab = &mut browser.tabs[browser.active_tab];
                        let built_in = address.starts_with(BUILT_IN_PROTOCOL);
                        Self::set_tab_visibility(tab, !built_in, cx);
                        if built_in {
                            tab.built_in_url = Some(address.to_owned().into());
                            browser.input.update(cx, |input, cx| input.set_value(address.to_owned(), window, cx));
                        } else {
                            tab.built_in_url = None;
                            let url = if address.starts_with("http://") || address.starts_with("https://") {
                                address.to_owned()
                            } else {
                                format!("{}{}", Config::get_or_default("search_engine"), address)
                            };
                            tab.webview.update(cx, |view, _| view.load_url(&url));
                        }
                        cx.notify();
                    }
                    InputEvent::Focus => println!("Input focused"),
                    InputEvent::Blur => println!("Input blurred"),
                }
            });

            let history_db = Connection::open("history.db").expect("Failed to open history database");
            history_db.execute(
                "CREATE TABLE IF NOT EXISTS history (id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT NOT NULL, timestamp DATETIME DEFAULT CURRENT_TIMESTAMP)",
                [],
            ).expect("Failed to create history table");

            let address_sync = cx.spawn_in(window, async move |browser, cx| {
                loop {
                    if browser.update_in(cx, |browser, window, cx| {
                        let mut refresh_tabs = false;
                        for (index, tab) in browser.tabs.iter_mut().enumerate() {
                            refresh_tabs |= tab.sync_title();
                            let Ok(url) = tab.webview.read(cx).raw().url() else {
                                continue;
                            };
                            if url.is_empty() || url == tab.last_url
                                || (tab.last_url.is_empty() && url == "about:blank")
                            {
                                refresh_tabs |= tab.sync_favicon();
                                continue;
                            }
                            tab.last_url = url;
                            tab.sync_favicon();
                            if tab.add_to_history && let Err(error) = browser.history_db.execute(
                                "INSERT INTO history (url) VALUES (?1)",
                                [tab.last_url.as_str()],
                            ) {
                                eprintln!("Could not record history: {error}");
                            }
                            if tab.built_in_url.is_none() {
                                tab.address = tab.last_url.clone().into();
                                if index == browser.active_tab
                                    && browser.input.read(cx).value() != tab.address
                                {
                                    browser.input.update(cx, |input, cx| {
                                        input.set_value(tab.address.clone(), window, cx);
                                    });
                                }
                            }
                            refresh_tabs = true;
                        }
                        if refresh_tabs {
                            cx.notify();
                        }
                    }).is_err() {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                }
            });
            Self {
                tabs: vec![tab],
                active_tab: 0,
                tab_scroll: ScrollHandle::new(),
                side_panel: None,
                new_tab_menu: None,
                input,
                history_db,
                history_range,
                _history_range_subscription: history_range_subscription,
                _input_subscription: input_subscription,
                _appearance_subscription: appearance_subscription,
                _address_sync: address_sync,
            }
        })
    }
}

fn render_built_in_page(url: &str, browser: &Browser, cx: &Context<Browser>) -> impl IntoElement {
    let page = div().id("built-in-page").size_full().overflow_y_scroll().p_6();
    if url.trim_end_matches('/') != "rb://history" {
        return page.child("Unknown built-in page");
    }

    let selected = browser.history_range.read(cx).selected_value().copied();
    let range = HISTORY_RANGES
        .iter()
        .find(|(label, _)| Some(*label) == selected)
        .and_then(|(_, range)| *range);
    let entries = (|| -> rusqlite::Result<Vec<(String, String)>> {
        let mut query = browser.history_db.prepare(
            "SELECT url, timestamp FROM history
             WHERE ?1 IS NULL OR timestamp >= datetime('now', ?1)
             ORDER BY id DESC",
        )?;
        query.query_map([range], |row| Ok((row.get(0)?, row.get(1)?)))?.collect()
    })();

    let browser_handle = cx.weak_entity();
    let clear_history = Button::new("clear-history")
        .label("Clear History")
        .icon(IconName::ChevronDown)
        .ghost()
        .small()
        .dropdown_menu(move |mut menu, _, _| {
            for (label, range) in [
                ("Last Day", Some("-1 day")),
                ("Last 3 Days", Some("-3 days")),
                ("Last Week", Some("-7 days")),
                ("Last Month", Some("-1 month")),
                ("Last Year", Some("-1 year")),
                ("Clear All", None),
            ] {
                if range.is_none() {
                    menu = menu.separator();
                }
                let browser = browser_handle.clone();
                menu = menu.item(PopupMenuItem::new(label).on_click(move |_, _, cx| {
                    let _ = browser.update(cx, |browser, cx| {
                        match browser.history_db.execute(
                            "DELETE FROM history WHERE ?1 IS NULL OR timestamp >= datetime('now', ?1)",
                            [range],
                        ) {
                            Ok(_) => cx.notify(),
                            Err(error) => eprintln!("Could not clear history: {error}"),
                        }
                    });
                }));
            }
            menu
        });

    let page = page
        .child(div().text_xl().mb_4().child("History"))
        .child(
            div()
                .flex()
                .items_center()
                .gap_3()
                .mb_4()
                .child(div().w(px(160.)).child(Select::new(&browser.history_range)))
                .child(clear_history),
        );
    match entries {
        Ok(entries) if entries.is_empty() => page.child("No visits in this time range."),
        Ok(entries) => page.children(entries.into_iter().map(|(url, timestamp)| {
            let history_url = url.clone();
            div().py_2().child(url).child(div().text_sm().child(format!("{timestamp} UTC")))
                .id(format!("history-entry-{}", timestamp))
                .on_click(cx.listener(move |browser, _, window, cx| {
                    let tab = &mut browser.tabs[browser.active_tab];
                    tab.address = history_url.clone().into();
                    tab.built_in_url = None;
                    tab.webview.update(cx, |view, _| view.load_url(&history_url));
                    browser.show_active_tab(window, cx);
                }))
        })),
        Err(error) => {
            eprintln!("Could not read history: {error}");
            page.child("Could not load browsing history.")
        }
    }
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let tab = &self.tabs[self.active_tab];
        let back_webview = tab.webview.clone();
        let forward_webview = tab.webview.clone();
        let reload_webview = tab.webview.clone();
        let home_webview = tab.webview.clone();
        let theme = cx.theme();

        let built_in = tab.built_in_url.is_some();
        let page = div().flex_1().min_w_0().min_h_0();
        let page = match &tab.built_in_url {
            Some(url) => page.child(render_built_in_page(url, self, cx)),
            None => page.child(tab.webview.clone()),
        };
        let content = div()
            .flex()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(page)
            .when_some(self.side_panel.as_ref(), |content, panel| {
                content.child(
                    div()
                        .flex()
                        .flex_col()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .border_l_1()
                        .border_color(theme.border)
                        .child(
                            div().flex().justify_end().px_2().child(
                                Button::new("close-split-view")
                                    .ghost()
                                    .small()
                                    .icon(IconName::Close)
                                    .tooltip("Close split view")
                                    .on_click(cx.listener(|browser, _, _, cx| {
                                        if let Some(panel) = browser.side_panel.take() {
                                            let _ = panel.read(cx).set_visible(false);
                                        }
                                        cx.notify();
                                    })),
                            ),
                        )
                        .child(div().flex_1().min_h_0().child(panel.clone())),
                )
            });

        let toolbar = div()
            .flex()
            .items_center()
            .flex_1()
            .min_w_0()
            .gap_3()
            .pr_3()
            .child(
                div()
                    .flex()
                    .items_center()
                    .flex_shrink_0()
                    .gap_1()
                    .rounded_lg()
                    .px_1()
                    .py_0p5()
                    .bg(theme.muted)
                    .child(
                        Button::new("Back")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowLeft)
                            .tooltip("Back")
                            .on_click(cx.listener(move |browser, _, window, cx| {
                                if browser.tabs[browser.active_tab].built_in_url.take().is_some() {
                                    let webview = back_webview.read(cx);
                                    let url = webview.raw().url().unwrap_or_default();
                                    if let Err(error) = webview.set_visible(true) {
                                        eprintln!("Could not show webview: {error}");
                                    }
                                    browser.input.update(cx, |input, cx| input.set_value(url, window, cx));
                                    cx.notify();
                                    return;
                                }
                                if let Err(error) = back_webview.read(cx).raw().go_back() {
                                    eprintln!("Could not go back: {error}");
                                }
                            })),
                    )
                    .child(
                        Button::new("Forward")
                            .ghost()
                            .small()
                            .icon(IconName::ArrowRight)
                            .tooltip("Forward")
                            .disabled(built_in)
                            .on_click(move |_, _, cx| {
                                if let Err(error) =
                                    forward_webview.read(cx).raw().go_forward()
                                {
                                    eprintln!("Could not go forward: {error}");
                                }
                            }),
                    )
                    .child(
                        Button::new("Reload")
                            .ghost()
                            .small()
                            .icon(IconName::RotateCw)
                            .tooltip("Reload")
                            .disabled(built_in)
                            .on_click(move |_, _, cx| {
                                if let Err(error) = reload_webview.read(cx).raw().reload() {
                                    eprintln!("Could not reload: {error}");
                                }
                            }),
                    ).child(
                        Button::new("Settings")
                            .ghost()
                            .small()
                            .icon(IconName::Settings)
                            .tooltip("Settings")
                            .on_click(move |_, _, cx| {
                                open_window(WindowOptions::default(), cx, |window, cx| {
                                    cx.new(|cx| SettingsWindow::new(window, cx))
                                })
                                .detach_and_log_err(cx);
                            }),
                    ).child(
                        Button::new("Home")
                            .ghost()
                            .small()
                            .icon(IconName::House)
                            .tooltip("Home")
                            .disabled(built_in)
                            .on_click(move |_, _, cx| {
                                let default_url = Config::get_or_default("default_url");
                                home_webview.update(cx, |view, _| {
                                    view.load_url(&default_url)
                                });
                            }),
                    ).child(
                        Button::new("History")
                        .ghost()
                        .small()
                        .icon(IconName::Clock)
                        .tooltip("History")
                        .on_click(cx.listener(|browser, _, window, cx| {
                            let tab = &mut browser.tabs[browser.active_tab];
                            tab.address = "rb://history".into();
                            tab.built_in_url = Some(tab.address.clone());
                            browser.show_active_tab(window, cx);
                        })),
                    ),
            )
            .child(tabbar::render_tabbar(self, cx));

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                TitleBar::new()
                    .h(BROWSER_TITLE_BAR_HEIGHT)
                    .bg(theme.background)
                    .border_color(theme.border)
                    .child(toolbar),
            )
            .child(content)
    }
}

fn main() {

    #[cfg(target_os = "windows")]
    unsafe {
        std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "true");
    }

    application()
        .with_assets(assets::AllAssets)
        .run(|cx| {
            init(cx);

            let mut options = TitleBar::window_options();
            if let Some(titlebar) = &mut options.titlebar {
                // Center the native macOS controls in the taller browser title bar.
                let inset = px(9.) + (BROWSER_TITLE_BAR_HEIGHT - TITLE_BAR_HEIGHT) / 2.;
                titlebar.traffic_light_position = Some(point(px(9.), inset));
            }
            if cfg!(target_os = "linux") {
                options.window_decorations = Some(WindowDecorations::Client);
            }
            open_window(options, cx, Browser::new).detach_and_log_err(cx);
        });
}
