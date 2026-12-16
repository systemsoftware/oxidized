use std::{cell::RefCell, rc::Rc, sync::Arc};

use base64::{Engine as _, engine::general_purpose::STANDARD};

use gpui_kit::component::menu::{ContextMenuExt, DropdownMenu, PopupMenu, PopupMenuItem};
use gpui_kit::http_client::Url;
use gpui_kit::{
    assets::IconName,
    component::{
        ActiveTheme, Icon, Sizable,
        button::{Button, ButtonVariants},
        input::Input,
        scroll::ScrollableMask,
    },
    *,
};
use gpui_webview::WebView;

use crate::prompt::PromptWindow;
use crate::{Browser, database};

const FAVICON_SCRIPT: &str = include_str!("./favicon.js");

const HIGHLIGHT_SCRIPT: &str = include_str!("./highlight.js");

fn highlight_script(query: &str) -> &'static str {
    HIGHLIGHT_SCRIPT.replace("FIND_QUERY", query).clone().leak()
}

struct Favicon {
    url: Url,
    image: Option<Arc<Image>>,
}

impl Favicon {
    fn from_message(message: &str) -> Option<Self> {
        if message.len() > 8192 {
            return None;
        }
        let (url, png) = message.strip_prefix("favicon\n")?.split_once('\n')?;
        let url = Url::parse(url).ok()?;
        if !matches!(url.scheme(), "http" | "https") {
            return None;
        }
        let image = if png.is_empty() {
            None
        } else {
            let bytes = STANDARD.decode(png).ok()?;
            let header = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR\0\0\0\x18\0\0\0\x18";
            if !bytes.starts_with(header) {
                return None;
            }
            Some(Arc::new(Image::from_bytes(ImageFormat::Png, bytes)))
        };
        Some(Self { url, image })
    }
}

pub(crate) struct Tab {
    pub webview: Entity<WebView>,
    pub built_in_url: Option<SharedString>,
    pub address: SharedString,
    pub last_url: String,
    pub add_to_history: bool,
    title: SharedString,
    pending_title: Rc<RefCell<Option<String>>>,
    favicon: Option<Favicon>,
    pending_favicon: Rc<RefCell<Option<Favicon>>>,
    #[cfg(target_os = "macos")]
    _permissions: crate::web_permissions::Delegates
}

impl Tab {
    pub fn new(
        builder: wry::WebViewBuilder<'_>,
        home: String,
        add_to_history: bool,
        window: &mut Window,
        cx: &mut App,
    ) -> wry::Result<Self> {
        let pending_title = Rc::new(RefCell::new(None));
        let reported_title = pending_title.clone();
        let pending_favicon = Rc::new(RefCell::new(None));
        let reported_favicon = pending_favicon.clone();
        let builder = builder
            .with_visible(false)
            .with_initialization_script(FAVICON_SCRIPT)
            .with_document_title_changed_handler(move |title| {
                *reported_title.borrow_mut() = Some(title);
            });
        let builder = crate::link_menu::install(builder, window, cx, add_to_history, move |body| {
            if let Some(favicon) = Favicon::from_message(body) {
                *reported_favicon.borrow_mut() = Some(favicon);
            }
        });
        let webview = WebView::build(builder, window, cx)?;
        webview.set_visible(false)?;
        #[cfg(target_os = "macos")]
        let permissions = crate::web_permissions::Delegates::install(
            webview.raw(),
            add_to_history,
            window.to_async(cx),
        );
        crate::load_page(&webview, &home)?;
        Ok(Self {
            webview: cx.new(|_| webview),
            built_in_url: None,
            address: SharedString::default(),
            last_url: String::new(),
            add_to_history,
            title: SharedString::default(),
            pending_title,
            favicon: None,
            pending_favicon,
            #[cfg(target_os = "macos")]
            _permissions: permissions
        })
    }

    pub fn sync_title(&mut self) -> bool {
        let Some(title) = self.pending_title.borrow_mut().take() else {
            return false;
        };
        let title = title.trim();
        if self.title.as_ref() == title {
            return false;
        }
        self.title = title.to_owned().into();
        self.built_in_url.is_none()
    }

