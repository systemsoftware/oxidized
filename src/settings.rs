use std::io;

use confy::ConfyError;
use gpui_kit::{
    AppContext, Context, Entity, IntoElement, ParentElement, Render, Styled, Window,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        input::{Input, InputState},
    },
    div,
};
use serde::{Deserialize, Serialize};

const SETTINGS_FILE: &str = "ox_settings";
pub(crate) const BUNDLED_HOME_URL: &str = "ox-home://local/home.html";

#[derive(Debug, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    default_url: String,
    search_engine: String,
    #[serde(default)]
    local_home_migrated: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            default_url: BUNDLED_HOME_URL.into(),
            search_engine: "https://www.google.com/search?q=".into(),
            local_home_migrated: true,
        }
    }
}

impl Config {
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

    pub fn get(key: &str) -> Result<String, ConfyError> {
        let mut config = Self::load()?;
        Ok(config.field(key)?.clone())
    }

    pub fn set(key: &str, value: &str) -> Result<(), ConfyError> {
        let mut config = Self::load()?;
        *config.field(key)? = value.to_owned();
        confy::store(SETTINGS_FILE, None, &config)
    }

    /// Restore a setting to its default.
    pub fn delete(key: &str) -> Result<(), ConfyError> {
        let mut defaults = Self::default();
        Self::set(key, defaults.field(key)?)
    }

    pub(crate) fn get_or_default(key: &str) -> String {
        Self::get(key).unwrap_or_else(|error| {
            eprintln!("Could not read setting {key}: {error}");
            Self::default()
                .field(key)
                .expect("known setting key")
                .clone()
        })
    }

    fn field(&mut self, key: &str) -> Result<&mut String, ConfyError> {
        match key {
            "default_url" => Ok(&mut self.default_url),
            "search_engine" => Ok(&mut self.search_engine),
            _ => Err(ConfyError::GeneralLoadError(io::Error::new(
                io::ErrorKind::InvalidInput,
                format!("Unknown setting: {key}"),
            ))),
        }
    }
}

pub struct SettingsWindow {
    default_url: Entity<InputState>,
    search_engine: Entity<InputState>,
    status: Option<String>,
}

impl SettingsWindow {
    pub fn new(window: &mut Window, cx: &mut Context<Self>) -> Self {
        Self {
            default_url: cx.new(|cx| {
                InputState::new(window, cx).default_value(Config::get_or_default("default_url"))
            }),
            search_engine: cx.new(|cx| {
                InputState::new(window, cx).default_value(Config::get_or_default("search_engine"))
            }),
            status: None,
        }
    }
}

impl Render for SettingsWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_4()
            .p_6()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(div().text_xl().child("Settings"))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child("Home page URL")
                    .child(Input::new(&self.default_url)),
            )
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child("Search engine URL prefix")
                    .child(Input::new(&self.search_engine)),
            )
            .child(
                Button::new("save-settings")
                    .label("Save")
                    .primary()
                    .on_click(cx.listener(|settings, _, _, cx| {
                        let config = Config {
                            default_url: settings.default_url.read(cx).value().to_string(),
                            search_engine: settings.search_engine.read(cx).value().to_string(),
                            local_home_migrated: true,
                        };
                        settings.status = Some(match confy::store(SETTINGS_FILE, None, &config) {
                            Ok(()) => "Settings saved.".into(),
                            Err(error) => format!("Could not save settings: {error}"),
                        });
                        cx.notify();
                    })),
            )
            .children(
                self.status
                    .iter()
                    .cloned()
                    .map(|status| div().child(status)),
            )
    }
}
