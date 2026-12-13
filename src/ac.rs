use std::{sync::OnceLock, time::Duration};

use crate::Browser;
use gpui_kit::{
    Context, IntoElement, ParentElement, SharedString, Styled, Task, base::Button,
    component::ActiveTheme, div,
};
use reqwest::blocking::Client;
use rusqlite::Connection;

#[derive(Default)]
pub(crate) struct AddressBarAutocomplete {
    suggestions: Vec<SharedString>,
    selected_index: Option<usize>,
    pub search_task: Option<Task<()>>,
}

pub(crate) fn fetch_search_suggestions(input: &str) -> Option<Vec<String>> {
    static CLIENT: OnceLock<Option<Client>> = OnceLock::new();
    let client = CLIENT
        .get_or_init(|| {
            Client::builder()
                .timeout(Duration::from_secs(3))
                .build()
                .ok()
        })
        .as_ref()?;
    let (_, suggestions): (String, Vec<String>) = client
        .get("https://ac.duckduckgo.com/ac/")
        .query(&[("type", "list"), ("t", "rb"), ("q", input)])
        .send()
        .ok()?
        .error_for_status()
        .ok()?
        .json()
        .ok()?;
    Some(suggestions)
}

impl AddressBarAutocomplete {
    pub fn append_search_suggestions(&mut self, suggestions: Vec<String>) {
        for suggestion in suggestions
            .into_iter()
            .filter(|text| !text.trim().is_empty())
            .take(5)
        {
            if !self
                .suggestions
                .iter()
                .any(|existing| existing.as_ref() == suggestion)
            {
                self.suggestions.push(suggestion.into());
            }
        }
    }

    pub fn update_suggestions(
        &mut self,
        history: &Connection,
        input: &str,
    ) -> rusqlite::Result<()> {
        self.clear();
        if input.is_empty() {
            return Ok(());
        }

        let mut query = history.prepare_cached(
            "SELECT url FROM history
             WHERE instr(lower(url), lower(?1)) > 0
             GROUP BY url ORDER BY max(id) DESC LIMIT 5",
        )?;
        self.suggestions = query
            .query_map([input], |row| {
                row.get::<_, String>(0).map(SharedString::from)
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(())
    }

    pub fn clear(&mut self) {
        self.search_task = None;
        self.suggestions.clear();
        self.selected_index = None;
    }

    pub fn is_empty(&self) -> bool {
        self.suggestions.is_empty()
    }

    pub fn select_next(&mut self) {
        if !self.is_empty() {
            self.selected_index = Some(match self.selected_index {
                Some(index) => (index + 1).min(self.suggestions.len() - 1),
                None => 0,
            });
        }
    }

    pub fn select_previous(&mut self) {
        if !self.is_empty() {
            self.selected_index = Some(match self.selected_index {
                Some(index) => index.saturating_sub(1),
                None => self.suggestions.len() - 1,
            });
        }
    }

    pub fn selected(&self) -> Option<&SharedString> {
        self.selected_index
            .and_then(|index| self.suggestions.get(index))
    }

    pub fn render(&self, cx: &Context<Browser>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .w_full()
            .flex_shrink_0()
            .px_3()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_color(theme.foreground)
            .children(
                self.suggestions
                    .iter()
                    .enumerate()
                    .map(|(index, suggestion)| {
                        let suggestion = suggestion.clone();
                        Button::new(("address-bar-suggestion", index))
                            .focusable(false)
                            .w_full()
                            .truncate()
                            .rounded_md()
                            .px_2()
                            .py_1()
                            .bg(if self.selected_index == Some(index) {
                                theme.muted
                            } else {
                                theme.background
                            })
                            .child(suggestion.clone())
                            .on_click(cx.listener(move |browser, _, window, cx| {
                                browser.open_search_suggestion(&suggestion, window, cx);
                            }))
                    }),
            )
    }
}