    pub fn sync_favicon(&mut self) -> bool {
        let Some(favicon) = self.pending_favicon.borrow_mut().take() else {
            return false;
        };
        if Url::parse(&self.last_url).is_ok_and(|url| url.origin() == favicon.url.origin()) {
            self.favicon = Some(favicon);
            return true;
        }
        false
    }

    fn render_favicon(&self, color: Hsla) -> AnyElement {
        if self.built_in_url.is_some() {
            return Icon::new(IconName::Clock)
                .small()
                .text_color(color)
                .into_any_element();
        }

        if Url::parse(&self.last_url).is_ok_and(|url| url.scheme() == "http") {
            return Icon::new(IconName::TriangleAlert)
                .small()
                .text_color(color)
                .into_any_element();
        }

        if Url::parse(&self.last_url).is_ok_and(|url| url.scheme() == "file") {
            return Icon::new(IconName::File)
                .small()
                .text_color(color)
                .into_any_element();
        }

        if let Some(favicon) = &self.favicon
            && let Some(image) = &favicon.image
            && Url::parse(&self.last_url).is_ok_and(|url| url.origin() == favicon.url.origin())
        {
            return img(image.clone())
                .size(px(14.))
                .flex_shrink_0()
                .into_any_element();
        }

        Icon::new(IconName::Globe)
            .small()
            .text_color(color)
            .into_any_element()
    }

    pub(crate) fn page_title(&self) -> Option<&str> {
        match self.built_in_url.as_deref() {
            Some(url) if url.trim_end_matches('/') == "ox://history" => Some("History"),
            Some(_) => None,
            None if !self.title.is_empty() => Some(self.title.as_ref()),
            None => None,
        }
    }

    fn label(&self) -> SharedString {
        match self.built_in_url.as_deref() {
            Some(url) if url.trim_end_matches('/') == "rb://history" => "History".into(),
            Some(url) => url.to_owned().into(),
            None if self.title.is_empty() => "New tab".into(),
            None => self.title.clone(),
        }
    }
}

fn favicon_menu(
    menu: PopupMenu,
    page_url: &str,
    webview: WeakEntity<WebView>,
    window: &mut Window,
    cx: &mut Context<PopupMenu>,
) -> PopupMenu {
    let clipboard_url = page_url.to_owned();
    let menu = menu.item(
        PopupMenuItem::new("Copy page URL").on_click(move |_, _, cx| {
            cx.write_to_clipboard(ClipboardItem::new_string(clipboard_url.clone()));
        }),
    );

    let mute_webview = webview.clone();
    let menu = menu.item(
        PopupMenuItem::new("Toggle mute").on_click(move |_, _, cx| {
            let js = r#"
    window.__isMuted = !window.__isMuted;
    document.querySelectorAll('audio, video').forEach(el => {
        el.muted = window.__isMuted;
    });
"#;

            if let Some(view) = mute_webview.upgrade() {
                if let Err(error) = view.read(cx).evaluate_script(js) {
                    eprintln!("Could not execute mute toggle script: {error}");
                }
            }
        }),
    );

    let find_in_page_webview = webview.clone();
    let menu = menu.item(
        PopupMenuItem::new("Find in page").on_click(move |_, _, cx| {
            let webview = find_in_page_webview.clone();
            if webview.upgrade().is_none() {
                return;
            }

            PromptWindow::open(cx, "Find in page", "", "", move |query, cx| {
                if let Some(text) = query.as_deref()
                    && let Some(view) = webview.upgrade()
                    && let Err(error) = view.read(cx).evaluate_script(highlight_script(text))
                {
                    eprintln!("Could not execute find in page script: {error}");
                } 
            });
        }),
    );

    let Ok(url) = Url::parse(page_url) else {
        return menu;
    };
    if !matches!(url.scheme(), "http" | "https") {
        return menu;
    }
    let origin = url.origin().ascii_serialization();
    let permissions = match database::permissions_for(&origin) {
        Ok(permissions) => permissions,
        Err(error) => {
            eprintln!("Could not read site permissions: {error}");
            return menu.item(PopupMenuItem::new("Site permissions unavailable").disabled(true));
        }
    };

    if !permissions
        .iter()
        .any(|(permission, _)| permission.is_supported())
    {
        return menu;
    }
    menu.submenu(
        "Site permissions",
        window,
        cx,
        move |mut menu, window, cx| {
            for &(permission, allowed) in &permissions {
                if !permission.is_supported() {
                    continue;
                }
                let origin = origin.clone();
                let webview = webview.clone();
                menu = menu.submenu(permission.label(), window, cx, move |mut menu, _, _| {
                    let mut choices = vec![("Allow", Some(true)), ("Block", Some(false))];
                    if matches!(
                        permission,
                        database::SitePermission::Camera
                            | database::SitePermission::Microphone
                            | database::SitePermission::Location
                    ) {
                        choices.insert(0, ("Ask", None));
                    }
                    for (label, value) in choices {
                        let origin = origin.clone();
                        let webview = webview.clone();
                        menu = menu.item(
                            PopupMenuItem::new(label)
                                .checked(allowed == value)
                                .on_click(move |_, _, cx| {
                                    let saved = match value {
                                        Some(allowed) => {
                                            database::set_permission(&origin, permission, allowed)
                                        }
                                        None => database::clear_permission(&origin, permission),
                                    };
                                    if let Err(error) = saved {
                                        eprintln!("Could not save site permission: {error}");
                                        return;
                                    }
                                    #[cfg(target_os = "macos")]
                                    if let Some(view) = webview.upgrade() {
                                        crate::web_permissions::apply_change(
                                            view.read(cx).raw(),
                                            &origin,
                                            permission,
                                            value.unwrap_or(false),
                                        );
                                    }
                                }),
                        );
                    }
                    menu
                });
            }
            menu
        },
    )
}

