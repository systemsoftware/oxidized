use gpui_kit::{component::{
    ActiveTheme, Disableable, IndexPath, Sizable, TITLE_BAR_HEIGHT, Theme, ThemeMode, TitleBar, button::{Button, ButtonVariants}, searchable_list::SearchableVec, select::{Select, SelectEvent, SelectState},
}};
use gpui_kit::*;
use gpui_kit::component::input::{InputEvent, InputState};
use gpui_kit::component::menu::{DropdownMenu as _, PopupMenuItem};
use gpui_kit::prelude::FluentBuilder;
use gpui_kit::http_client::Url;
pub mod prompt;
mod ac;
mod database;
mod link_menu;
#[cfg(target_os = "macos")]
mod menu;
use ac::{AddressBarAutocomplete, fetch_search_suggestions};
use gpui_kit::base::input::{MoveDown, MoveUp};
mod settings;
mod tabbar;
#[cfg(target_os = "macos")]
mod web_permissions;
use gpui_webview::WebView;
use tabbar::Tab;
use settings::{BUNDLED_HOME_URL, Config, SettingsWindow};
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
      autocomplete: AddressBarAutocomplete,
      history_db: Connection,
      history_range: Entity<SelectState<SearchableVec<&'static str>>>,
      _history_range_subscription: Subscription,
      _input_subscription: Subscription,
      _appearance_subscription: Subscription,
      _address_sync: Task<()>,
      side_panel: Option<Entity<WebView>>,
      new_tab_menu: Option<EntityId>,
      favicon_menu: Option<EntityId>,
      bookmarks_menu_open: bool,
      last_opened_url: Option<String>,
}

const BROWSER_TITLE_BAR_HEIGHT: Pixels = px(44.);

static BUILT_IN_PROTOCOL: &'static str = "ox://";

use addr::parse_domain_name;
use url::{Host};

fn resolve_omnibox_input(raw_input: &str) -> String {
    let input = raw_input.trim();

    // Check if the user already provided an explicit scheme
    if let Ok(parsed) = Url::parse(input) {
        if matches!(parsed.scheme(), "http" | "https" | "file" | "data" | "ftp" | "about") {
            return parsed.into();
        }
    }

    // Try prepending "https://" to see if it parses as a valid web destination
    if !input.contains(' ') {
        let with_scheme = format!("https://{}", input);
        if let Ok(parsed) = Url::parse(&with_scheme) {
            let is_navigable = match parsed.host() {
                Some(Host::Domain(domain)) => {
                    domain == "localhost"
                        || (domain.trim_end_matches('.').contains('.')
                            && parse_domain_name(domain).is_ok_and(|name| name.has_known_suffix()))
                }
                // Direct IPv4 or IPv6 addresses
                Some(Host::Ipv4(_)) | Some(Host::Ipv6(_)) => true,
                None => false,
            };

            if is_navigable {
                return parsed.into();
            }
        }
    }

    // Fall back to searching if the input doesn't look like a valid URL
    search_url(input)
}


#[cfg(test)]
mod omnibox_tests {
    use super::{resolve_omnibox_input, search_url};

    #[test]
    fn single_label_hosts_search_without_an_explicit_scheme() {
        for input in ["google", "google.", "google:443"] {
            assert_eq!(resolve_omnibox_input(input), search_url(input));
        }

        for (input, expected) in [
            ("google.com", "https://google.com/"),
            ("https://google", "https://google/"),
            ("localhost:8080", "https://localhost:8080/"),
            ("127.0.0.1", "https://127.0.0.1/"),
            ("[::1]", "https://[::1]/"),
        ] {
            assert_eq!(resolve_omnibox_input(input), expected);
        }
    }
}

fn homepage_url() -> String {
    let home = Config::load_or_default().default_url;
    if cfg!(any(target_os = "windows", target_os = "android")) && home == BUNDLED_HOME_URL {
        "http://ox-home.local/home.html".into()
    } else {
        home
    }
}

fn is_home_url(url: &str, home: &str) -> bool {
    url == home
        || Url::parse(url)
            .is_ok_and(|url| Url::parse(home).is_ok_and(|home| url == home))
}

fn search_url(text: &str) -> String {
    let search_engine = Config::load_or_default().search_engine;
    let query: String = form_urlencoded::byte_serialize(text.as_bytes()).collect();
    format!("{search_engine}{query}")
}

