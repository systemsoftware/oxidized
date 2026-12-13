use std::{sync::OnceLock, time::Duration};

use crate::Browser;
use gpui_kit::{
    Context, InteractiveElement, IntoElement, ParentElement, SharedString, Styled, Task,
    base::Button, component::ActiveTheme, div,
};
use reqwest::blocking::Client;
use rusqlite::Connection;

const MAX_ROWS: usize = 8;
const MAX_SEARCH_ROWS: usize = 5;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Source {
    History,
    Search,
}

struct Suggestion {
    /// What gets opened: a full URL or a search query.
    value: SharedString,
    source: Source,
}

#[derive(Default)]
pub(crate) struct AddressBarAutocomplete {
    suggestions: Vec<Suggestion>,
    selected_index: Option<usize>,
    pub search_task: Option<Task<()>>,
}

/// True for input that is probably an address, which we keep off the network.
fn looks_like_url(input: &str) -> bool {
    let input = input.trim();
    !input.contains(char::is_whitespace)
        && (input.contains("://")
            || input.starts_with("localhost")
            || (input.contains('.') && input.contains('/')))
}

/// Splits a URL into the part to emphasize (host) and the rest, hiding
/// `https://` and `www.`. `http://` stays visible because it is insecure.
fn split_url(url: &str) -> (&str, &str) {
    let shown = match url.strip_prefix("https://") {
        Some(rest) => rest.strip_prefix("www.").unwrap_or(rest),
        None => url,
    };
    let host_start = shown.find("://").map_or(0, |index| index + 3);
    let host_end = shown[host_start..]
        .find(['/', '?', '#'])
        .map_or(shown.len(), |index| host_start + index);
    let (host, rest) = shown.split_at(host_end);
    (host, if rest == "/" { "" } else { rest })
}

pub(crate) fn fetch_search_suggestions(input: &str) -> Option<Vec<String>> {
    if input.trim().is_empty() || looks_like_url(input) {
        return None;
    }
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
        let mut searches = self
            .suggestions
            .iter()
            .filter(|row| row.source == Source::Search)
            .count();
        for text in &suggestions {
            if self.suggestions.len() >= MAX_ROWS || searches >= MAX_SEARCH_ROWS {
                break;
            }
            let text = text.trim();
            let lower = text.to_lowercase();
            if text.is_empty()
                || self
                    .suggestions
                    .iter()
                    .any(|row| row.value.to_lowercase() == lower)
            {
                continue;
            }
            self.suggestions.push(Suggestion {
                value: text.to_owned().into(),
                source: Source::Search,
            });
            searches += 1;
        }
    }

    pub fn update_suggestions(
        &mut self,
        history: &Connection,
        input: &str,
    ) -> rusqlite::Result<()> {
        self.clear();
        let input = input.trim();
        if input.is_empty() {
            return Ok(());
        }

        // Sites whose address starts with the input come first, then the most
        // visited, then the most recent.
        let mut query = history.prepare_cached(
            "SELECT url FROM history
             WHERE instr(lower(url), lower(?1)) > 0
             GROUP BY url
             ORDER BY
                 (instr(lower(url), 'https://' || lower(?1)) = 1
                  OR instr(lower(url), 'https://www.' || lower(?1)) = 1
                  OR instr(lower(url), 'http://' || lower(?1)) = 1
                  OR instr(lower(url), 'http://www.' || lower(?1)) = 1) DESC,
                 count(*) DESC,
                 max(id) DESC
             LIMIT 4",
        )?;
        self.suggestions = query
            .query_map([input], |row| {
                Ok(Suggestion {
                    value: row.get::<_, String>(0)?.into(),
                    source: Source::History,
                })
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

    /// Moves down; after the last row, returns to what the user typed (`None`).
    pub fn select_next(&mut self) {
        let next = self.selected_index.map_or(0, |index| index + 1);
        self.selected_index = (next < self.suggestions.len()).then_some(next);
    }

    /// Moves up; above the first row, returns to what the user typed (`None`).
    pub fn select_previous(&mut self) {
        self.selected_index = match self.selected_index {
            Some(index) => index.checked_sub(1),
            None => self.suggestions.len().checked_sub(1),
        };
    }

    pub fn selected(&self) -> Option<&SharedString> {
        self.selected_index
            .and_then(|index| self.suggestions.get(index))
            .map(|row| &row.value)
    }

    pub fn render(&self, cx: &Context<Browser>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .w_full()
            .flex_shrink_0()
            .px_2()
            .py_1()
            .border_b_1()
            .border_color(theme.border)
            .bg(theme.background)
            .text_color(theme.foreground)
            .text_sm()
            .children(self.suggestions.iter().enumerate().map(|(index, row)| {
                let value = row.value.clone();
                let (main, rest, label) = match row.source {
                    Source::History => {
                        let (host, path) = split_url(&row.value);
                        (host.to_owned(), path.to_owned(), "History")
                    }
                    Source::Search => (row.value.to_string(), String::new(), "Search"),
                };
                let selected = self.selected_index == Some(index);

                Button::new(("address-bar-suggestion", index))
                    .focusable(false)
                    .w_full()
                    .justify_between()
                    .gap_4()
                    .rounded_md()
                    .px_3()
                    .py_2()
                    .bg(if selected {
                        theme.muted
                    } else {
                        theme.background
                    })
                    .hover(|style| {
                        style.bg(if selected {
                            theme.muted
                        } else {
                            theme.muted.opacity(0.5)
                        })
                    })
                    .child(
                        div()
                            .flex()
                            .flex_1()
                            .min_w_0()
                            .child(div().flex_shrink_0().max_w_full().truncate().child(main))
                            .child(
                                div()
                                    .min_w_0()
                                    .truncate()
                                    .text_color(theme.muted_foreground)
                                    .child(rest),
                            ),
                    )
                    .child(
                        div()
                            .flex_shrink_0()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(label),
                    )
                    .on_click(cx.listener(move |browser, _, window, cx| {
                        browser.open_search_suggestion(&value, window, cx);
                    }))
            }))
    }
}