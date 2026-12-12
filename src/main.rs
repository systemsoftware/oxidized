use gpui_kit::{component::{
    IconName, button::Button
}};
use gpui_kit::*;
use gpui_kit::component::input::{Input, InputState, InputEvent};

//use gpui_webview::WebView;

use gpui_webview::{WebView};
use gpui_kit::{AppContext};

struct Browser {
      webview: Entity<WebView>,
      input: Entity<InputState>,
      _input_subscription: Subscription,
}

impl Browser {
    pub fn new(window: &mut Window, cx: &mut gpui_kit::App) -> Entity<Self> {
        let webview = cx.new(|cx| {
            let builder = wry::WebViewBuilder::new();

            let builder = builder.with_devtools(true);

            WebView::build(builder, window, cx).expect("Failed to create WebView")
        });

        let url = "https://www.google.com";
        webview.update(cx, |view, _| {
            view.load_url(&url);
        });
        let input = cx.new(|cx| InputState::new(window, cx));

        cx.new(|cx: &mut Context<Self>| {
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
            Self {
                webview,
                input,
                _input_subscription: input_subscription,
            }
        })
    }
}

impl Render for Browser {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {

        let back_webview = self.webview.clone();
        let forward_webview = self.webview.clone();
        let reload_webview = self.webview.clone();     
        let input = self.input.clone();   

        div()
            .flex()
            .flex_col()
            .size_full()
            .items_center()
            .justify_center()
            .gap_2()
            .child(
            div()
                .flex()
                .w_full()
                .max_w(px(720.))
                .px_2()
                .pt_2()
                .gap_2()
                .child(
                    Button::new("Back")
                        .icon(IconName::ChevronLeft)
                        .on_click(move |_, _, cx| {
                            if let Err(error) = back_webview.read(cx).raw().go_back() {
                                eprintln!("Could not go back: {error}");
                            }
                        })
                )
                .child(
                    Button::new("Forward")
                        .icon(IconName::ChevronRight)
                        .on_click(move |_, _, cx| {
                            if let Err(error) = forward_webview.read(cx).raw().go_forward() {
                                eprintln!("Could not go forward: {error}");
                            }
                        })
                )
                .child(
                    Input::new(&input).flex_1().min_w_0()
                )
                .child(
                    Button::new("Reload")
                        .icon(IconName::RotateCw)
                        .on_click(move |_, _, cx| {
                            if let Err(error) = reload_webview.read(cx).raw().reload() {
                                eprintln!("Could not reload: {error}");
                            }
                        })
                )
            )
            .child(
                self.webview.clone()
            )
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