pub(crate) fn render_tabbar(browser: &Browser, cx: &Context<Browser>) -> impl IntoElement {
    let theme = cx.theme();
    let browser_handle = cx.weak_entity();
    let accent = theme.primary;
    let active_surface = theme.background.blend(accent.opacity(0.07));
    div()
        .flex()
        .flex_1()
        .flex_basis(px(0.))
        .min_w_0()
        .items_center()
        .gap_2()
        .child(
            div()
                .relative()
                .flex()
                .items_center()
                .flex_1()
                .flex_basis(px(0.))
                .min_w_0()
                .overflow_x_hidden()
                .child(
                    div()
                        .id("open-tabs")
                        .flex()
                        .flex_1()
                        .flex_basis(px(0.))
                        .min_w_0()
                        .items_center()
                        .overflow_x_scroll()
                        .restrict_scroll_to_axis()
                        .track_scroll(&browser.tab_scroll)
                        .gap_2()
                        .children(browser.tabs.iter().enumerate().map(|(index, tab)| {
                            let id = tab.webview.entity_id();
                            let close = Button::new(("close-tab", id))
                                .small()
                                .ghost()
                                .icon(IconName::Close)
                                .tooltip("Close tab")
                                .on_click(cx.listener(move |browser, _, window, cx| {
                                    browser.close_tab(id, window, cx);
                                }));

                            if index == browser.active_tab {
                                let address_slot = div().flex().flex_1().min_w(px(144.));
                                let (address_slot, border_color) = if tab.add_to_history {
                                    (address_slot, accent.opacity(0.68))
                                } else {
                                    (
                                        address_slot
                                            .rounded_lg()
                                            .border_1()
                                            .border_color(theme.danger),
                                        theme.danger.opacity(0.),
                                    )
                                };
                                let page_url = tab.last_url.clone();
                                let webview = tab.webview.downgrade();
                                let menu_browser = browser_handle.clone();
                                let on_close_browser = browser_handle.clone();
                                return address_slot.child(
                                    Input::new(&browser.input)
                                        .small()
                                        .w_full()
                                        .min_w_0()
                                        .rounded_lg()
                                        .bg(active_surface)
                                        .border_color(border_color)
                                        .prefix(
                                            Button::new("tab-favicon")
                                                .small()
                                                .ghost()
                                                .child(tab.render_favicon(theme.muted_foreground))
                                                .dropdown_caret(false)
                                                .dropdown_menu(move |menu, window, cx| {
                                                    let entity = cx.entity();
                                                    let id = entity.entity_id();
                                                    let _ = menu_browser.update(cx, |browser, cx| {
                                                        browser.favicon_menu = Some(id);
                                                        browser.sync_webview_popup_visibility(cx);
                                                    });
                                                    let browser = menu_browser.clone();
                                                    let restore = move |cx: &mut App| {
                                                        let _ = browser.update(cx, |browser, cx| {
                                                            if browser.favicon_menu == Some(id) {
                                                                browser.favicon_menu = None;
                                                                browser.sync_webview_popup_visibility(cx);
                                                            }
                                                        });
                                                    };
                                                    cx.on_release(move |_, cx| cx.defer(restore)).detach();
                                                    favicon_menu(menu, &page_url, webview.clone(), window, cx)
                                                })
                                                .on_open_change(move |open, _, cx| {
                                                    if !open {
                                                        let _ = on_close_browser.update(cx, |browser, cx| {
                                                            if browser.favicon_menu.take().is_some() {
                                                                browser.sync_webview_popup_visibility(cx);
                                                            }
                                                        });
                                                    }
                                                }),
                                        )
                                        .suffix(close),
                                );
                            }

                            let label = tab.label();
                            div()
                                .flex()
                                .items_center()
                                .flex_shrink_0()
                                .rounded_lg()
                                .bg(theme.muted)
                                .child(
                                    Button::new(("select-tab", id))
                                        .small()
                                        .ghost()
                                        .child(
                                            div()
                                                .flex()
                                                .items_center()
                                                .gap_1()
                                                .child(tab.render_favicon(theme.muted_foreground))
                                                .child(
                                                    div()
                                                        .max_w(px(100.))
                                                        .truncate()
                                                        .child(label.clone()),
                                                ),
                                        )
                                        .tooltip(label)
                                        .on_click(cx.listener(move |browser, _, window, cx| {
                                            browser.select_tab(id, window, cx);
                                        })),
                                )
                                .child(close)
                        })),
                )
                .child(ScrollableMask::vertical_wheel(&browser.tab_scroll)),
        )
        .child(
            div()
                .flex_shrink_0()
                .rounded_lg()
                .bg(accent.opacity(0.12))
                .child(
                    Button::new("new-tab")
                        .small()
                        .ghost()
                        .icon(Icon::new(IconName::Plus).text_color(accent))
                        .tooltip("New tab")
                        .on_click(cx.listener(|browser, _, window, cx| {
                            browser.open_tab(window, cx, true);
                        }))
                        .context_menu(move |menu, _, cx| {
                            let menu_entity = cx.entity();
                            let menu_id = menu_entity.entity_id();
                            let _ = browser_handle.update(cx, |browser, cx| {
                                browser.set_new_tab_menu(Some(menu_id), cx);
                            });
                            let browser_on_close = browser_handle.clone();
                            let restore_pages = move |cx: &mut App| {
                                let _ = browser_on_close.update(cx, |browser, cx| {
                                    if browser.new_tab_menu == Some(menu_id) {
                                        browser.set_new_tab_menu(None, cx);
                                    }
                                });
                            };
                            let on_dismiss = restore_pages.clone();
                            App::subscribe(cx, &menu_entity, move |_, _: &DismissEvent, cx| {
                                on_dismiss(cx);
                            })
                            .detach();
                            cx.on_release(move |_, cx| {
                                cx.defer(restore_pages);
                            })
                            .detach();

                            let split = browser_handle.clone();
                            let private = browser_handle.clone();
                            menu.item(PopupMenuItem::new("Open split view").on_click(
                                move |_, window, cx| {
                                    let _ = split.update(cx, |browser, cx| {
                                        browser.open_side_panel(window, cx)
                                    });
                                },
                            ))
                            .item(
                                PopupMenuItem::new("Open private tab").on_click(
                                    move |_, window, cx| {
                                        let _ = private.update(cx, |browser, cx| {
                                            browser.open_tab(window, cx, false)
                                        });
                                    },
                                ),
                            )
                        }),
                ),
        )
}