fn native_gpc_available() -> bool {
    #[cfg(target_os = "macos")]
    {
        objc2::available!(macos = 27.0)
    }
    #[cfg(not(target_os = "macos"))]
    {
        false
    }
}

fn load_page(view: &WebView, url: &str) -> wry::Result<()> {
    if !native_gpc_available()
        && Url::parse(url).is_ok_and(|url| matches!(url.scheme(), "http" | "https"))
        && Config::load_or_default().gpc
    {
        let mut headers = wry::http::HeaderMap::new();
        headers.insert("sec-gpc", wry::http::HeaderValue::from_static("1"));
        view.raw().load_url_with_headers(url, headers)
    } else {
        view.raw().load_url(url)
    }
}

fn navigate(view: &WebView, url: &str) {
    if let Err(error) = load_page(view, url) {
        eprintln!("Could not load page: {error}");
    }
}

impl Browser {
    fn webview_builder() -> wry::WebViewBuilder<'static> {
        wry::WebViewBuilder::new()
            .with_user_agent(Self::web_user_agent())
            .with_autoplay(true)
            .with_custom_protocol("ox-home".into(), |_, request| {
                use std::borrow::Cow;
                use wry::http::{HeaderValue, Response, StatusCode, header::CONTENT_TYPE};

                if request.uri().host() == Some("local") && request.uri().path() == "/home.html" {
                    let body = Cow::Borrowed(include_bytes!("home.html").as_slice());
                    let mut response = Response::new(body);
                    response.headers_mut().insert(
                        CONTENT_TYPE,
                        HeaderValue::from_static("text/html; charset=utf-8"),
                    );
                    response
                } else {
                    let mut response = Response::new(Cow::Borrowed(&[][..]));
                    *response.status_mut() = StatusCode::NOT_FOUND;
                    response
                }
            })
    }

    fn open_search_suggestion(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let url = search_url(text);
        let tab = &mut self.tabs[self.active_tab];
        tab.built_in_url = None;
        navigate(tab.webview.read(cx), &url);
        tab.address = if is_home_url(&url, &homepage_url()) {
            SharedString::default()
        } else {
            url.into()
        };
        self.show_active_tab(window, cx);
    }

    fn web_theme(window: &Window) -> wry::Theme {
        if ThemeMode::from(window.appearance()).is_dark() {
            wry::Theme::Dark
        } else {
            wry::Theme::Light
        }
    }

    fn web_user_agent() -> String {
        let user_agent = Config::load_or_default().user_agent;
        if !user_agent.is_empty() {
            return user_agent;
        }

        match std::env::consts::OS {
            "windows" => "Mozilla/5.0 (Windows NT 10.0; Win64; x64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",

            "macos" => "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",

            "linux" => "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/605.1.15 (KHTML, like Gecko) Version/26.0 Safari/605.1.15",

            _ => "Mozilla/5.0 (X11; Linux x86_64) AppleWebKit/537.36 (KHTML, like Gecko) Chrome/159.0.0.0 Safari/537.36",
        }
        .into()
    }

    fn build_tab(
        window: &mut Window,
        cx: &mut App,
        add_to_history: bool,
        url: Option<&str>,
    ) -> wry::Result<Tab> {
        let builder = Self::webview_builder()
            .with_devtools(true)
            .with_back_forward_navigation_gestures(true);
        let builder = builder.with_incognito(!add_to_history);
        let home = homepage_url();
        let url = url.unwrap_or(&home);
        let builder = if !native_gpc_available() && Config::load_or_default().gpc {
            builder.with_initialization_script_for_main_only(
                r#"Object.defineProperty(Navigator.prototype, "globalPrivacyControl", {
                    get: () => true,
                    enumerable: true,
                    configurable: true,
                });"#,
                false,
            )
        } else {
            builder
        };

        let built_in = url.starts_with(BUILT_IN_PROTOCOL);
        let page = if built_in { home.as_str() } else { url };
        let mut tab = Tab::new(builder, page.to_owned(), add_to_history, window, cx)?;
        if built_in {
            tab.built_in_url = Some(url.to_owned().into());
        }
        if !is_home_url(url, &home) {
            tab.address = url.to_owned().into();
        }
        if let Err(error) = tab.webview.read(cx).set_theme(Self::web_theme(window)) {
            eprintln!("Could not update webview appearance: {error}");
        }
        Ok(tab)
    }

    fn show_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.autocomplete.clear();
        let tab = &self.tabs[self.active_tab];
        self.tab_scroll.scroll_to_item(self.active_tab);
        Self::set_tab_visibility(tab, !self.webview_popup_open() && tab.built_in_url.is_none(), cx);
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
        self.open_tab_at(window, cx, add_to_history, None);
    }

    fn open_tab_at(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        add_to_history: bool,
        url: Option<&str>,
    ) {
        match Self::build_tab(window, cx, add_to_history, url) {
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

        self.last_opened_url = Some(self.tabs[self.active_tab].address.clone().into());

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

    fn reload_tab(&self, cx: &App) {
        let tab = &self.tabs[self.active_tab];
        if tab.built_in_url.is_none()
            && let Err(error) = tab.webview.read(cx).raw().reload()
        {
            eprintln!("Could not reload: {error}");
        }
    }

    fn open_side_panel(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.side_panel.is_some() {
            return;
        }

        let builder = Self::webview_builder().with_visible(!self.webview_popup_open());
        let builder = link_menu::install(builder, window, cx, true, |_| {});
        match WebView::build(builder, window, cx) {
            Ok(webview) => {
                if self.webview_popup_open()
                    && let Err(error) = webview.set_visible(false)
                {
                    eprintln!("Could not hide split view behind menu: {error}");
                }
                if let Err(error) = webview.set_theme(Self::web_theme(window)) {
                    eprintln!("Could not update split view appearance: {error}");
                }
                #[cfg(target_os = "macos")]
                let permissions = web_permissions::Delegates::install(webview.raw(), true, window.to_async(cx));
                if let Err(error) = load_page(&webview, &homepage_url()) {
                    eprintln!("Could not load the split view: {error}");
                }
                self.side_panel = Some(cx.new(|_cx| {
                    #[cfg(target_os = "macos")]
                    _cx.on_release(move |_, _| drop(permissions)).detach();
                    webview
                }));
                cx.notify();
            }
            Err(error) => eprintln!("Could not open split view: {error}"),
        }
    }

    fn set_new_tab_menu(&mut self, menu: Option<EntityId>, cx: &mut Context<Self>) {
        self.new_tab_menu = menu;
        self.sync_webview_popup_visibility(cx);
    }

    fn webview_popup_open(&self) -> bool {
        self.new_tab_menu.is_some() || self.favicon_menu.is_some() || self.bookmarks_menu_open
    }

    fn sync_webview_popup_visibility(&self, cx: &mut Context<Self>) {
        let showing_page = !self.webview_popup_open();
        let tab = &self.tabs[self.active_tab];
        Self::set_tab_visibility(tab, showing_page && tab.built_in_url.is_none(), cx);
        if let Some(panel) = &self.side_panel
            && let Err(error) = panel.read(cx).set_visible(showing_page)
        {
            eprintln!("Could not change split view visibility: {error}");
        }
        cx.notify();
    }

    fn cleanup(&mut self, cx: &mut Context<Self>) -> impl Future<Output = ()> + use<> {
        let config = Config::load_or_default();
        if config.clear_history_on_exit
            && let Err(error) = self.history_db.execute("DELETE FROM history", [])
        {
            eprintln!("Could not clear history on exit: {error}");
        }

        if config.save_state_on_exit {
            let urls: Vec<_> = self.tabs.iter()
                .filter(|tab| tab.add_to_history)
                .filter_map(|tab| {
                    if let Some(url) = &tab.built_in_url {
                        return Some(url.to_string());
                    }

                    tab.webview.read(cx).raw().url().ok().filter(|url| !url.is_empty())
                })
                .collect();
            if !urls.is_empty() && let Err(error) = database::save_tabs(&urls) {
                eprintln!("Could not save open tabs: {error}");
            }
        }

        std::future::ready(())
    }

    fn new(
        window: &mut Window,
        cx: &mut App,
        initial_urls: &[String],
        add_to_history: bool,
    ) -> (Entity<Self>, bool) {
        Theme::sync_system_appearance(Some(window), cx);
        let restored = initial_urls.iter()
            .map(|url| Self::build_tab(window, cx, add_to_history, Some(url)))
            .collect::<wry::Result<Vec<_>>>();
        let (mut tabs, restored) = match restored {
            Ok(tabs) => (tabs, true),
            Err(error) => {
                eprintln!("Could not open initial tabs: {error}");
                (Vec::new(), false)
            }
        };
        if tabs.is_empty() {
            tabs.push(Self::build_tab(window, cx, add_to_history, None).expect("Failed to create initial tab"));
        }
        let tab = &tabs[0];
        Self::set_tab_visibility(tab, tab.built_in_url.is_none(), cx);
        let input = cx.new(|cx| InputState::new(window, cx).default_value(tab.address.clone()));

        let history_range = cx.new(|cx| {
            let options = HISTORY_RANGES.map(|(label, _)| label).to_vec();
            let options = SearchableVec::new(options);
            SelectState::new(options, Some(IndexPath::default()), window, cx)
        });

        let browser = cx.new(|cx: &mut Context<Self>| {
            cx.on_app_quit(Self::cleanup).detach();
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
                    InputEvent::Change => {
                        let input = state.read(cx).value();
                        let tab = &browser.tabs[browser.active_tab];
                        if tab.add_to_history && input != tab.address {
                            if let Err(error) = browser.autocomplete.update_suggestions(
                                &browser.history_db,
                                input.trim(),
                            ) {
                                eprintln!("Could not load address suggestions: {error}");
                            }
                            let query = input.trim();
                            if !query.is_empty() && !query.contains("://") {
                                let query = query.to_owned();
                                browser.autocomplete.search_task = Some(cx.spawn_in(window, async move |browser, cx| {
                                    let executor = cx.background_executor();
                                    executor.timer(Duration::from_millis(250)).await;
                                    let suggestions = executor.spawn(async move {
                                        fetch_search_suggestions(&query)
                                    }).await;
                                    if let Some(suggestions) = suggestions {
                                        let _ = browser.update_in(cx, |browser, _, cx| {
                                            browser.autocomplete.append_search_suggestions(suggestions);
                                            cx.notify();
                                        });
                                    }
                                }));
                            }
                        } else {
                            browser.autocomplete.clear();
                        }
                        cx.notify();
                    }
                    InputEvent::PressEnter { .. } => {
                        let value = browser.autocomplete.selected().cloned()
                            .unwrap_or_else(|| state.read(cx).value());
                        browser.autocomplete.clear();
                        cx.notify();
                        let address = value.trim();
                        if address.is_empty() {
                            return;
                        }
                        let tab = &mut browser.tabs[browser.active_tab];
                        let built_in = address.starts_with(BUILT_IN_PROTOCOL);
                        Self::set_tab_visibility(tab, !built_in, cx);
                        if built_in {
                            tab.built_in_url = Some(address.to_owned().into());
                            browser.input.update(cx, |input, cx| input.set_value(address.to_owned(), window, cx));
                        } else {
                            tab.built_in_url = None;
                            let url = resolve_omnibox_input(address);
                            if is_home_url(&url, &homepage_url()) {
                                tab.address = SharedString::default();
                                browser.input.update(cx, |input, cx| input.set_value("", window, cx));
                            }
                            navigate(tab.webview.read(cx), &url);
                        }
                        cx.notify();
                    }
                    InputEvent::Focus => println!("Input focused"),
                    InputEvent::Blur => {
                        browser.autocomplete.clear();
                        cx.notify();
                    }
                }
            });

            let history_db = database::open("history.db").expect("Failed to open history database");
            history_db.execute(
                "CREATE TABLE IF NOT EXISTS history (id INTEGER PRIMARY KEY AUTOINCREMENT, url TEXT NOT NULL, timestamp DATETIME DEFAULT CURRENT_TIMESTAMP)",
                [],
            ).expect("Failed to create history table");

            let address_sync = cx.spawn_in(window, async move |browser, cx| {
                loop {
                    if browser.update_in(cx, |browser, window, cx| {
                        let mut refresh_tabs = false;
                        let mut home = None;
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
                            let home = home.get_or_insert_with(homepage_url);
                            let at_home = is_home_url(&tab.last_url, home);

                            let record_history = Config::load_or_default().record_history;

                            if record_history && tab.add_to_history && !at_home && let Err(error) = browser.history_db.execute(
                                "INSERT INTO history (url) VALUES (?1)",
                                [tab.last_url.as_str()],
                            ) {
                                eprintln!("Could not record history: {error}");
                            }
                            if tab.built_in_url.is_none() {
                                tab.address = if at_home {
                                    SharedString::default()
                                } else {
                                    tab.last_url.clone().into()
                                };
                                if index == browser.active_tab
                                    && browser.input.read(cx).value() != tab.address
                                {
                                    browser.autocomplete.clear();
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
                tabs,
                active_tab: 0,
                tab_scroll: ScrollHandle::new(),
                side_panel: None,
                new_tab_menu: None,
                favicon_menu: None,
                bookmarks_menu_open: false,
                input,
                autocomplete: AddressBarAutocomplete::default(),
                history_db,
                history_range,
                _history_range_subscription: history_range_subscription,
                _input_subscription: input_subscription,
                _appearance_subscription: appearance_subscription,
                _address_sync: address_sync,
                last_opened_url: None,
            }
        });
        let omnibox_focus = browser.read(cx).input.read(cx).focus_handle(cx);
        window.focus(&omnibox_focus, cx);
        (browser, restored)
    }
}

fn get_bookmarks() -> Vec<(String, String)> {
    let conn = database::open("bookmarks.db").expect("Failed to open bookmarks database");
    let mut stmt = conn.prepare("SELECT title, url FROM bookmarks").expect("Failed to prepare statement");
    let rows = stmt.query_map([], |row| {
        Ok((row.get(0)?, row.get(1)?))
    }).expect("Failed to execute query");
    rows.collect::<rusqlite::Result<Vec<_>>>().unwrap_or_default()
}

pub fn bookmark_url(title: &str, url: &str) -> rusqlite::Result<()> {
    let conn = database::open("bookmarks.db")?;
    conn.execute(
        "INSERT INTO bookmarks (title, url) VALUES (?1, ?2)",
        [title, url],
    )?;
    Ok(())
}

pub fn unbookmark_url(url: &str) -> rusqlite::Result<()> {
    let conn = database::open("bookmarks.db")?;
    conn.execute(
        "DELETE FROM bookmarks WHERE url = ?1",
        [url],
    )?;
    Ok(())
}

fn is_bookmarked(url: &str) -> rusqlite::Result<bool> {
    let conn = database::open("bookmarks.db")?;
    let mut stmt = conn.prepare("SELECT COUNT(*) FROM bookmarks WHERE url = ?1")?;
    let count: i64 = stmt.query_row([url], |row| row.get(0))?;
    Ok(count > 0)
}

fn render_built_in_page(url: &str, browser: &Browser, cx: &Context<Browser>) -> impl IntoElement {
    let page = div().id("built-in-page").size_full().overflow_y_scroll().p_6();
    if url.trim_end_matches('/') != "ox://history" {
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
        let home = homepage_url();
        let mut entries = query.query_map([range], |row| {
            Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
        })?.collect::<rusqlite::Result<Vec<_>>>()?;
        entries.retain(|(url, _)| !is_home_url(url, &home));
        Ok(entries)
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
                    navigate(tab.webview.read(cx), &history_url);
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
        let browser_handle = cx.weak_entity();
        let tab = &self.tabs[self.active_tab];
        let back_webview = tab.webview.clone();
        let forward_webview = tab.webview.clone();
        let home_webview = tab.webview.clone();
        let current_url = tab.address.clone();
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
            .flex_basis(px(0.))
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
                                    let address = if is_home_url(&url, &homepage_url()) {
                                        SharedString::default()
                                    } else {
                                        url.into()
                                    };
                                    browser.tabs[browser.active_tab].address = address.clone();
                                    browser.input.update(cx, |input, cx| input.set_value(address, window, cx));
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
                            .on_click(cx.listener(|browser, _, _, cx| browser.reload_tab(cx))),
                    ).child(
                        Button::new("Home")
                            .ghost()
                            .small()
                            .icon(IconName::House)
                            .tooltip("Home")
                            .disabled(built_in)
                            .on_click(cx.listener(move |browser, _, window, cx| {
                                let default_url: String = homepage_url();
                                navigate(home_webview.read(cx), &default_url);
                                browser.tabs[browser.active_tab].address = SharedString::default();
                                browser.input.update(cx, |input, cx| input.set_value("", window, cx));
                            })),
                    ).child(
                        Button::new("History")
                        .ghost()
                        .small()
                        .icon(IconName::Clock)
                        .tooltip("History")
                        .on_click(cx.listener(|browser, _, window, cx| {
                            let tab = &mut browser.tabs[browser.active_tab];
                            tab.address = "ox://history".into();
                            tab.built_in_url = Some(tab.address.clone());
                            browser.show_active_tab(window, cx);
                        })),
                    )
                    .child(

                        Button::new("Bookmarks")
                            .ghost()
                            .small()
                            .icon(IconName::Star)
                            .tooltip("Bookmarks")
                            .dropdown_caret(false)
                            .dropdown_menu(
                            move |mut menu, _, _| {

                                let url = current_url.clone();

                                if is_bookmarked(&url).expect("msg") {
                                    let browser = browser_handle.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new("Remove Bookmark")
                                            .on_click(move |_, _, cx| {
                                                let _ = browser.update(cx, |_browser, cx| {
                                                    if let Err(error) = unbookmark_url(&url) {
                                                        eprintln!("Could not remove bookmark: {error}");
                                                    }
                                                    cx.notify();
                                                });
                                            }),
                                    );
                                } else {
                                    let browser = browser_handle.clone();
                                    menu = menu.item(
                                        PopupMenuItem::new("Add Bookmark")
                                            .on_click(move |_, _, cx| {
                                                let _ = browser.update(cx, |browser, cx| {
                                                    let tab = &mut browser.tabs[browser.active_tab];
                                                    tab.sync_title();
                                                    let title = tab.page_title()
                                                        .filter(|_| tab.address == url)
                                                        .unwrap_or(url.as_ref());
                                                    if let Err(error) = bookmark_url(title, &url) {
                                                        eprintln!("Could not add bookmark: {error}");
                                                    }
                                                    cx.notify();
                                                });
                                            }),
                                    );
                                }

                                let bookmarks = get_bookmarks();
                                if !bookmarks.is_empty() {
                                    for (title, url) in bookmarks {
                                        let browser = browser_handle.clone();
                                        menu = menu.item(
                                            PopupMenuItem::new(title)
                                                .on_click(move |_, window, cx| {
                                                    let _ = browser.update(cx, |browser, cx| {
                                                        let tab = &mut browser.tabs[browser.active_tab];
                                                        tab.address = if is_home_url(&url, &homepage_url()) {
                                                            SharedString::default()
                                                        } else {
                                                            url.clone().into()
                                                        };
                                                        if url.starts_with(BUILT_IN_PROTOCOL) {
                                                            tab.built_in_url = Some(url.clone().into());
                                                        } else {
                                                            tab.built_in_url = None;
                                                            navigate(tab.webview.read(cx), &url);
                                                        }
                                                        browser.show_active_tab(window, cx);
                                                    });
                                                }),
                                        );
                                    }
                                }
                                menu
                            }
                            )
                            .on_open_change(cx.listener(|browser, open, _, cx| {
                                browser.bookmarks_menu_open = *open;
                                browser.sync_webview_popup_visibility(cx);
                            }))

                    )
            )
            .child(tabbar::render_tabbar(self, cx))
            .capture_action(cx.listener(|browser, _: &MoveDown, window, cx| {
                if !browser.autocomplete.is_empty() && browser.input.focus_handle(cx).is_focused(window) {
                    browser.autocomplete.select_next();
                    cx.notify();
                    cx.stop_propagation();
                }
            }))
            .capture_action(cx.listener(|browser, _: &MoveUp, window, cx| {
                if !browser.autocomplete.is_empty() && browser.input.focus_handle(cx).is_focused(window) {
                    browser.autocomplete.select_previous();
                    cx.notify();
                    cx.stop_propagation();
                }
            }));

        div()
            .flex()
            .flex_col()
            .size_full()
            .child(
                TitleBar::new()
                    .on_close_window(|_, window, cx| close_browser_window(window, cx))
                    .h(BROWSER_TITLE_BAR_HEIGHT)
                    .bg(theme.background)
                    .border_color(theme.border)
                    .child(toolbar),
            )
            .when(!self.autocomplete.is_empty(), |root| {
                root.child(self.autocomplete.render(cx))
            })
            .child(content)
    }
}

fn open_settings(cx: &mut App) {
    open_window(WindowOptions::default(), cx, |window, cx| {
        cx.new(|cx| SettingsWindow::new(window, cx))
    })
    .detach_and_log_err(cx);
}

fn quit_if_last_window(cx: &mut App) -> bool {
    if cx.windows().len() == 1 {
        // Keep the browser alive until the quit handler can read its open tabs.
        cx.defer(|cx| cx.quit());
        true
    } else {
        false
    }
}

fn close_browser_window(window: &mut Window, cx: &mut App) {
    if !quit_if_last_window(cx) {
        window.remove_window();
    }
}

enum BrowserLaunch {
    Startup,
    #[cfg(target_os = "macos")]
    Blank,
    Link { url: Url, add_to_history: bool },
}

fn open_browser(cx: &mut App, launch: BrowserLaunch) {
    let mut options = TitleBar::window_options();
    if let Some(titlebar) = &mut options.titlebar {
        #[cfg(target_os = "macos")]
        {
            titlebar.title = Some("Oxidized".into());
        }
        let inset = px(9.) + (BROWSER_TITLE_BAR_HEIGHT - TITLE_BAR_HEIGHT) / 2.;
        titlebar.traffic_light_position = Some(point(px(9.), inset));
    }
    if cfg!(target_os = "linux") {
        options.window_decorations = Some(WindowDecorations::Client);
    }
    open_window(options, cx, move |window, cx| {
        window.on_window_should_close(cx, |_, cx| !quit_if_last_window(cx));
        let saved_urls = if matches!(launch, BrowserLaunch::Startup) {
            database::saved_tabs().unwrap_or_else(|error| {
                eprintln!("Could not read saved tabs: {error}");
                None
            })
        } else {
            None
        };
        let (browser, restored) = match launch {
            BrowserLaunch::Link { url, add_to_history } => {
                Browser::new(window, cx, &[url.to_string()], add_to_history)
            }
            _ => Browser::new(window, cx, saved_urls.as_deref().unwrap_or_default(), true),
        };
        if restored && saved_urls.is_some()
            && let Err(error) = database::delete_saved_tabs()
        {
            eprintln!("Could not delete saved tabs: {error}");
        }
        browser
    })
    .detach_and_log_err(cx);
}

fn main() {
    use std::{cell::RefCell, rc::Rc};

    fn web_link(raw: &str) -> Option<Url> {
        let url = Url::parse(raw).ok()?;
        matches!(url.scheme(), "http" | "https").then_some(url)
    }

    database::initialize().expect("Failed to initialize application databases");

    #[cfg(target_os = "windows")]
    unsafe {
        std::env::set_var("GPUI_DISABLE_DIRECT_COMPOSITION", "true");
    }

    let app = application()
        .with_assets(assets::AllAssets)
        .with_quit_mode(QuitMode::LastWindowClosed);

    let pending = Rc::new(RefCell::new(Vec::new()));
    let running = Rc::new(RefCell::new(None::<AsyncApp>));
    app.on_open_urls({
        let pending = Rc::clone(&pending);
        let running = Rc::clone(&running);
        move |urls| {
            let links = urls.iter().filter_map(|url| web_link(url)).collect::<Vec<_>>();
            if let Some(app) = running.borrow().as_ref() {
                app.spawn(async move |cx| {
                    cx.update(|cx| {
                        for url in links {
                            open_browser(cx, BrowserLaunch::Link { url, add_to_history: true });
                        }
                    });
                }).detach();
            } else {
                pending.borrow_mut().extend(links);
            }
        }
    });

    app.run(move |cx| {
        init(cx);

        #[cfg(target_os = "macos")]
        menu::init(cx);

        *running.borrow_mut() = Some(cx.to_async());
        let mut links = pending.take();
        if links.is_empty() {
            links.extend(std::env::args().skip(1).filter_map(|arg| web_link(&arg)));
        }

        if links.is_empty() {
            open_browser(cx, BrowserLaunch::Startup);
        }
        for url in links {
            open_browser(cx, BrowserLaunch::Link { url, add_to_history: true });
        }
    });
}
