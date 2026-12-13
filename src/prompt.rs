use gpui_kit::{
    App, AppContext, Bounds, Context, Entity, InteractiveElement, IntoElement, ParentElement,
    Render, SharedString, Styled, Subscription, TaskExt, TitlebarOptions, Window, WindowBounds,
    WindowOptions,
    component::{
        ActiveTheme,
        button::{Button, ButtonVariants},
        input::{Input, InputEvent, InputState},
    },
    div, open_window, px, size,
};

pub struct PromptWindow {
    label: SharedString,
    input: Entity<InputState>,
    submitted: Option<SharedString>,
    _input_subscription: Subscription,
}

impl PromptWindow {
    /// Open a prompt and deliver its text, or `None` if the window is dismissed.
    pub fn open(
        cx: &mut App,
        title: impl Into<SharedString>,
        label: impl Into<SharedString>,
        initial_value: impl Into<SharedString>,
        on_complete: impl FnOnce(Option<SharedString>, &mut App) + 'static,
    ) {
        let title = title.into();
        let label = label.into();
        let initial_value = initial_value.into();
        let options = WindowOptions {
            titlebar: Some(TitlebarOptions {
                title: Some(title),
                ..Default::default()
            }),
            window_bounds: Some(WindowBounds::Windowed(Bounds::centered(
                None,
                size(px(440.), px(184.)),
                cx,
            ))),
            is_resizable: false,
            is_minimizable: false,
            ..Default::default()
        };

        open_window(options, cx, move |window, cx| {
            let input = cx.new(|cx| {
                let input = InputState::new(window, cx).default_value(initial_value);
                input.focus(window, cx);
                input
            });
            cx.new(|cx: &mut Context<Self>| {
                let input_subscription =
                    cx.subscribe_in(&input, window, |prompt, _, event, window, cx| {
                        if matches!(event, InputEvent::PressEnter { .. }) {
                            prompt.submit(window, cx);
                        }
                    });
                cx.on_release(move |prompt, cx| {
                    let value = prompt.submitted.take();
                    cx.defer(move |cx| on_complete(value, cx));
                })
                .detach();
                Self {
                    label,
                    input,
                    submitted: None,
                    _input_subscription: input_subscription,
                }
            })
        })
        .detach_and_log_err(cx);
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.submitted = Some(self.input.read(cx).value());
        window.remove_window();
    }
}

impl Render for PromptWindow {
    fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme();
        div()
            .size_full()
            .flex()
            .flex_col()
            .gap_3()
            .p_4()
            .bg(theme.background)
            .text_color(theme.foreground)
            .on_key_down(|event, window, cx| {
                if event.keystroke.key == "escape" {
                    cx.stop_propagation();
                    window.remove_window();
                }
            })
            .child(self.label.clone())
            .child(Input::new(&self.input).w_full())
            .child(
                div()
                    .flex()
                    .justify_end()
                    .gap_2()
                    .child(
                        Button::new("prompt-cancel")
                            .label("Cancel")
                            .ghost()
                            .on_click(|_, window, _| window.remove_window()),
                    )
                    .child(
                        Button::new("prompt-submit")
                            .label("Submit")
                            .primary()
                            .on_click(cx.listener(|prompt, _, window, cx| {
                                prompt.submit(window, cx);
                            })),
                    ),
            )
    }
}
