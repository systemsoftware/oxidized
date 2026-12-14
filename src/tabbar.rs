use std::{cell::RefCell, rc::Rc, sync::Arc};

use base64::{Engine as _, engine::general_purpose::STANDARD};

use gpui_kit::component::menu::{ContextMenuExt, PopupMenuItem};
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

use crate::Browser;


// Read the site's icon inside its own WebView and rasterize it at toolbar size.
const FAVICON_SCRIPT: &str = r#"
window.addEventListener("load", async () => {
    if (!["http:", "https:"].includes(location.protocol)) return;
    const candidates = [...document.querySelectorAll('link[rel~="icon"][href]')]
        .map(link => link.href);
    candidates.push(new URL("/favicon.ico", location.origin).href);

    for (const candidate of candidates) {
        const url = new URL(candidate);
        if (url.origin !== location.origin && url.protocol !== "data:") continue;
        try {
            const icon = new Image();
            icon.src = url.href;
            await icon.decode();
            const canvas = document.createElement("canvas");
            canvas.width = canvas.height = 24;
            canvas.getContext("2d").drawImage(icon, 0, 0, 24, 24);
            const png = canvas.toDataURL("image/png").split(",")[1];
            window.ipc.postMessage("favicon\n" + location.href + "\n" + png);
            return;
        } catch {
            // Try the next candidate if this image cannot be decoded or read.
        }
    }
    window.ipc.postMessage("favicon\n" + location.href + "\n");
}, { once: true });
"#;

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
            .with_url(&home)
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
                                return address_slot.child(
                                    Input::new(&browser.input)
                                        .small()
                                        .w_full()
                                        .min_w_0()
                                        .rounded_lg()
                                        .bg(active_surface)
                                        .border_color(border_color)
                                        .prefix(tab.render_favicon(accent))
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
