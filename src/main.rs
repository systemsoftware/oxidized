use gpui_kit::component::{
    ActiveTheme, IconName, Sizable, Theme, ThemeMode,
    button::{Button, ButtonVariants},
};
use gpui_kit::*;
use gpui_kit::component::input::{Input, InputState, InputEvent};

//use gpui_webview::WebView;

use gpui_webview::{WebView};
use gpui_kit::{AppContext};
use std::time::Duration;

struct Browser {
      webview: Entity<WebView>,
      input: Entity<InputState>,
      _input_subscription: Subscription,
      _appearance_subscription: Subscription,
      _address_sync: Task<()>,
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
        let url = "https://www.google.com";
        webview.update(cx, |view, _| {
            view.load_url(&url);
        });
        let input = cx.new(|cx| InputState::new(window, cx).default_value(url));

        cx.new(|cx: &mut Context<Self>| {
            let appearance_subscription = cx.observe_window_appearance(window, |browser, window, cx| {
                Self::sync_appearance(window, cx, &browser.webview);
            });
            let input_subscription = cx.subscribe_in(&input, window, |browser, state, event, _, cx| {
                match event {
                    InputEvent::Change => {}
                    InputEvent::PressEnter { secondary, .. } => {
                        println!("Enter pressed, secondary: {}", secondary);
                        let url = state.read(cx).value();
                        browser.webview.update(cx, |view, _| view.load_url(&url));
                    }
                    InputEvent::Focus => println!("Input focused"),
                    InputEvent::Blur => println!("Input blurred"),
                }
            });
            // Read the native URL to catch same-document navigation as well as page loads.
            let address_sync = cx.spawn_in(window, async move |browser, cx| {
                let mut last_url = url.to_owned();
                loop {
                    if browser.update_in(cx, |browser, window, cx| {
                        let Ok(url) = browser.webview.read(cx).raw().url() else {
                            return;
                        };
                        if url.is_empty() || url == last_url {
                            return;
                        }
                        last_url = url;
                        if browser.input.read(cx).value().as_ref() != last_url {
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
                _input_subscription: input_subscription,
                _appearance_subscription: appearance_subscription,
                _address_sync: address_sync,
            }
        })
    }
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let back_webview = self.webview.clone();
        let forward_webview = self.webview.clone();
        let reload_webview = self.webview.clone();
        let theme = cx.theme();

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
                                    .on_click(move |_, _, cx| {
                                        if let Err(error) = back_webview.read(cx).raw().go_back() {
                                            eprintln!("Could not go back: {error}");
                                        }
                                    }),
                            )
                            .child(
                                Button::new("Forward")
                                    .ghost()
                                    .small()
                                    .icon(IconName::ArrowRight)
                                    .tooltip("Forward")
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
            .child(div().flex_1().min_h_0().w_full().child(self.webview.clone()))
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
