use gpui_kit::component::{
    ActiveTheme, Disableable, IconName, IndexPath, Sizable, Theme, ThemeMode,
    button::{Button, ButtonVariants},
    searchable_list::SearchableVec,
    select::{Select, SelectEvent, SelectState},
};
use gpui_kit::*;
use gpui_kit::component::input::{Input, InputState, InputEvent};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};

//use gpui_webview::WebView;

use gpui_webview::{WebView};
use gpui_kit::{AppContext};
use std::time::Duration;
use rusqlite::{Connection};

const HISTORY_RANGES: [(&str, Option<&str>); 5] = [
    ("All time", None),
    ("Last day", Some("-1 day")),
    ("Last week", Some("-7 days")),
    ("Last month", Some("-1 month")),
    ("Last year", Some("-1 year")),
];

struct Browser {
      webview: Entity<WebView>,
      input: Entity<InputState>,
      built_in_url: Option<SharedString>,
      history_db: Connection,
      history_range: Entity<SelectState<SearchableVec<&'static str>>>,
      _history_range_subscription: Subscription,
      _input_subscription: Subscription,
      _appearance_subscription: Subscription,
      _address_sync: Task<()>,
}

struct Config;

impl Config {
    const DEFAULT_URL: &'static str = "https://www.google.com";
    const SEARCH_ENGINE: &'static str = "https://www.google.com/search?q=";
    const BUILT_IN_PROTOCOL: &'static str = "rb://";
}

impl Browser {
    fn sync_appearance(window: &mut Window, cx: &mut App, webview: &Entity<WebView>) {
        let mode = ThemeMode::from(window.appearance());
        Theme::change(mode, Some(window), cx);
        let web_theme = if mode.is_dark() {
            wry::Theme::Dark
        } else {
            wry::Theme::Light
        };
        if let Err(error) = webview.read(cx).set_theme(web_theme) {
            eprintln!("Could not update webview appearance: {error}");
        }
    }

    pub fn new(window: &mut Window, cx: &mut gpui_kit::App) -> Entity<Self> {
        let webview = cx.new(|cx| {
            let builder = wry::WebViewBuilder::new();

            let mut builder = builder.with_devtools(true);

let ua = match std::env::consts::OS {
    "windows" => "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",

    "macos" => "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",

    "linux" => "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",

    _ => "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",
};

builder = builder.with_user_agent(ua);


            WebView::build(builder, window, cx).expect("Failed to create WebView")
        });

        Self::sync_appearance(window, cx, &webview);
        let url = Config::DEFAULT_URL;
        webview.update(cx, |view, _| {
            view.load_url(&url);
        });
        let input = cx.new(|cx| InputState::new(window, cx).default_value(url));

        let history_range = cx.new(|cx| {
            let options = HISTORY_RANGES.map(|(label, _)| label).to_vec();
            let options = SearchableVec::new(options);
            SelectState::new(options, Some(IndexPath::default()), window, cx)
        });

        cx.new(|cx: &mut Context<Self>| {
            let history_range_subscription =
                cx.subscribe(&history_range, |_, _, _: &SelectEvent<_>, cx| cx.notify());
            let appearance_subscription = cx.observe_window_appearance(window, |browser, window, cx| {
                Self::sync_appearance(window, cx, &browser.webview);
            });
            let input_subscription = cx.subscribe_in(&input, window, |browser, state, event, window, cx| {
                match event {
                    InputEvent::Change => {}
                    InputEvent::PressEnter { secondary, .. } => {
                        println!("Enter pressed, secondary: {}", secondary);
                        let value = state.read(cx).value();
                        let address = value.trim();
                        let webview = browser.webview.read(cx);
                        let built_in = address.starts_with(Config::BUILT_IN_PROTOCOL);
                        if let Err(error) = webview.set_visible(!built_in) {
                            eprintln!("Could not change webview visibility: {error}");
                        }
                        if built_in {
                            browser.built_in_url = Some(address.to_owned().into());
                            browser.input.update(cx, |input, cx| input.set_value(address.to_owned(), window, cx));
                        } else {
                            browser.built_in_url = None;
                            let url = if address.starts_with("http://") || address.starts_with("https://") {
                                address.to_owned()
                            } else {
                                format!("{}{}", Config::SEARCH_ENGINE, address)
                            };
                            browser.webview.update(cx, |view, _| view.load_url(&url));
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
                let mut last_url = String::new();
                loop {
                    if browser.update_in(cx, |browser, window, cx| {
                        let Ok(url) = browser.webview.read(cx).raw().url() else {
                            return;
                        };
                        if url.is_empty() || url == last_url || (last_url.is_empty() && url == "about:blank") {
                            return;
                        }
                        last_url = url;

                        browser.history_db.execute(
                            "INSERT INTO history (url) VALUES (?1)",
                            [last_url.as_str()],
                        ).expect("Failed to insert history entry");

                        if browser.built_in_url.is_some() {
                            cx.notify();
                        } else if browser.input.read(cx).value().as_ref() != last_url {
                            browser.input.update(cx, |input, cx| {
                                input.set_value(last_url.as_str(), window, cx);
                            });
                        }
                    }).is_err() {
                        break;
                    }
                    cx.background_executor().timer(Duration::from_millis(250)).await;
                }
            });
            Self {
                webview,
                input,
                built_in_url: None,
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
            div().py_2().child(url).child(div().text_sm().child(format!("{timestamp} UTC")))
        })),
        Err(error) => {
            eprintln!("Could not read history: {error}");
            page.child("Could not load browsing history.")
        }
    }
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let back_webview = self.webview.clone();
        let forward_webview = self.webview.clone();
        let reload_webview = self.webview.clone();
        let theme = cx.theme();

        let built_in = self.built_in_url.is_some();
        let content = div()
            .flex_1()
            .min_h_0()
            .w_full()
            .bg(theme.background)
            .text_color(theme.foreground);
        let content = match &self.built_in_url {
            Some(url) => content.child(render_built_in_page(url, self, cx)),
            None => content.child(self.webview.clone()),
        };

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                div()
                    .flex()
                    .items_center()
                    .w_full()
                    .flex_shrink_0()
                    .gap_3()
                    .px_3()
                    .py_2()
                    .bg(theme.background)
                    .border_b_1()
                    .border_color(theme.border)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .flex_shrink_0()
                            .gap_1()
                            .child(
                                Button::new("Back")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ArrowLeft)
                                    .tooltip("Back")
                                    .on_click(cx.listener(move |browser, _, window, cx| {
                                        if browser.built_in_url.take().is_some() {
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
                            ),
                    )
                    .child(
                        Input::new(&self.input)
                            .flex_1()
                            .min_w_0()
                            .rounded_full()
                            .px_3()
                            .bg(theme.muted)
                            .border_color(theme.border),
                    ),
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
        .with_assets(assets::Assets)
        .run(|cx| {
            init(cx);

            open_window(WindowOptions::default(), cx, Browser::new)
            .detach_and_log_err(cx);
        });
}
