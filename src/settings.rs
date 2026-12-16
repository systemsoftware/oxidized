use confy::ConfyError;
use gpui_kit::{
    AppContext, Context, Entity, FontWeight, InteractiveElement, IntoElement, ParentElement,
    Render, StatefulInteractiveElement, Styled, Window,
    component::{
        ActiveTheme, Sizable,
        button::{Button, ButtonVariants},
        input::{Input, InputState},
        switch::Switch,
    },
    div, px,
};
use serde::{Deserialize, Serialize};

const SETTINGS_FILE: &str = "ox_settings";
pub(crate) const BUNDLED_HOME_URL: &str = "ox-home://local/home.html";

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    pub(crate) default_url: String,
    pub(crate) search_engine: String,
    #[serde(default)]
    local_home_migrated: bool,
    #[serde(default)]
    pub(crate) clear_history_on_exit: bool,
    pub(crate) save_state_on_exit: bool,
    #[serde(default)]
    pub(crate) user_agent: String,
    pub(crate) record_history: bool,
    pub(crate) gpc: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_url: BUNDLED_HOME_URL.into(),
            search_engine: "https://www.google.com/search?q=".into(),
            local_home_migrated: true,
            clear_history_on_exit: false,
            save_state_on_exit: false,
            user_agent: "".into(),
            record_history: true,
            gpc: false,
        }
    }
}

impl Config {
    pub(crate) fn load_or_default() -> Self {
        Self::load().unwrap_or_else(|error| {
            eprintln!("Could not load settings: {error}");
            Self::default()
        })
    }

    fn load() -> Result<Self, ConfyError> {
        let mut config: Self = confy::load(SETTINGS_FILE, None)?;
        if !config.local_home_migrated {
            if matches!(
                config.default_url.as_str(),
                "ox-home://local/home.html" | "ox-home://local/home.html/"
            ) {
                config.default_url = BUNDLED_HOME_URL.into();
            }
            config.local_home_migrated = true;
        }
        Ok(config)
    }
}

pub struct SettingsWindow {
    default_url: Entity<InputState>,
    search_engine: Entity<InputState>,
    user_agent: Entity<InputState>,
    clear_history_on_exit: bool,
    save_state_on_exit: bool,
    record_history: bool,
    gpc: bool,
    status: Option<String>,
}

impl SettingsWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        let config = Config::load_or_default();
        Self {
            default_url: cx.new(|cx| InputState::new(window, cx).default_value(config.default_url)),
            search_engine: cx
                .new(|cx| InputState::new(window, cx).default_value(config.search_engine)),
            record_history: config.record_history,
            gpc: config.gpc,
            clear_history_on_exit: config.clear_history_on_exit,
            save_state_on_exit: config.save_state_on_exit,
            user_agent: cx.new(|cx| InputState::new(window, cx).default_value(config.user_agent)),
            status: None,
        }
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        let section = || {
            div()
                .flex()
                .flex_col()
                .gap_4()
                .p_5()
                .rounded_xl()
                .border_1()
                .border_color(theme.border)
                .bg(theme.secondary)
        };
        let heading = |title| div().font_weight(FontWeight::SEMIBOLD).child(title);
        let field = |label, input| {
            div()
                .flex()
                .flex_col()
                .gap_2()
                .child(div().text_sm().child(label))
                .child(Input::new(input))
        };

        let browsing = section()
            .child(heading("Browsing"))
            .child(field("Home page URL", &self.default_url))
            .child(field("Custom user agent", &self.user_agent))
            .child(field("Search engine URL prefix", &self.search_engine))
            .child(
                div()
                    .flex()
                    .items_center()
                    .justify_between()
                    .gap_4()
                    .child(div().text_sm().child("Save open tabs on exit"))
                    .child(
                        Switch::new("save-state-on-exit")
                            .large()
                            .flex_shrink_0()
                            .accessibility_label("Save open tabs on exit")
                            .checked(self.save_state_on_exit)
                            .on_change(cx.listener(|settings, checked, _, cx| {
                                settings.save_state_on_exit = *checked;
                                settings.status = None;
                                cx.notify();
                            })),
                    ),
            );

        let privacy_row = |label, description, toggle: Switch| {
            div()
                .flex()
                .items_center()
                .justify_between()
                .gap_4()
                .child(
                    div()
                        .min_w_0()
                        .flex()
                        .flex_col()
                        .gap_1()
                        .child(div().text_sm().child(label))
                        .child(
                            div()
                                .text_sm()
                                .text_color(theme.muted_foreground)
                                .child(description),
                        ),
                )
                .child(toggle.large().flex_shrink_0().accessibility_label(label))
        };

        let privacy = section()
            .child(heading("Privacy"))
            .child(privacy_row(
                "Record browsing history",
                "Keep a record of the websites you visit in your browsing history.",
                Switch::new("record-history")
                    .checked(self.record_history)
                    .on_change(cx.listener(|settings, checked, _, cx| {
                        settings.record_history = *checked;
                        settings.status = None;
                        cx.notify();
                    })),
            ))
            .child(privacy_row(
                "Clear history on exit",
                "Delete browsing history when you quit the browser.",
                Switch::new("clear-history-on-exit")
                    .checked(self.clear_history_on_exit)
                    .on_change(cx.listener(|settings, checked, _, cx| {
                        settings.clear_history_on_exit = *checked;
                        settings.status = None;
                        cx.notify();
                    })),
            ))
            .child(privacy_row(
                "Global Privacy Control (GPC)",
                "Send a GPC signal to websites to request that they do not track you.",
                Switch::new("gpc")
                    .checked(self.gpc)
                    .on_change(cx.listener(|settings, checked, _, cx| {
                        settings.gpc = *checked;
                        settings.status = None;
                        cx.notify();
                    })),
            ));

        let save = Button::new("save-settings")
            .label("Save changes")
            .primary()
            .on_click(cx.listener(|settings, _, _, cx| {
                let config = Config {
                    default_url: settings.default_url.read(cx).value().to_string(),
                    search_engine: settings.search_engine.read(cx).value().to_string(),
                    local_home_migrated: true,
                    clear_history_on_exit: settings.clear_history_on_exit,
                    save_state_on_exit: settings.save_state_on_exit,
                    user_agent: settings.user_agent.read(cx).value().to_string(),
                    record_history: settings.record_history,
                    gpc: settings.gpc,
                };
                settings.status = Some(match confy::store(SETTINGS_FILE, None, &config) {
                    Ok(()) => "Settings saved.".into(),
                    Err(error) => format!("Could not save settings: {error}"),
                });
                cx.notify();
            }));

        div()
            .id("settings-scroll")
            .size_full()
            .overflow_y_scroll()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                div()
                    .mx_auto()
                    .w_full()
                    .max_w(px(640.))
                    .flex()
                    .flex_col()
                    .gap_5()
                    .p_6()
                    .child(
                        div()
                            .text_2xl()
                            .font_weight(FontWeight::SEMIBOLD)
                            .child("Settings"),
                    )
                    .child(browsing)
                    .child(privacy)
                    .child(
                        div()
                            .flex()
                            .items_center()
                            .justify_end()
                            .gap_3()
                            .children(
                                self.status
                                    .iter()
                                    .cloned()
                                    .map(|status| div().flex_1().text_sm().child(status)),
                            )
                            .child(save),
                    ),
            )
    }
}
