use std::ptr::NonNull;

use block2::{Block, RcBlock};
use gpui_kit::{AsyncWindowContext, http_client::Url};
use objc2::{
    DefinedClass, MainThreadOnly, Message, define_class, msg_send,
    rc::Retained,
    runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject, Sel},
    sel,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAlertSecondButtonReturn, NSWorkspace,
    NSWorkspaceOpenConfiguration,
};
use objc2_foundation::{NSArray, NSString, NSURL};
use objc2_web_kit::{
    WKFrameInfo, WKMediaCaptureState, WKMediaCaptureType, WKNavigationAction,
    WKNavigationActionPolicy, WKNavigationDelegate, WKNavigationType, WKPermissionDecision,
    WKSecurityOrigin, WKUIDelegate, WKWebView, WKWebViewConfiguration, WKWebpagePreferences,
    WKWindowFeatures,
};
use wry::WebViewExtMacOS;

use crate::{
    database::{self, SitePermission},
    prompt::PromptWindow,
    settings::Config,
};

fn origin(value: &str) -> Option<String> {
    let url = Url::parse(value).ok()?;
    matches!(url.scheme(), "http" | "https").then(|| url.origin().ascii_serialization())
}

fn security_origin(value: &WKSecurityOrigin) -> Option<String> {
    let (scheme, host, port) = unsafe { (value.protocol(), value.host(), value.port()) };
    let host = host.to_string();
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else {
        host
    };
    let mut url = Url::parse(&format!("{scheme}://{host}")).ok()?;
    if port != 0 {
        url.set_port(Some(port.try_into().ok()?)).ok()?;
    }
    origin(url.as_str())
}

fn setting(origin: &str, permission: SitePermission) -> Option<bool> {
    match database::saved_permission(origin, permission) {
        Ok(value) => value,
        Err(error) => {
            eprintln!("Could not read site permission: {error}");
            Some(false)
        }
    }
}

fn request_permission(
    view: &WKWebView,
    source: &WKSecurityOrigin,
    requested: &[SitePermission],
    persist: bool,
    reply: &Block<dyn Fn(WKPermissionDecision)>,
) {
    let Some(source) = security_origin(source) else {
        reply.call((WKPermissionDecision::Deny,));
        return;
    };

    let mut undecided = Vec::new();
    for &permission in requested {
        match setting(&source, permission) {
            Some(false) => {
                reply.call((WKPermissionDecision::Deny,));
                return;
            }
            Some(true) => {}
            None => undecided.push(permission),
        }
    }
    if undecided.is_empty() {
        reply.call((WKPermissionDecision::Grant,));
        return;
    }

    let Some(window) = view.window() else {
        reply.call((WKPermissionDecision::Deny,));
        return;
    };
    let labels = undecided
        .iter()
        .map(|permission| permission.label())
        .collect::<Vec<_>>()
        .join(" and ");
    let alert = NSAlert::new(view.mtm());
    alert.setMessageText(&NSString::from_str(&format!(
        "Allow {source} to access {labels}?"
    )));
    alert.addButtonWithTitle(&NSString::from_str(if persist {
        "Allow"
    } else {
        "Allow Once"
    }));
    alert.addButtonWithTitle(&NSString::from_str("Block"));
    alert
        .addButtonWithTitle(&NSString::from_str("Cancel"))
        .setKeyEquivalent(&NSString::from_str("\u{1b}"));

    let reply = reply.copy();
    let completion = RcBlock::new(move |response| {
        let allowed = if response == NSAlertFirstButtonReturn {
            true
        } else if response == NSAlertSecondButtonReturn {
            false
        } else {
            reply.call((WKPermissionDecision::Deny,));
            return;
        };
        if persist && let Err(error) = database::set_permissions(&source, &undecided, allowed) {
            eprintln!("Could not save permission decision: {error}");
            reply.call((WKPermissionDecision::Deny,));
            return;
        }
        reply.call((if allowed {
            WKPermissionDecision::Grant
        } else {
            WKPermissionDecision::Deny
        },));
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&completion));
}

fn javascript_dialog(view: &WKWebView, frame: &WKFrameInfo, message: &NSString) -> Retained<NSAlert> {
    let source = unsafe { frame.securityOrigin() };
    let title = security_origin(&source).unwrap_or_else(|| "JavaScript".into());
    let alert = NSAlert::new(view.mtm());
    alert.setMessageText(&NSString::from_str(&title));
    alert.setInformativeText(message);
    alert.addButtonWithTitle(&NSString::from_str("OK"));
    alert
}

struct SiteUiState {
    previous: Retained<ProtocolObject<dyn WKUIDelegate>>,
    persist: bool,
    window: AsyncWindowContext,
}

fn external_navigation(view: &WKWebView, action: &WKNavigationAction) -> bool {
    let request = unsafe { action.request() };
    let Some(destination) = request.URL() else {
        return false;
    };
    let Some(scheme) = destination.scheme() else {
        return false;
    };
    if matches!(
        scheme.to_string().to_ascii_lowercase().as_str(),
        "http" | "https" | "file" | "about" | "data" | "blob" | "javascript" | "ox-home"
    ) {
        return false;
    }

    let user_link = unsafe { action.navigationType() } == WKNavigationType::LinkActivated;
    let top_level =
        unsafe { action.targetFrame() }.is_none_or(|frame| unsafe { frame.isMainFrame() });
    let source = unsafe { action.sourceFrame() };
    if user_link
        && top_level
        && let Some(source) = source
        && unsafe { source.isMainFrame() }
        && let Some(page) = security_origin(unsafe { source.securityOrigin() }.as_ref())
    {
        offer_handoff(view, destination, &page, &scheme);
    }
    true
}

fn offer_handoff(view: &WKWebView, destination: Retained<NSURL>, source: &str, scheme: &NSString) {
    let Some(window) = view.window() else { return };
    let workspace = NSWorkspace::sharedWorkspace();
    let alert = NSAlert::new(view.mtm());
    let Some(handler) = workspace.URLForApplicationToOpenURL(&destination) else {
        alert.setMessageText(&NSString::from_str(&format!(
            "No app is installed to open {scheme} links."
        )));
        alert.beginSheetModalForWindow_completionHandler(&window, None);
        return;
    };
    let name = handler
        .URLByDeletingPathExtension()
        .and_then(|url| url.lastPathComponent())
        .map(|name| name.to_string())
        .unwrap_or_else(|| "external app".into());
    alert.setMessageText(&NSString::from_str(&format!("Open {name}?")));
    alert.setInformativeText(&NSString::from_str(&format!(
        "{source} wants to open a {scheme} link."
    )));
    alert.addButtonWithTitle(&NSString::from_str("Open App"));
    alert.addButtonWithTitle(&NSString::from_str("Cancel"));
    let completion = RcBlock::new(move |response| {
        if response == NSAlertFirstButtonReturn {
            let links = NSArray::from_slice(&[&*destination]);
            let configuration = NSWorkspaceOpenConfiguration::configuration();
            let completed = RcBlock::new(|_, error: *mut objc2_foundation::NSError| {
                if let Some(error) = unsafe { error.as_ref() } {
                    eprintln!(
                        "Could not hand off the external link: {}",
                        error.localizedDescription()
                    );
                }
            });
            workspace.openURLs_withApplicationAtURL_configuration_completionHandler(
                &links,
                &handler,
                &configuration,
                Some(&completed),
            );
        }
    });
    alert.beginSheetModalForWindow_completionHandler(&window, Some(&completion));
}

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = SiteUiState]
    struct SiteUiDelegate;

    impl SiteUiDelegate {
        #[unsafe(method(respondsToSelector:))]
        fn responds(&self, selector: Sel) -> bool {
            let own: bool = unsafe { msg_send![super(self), respondsToSelector: selector] };
            own || self.ivars().previous.respondsToSelector(selector)
        }

        #[unsafe(method_id(forwardingTargetForSelector:))]
        fn forwarding_target(&self, _: Sel) -> Retained<AnyObject> {
            self.ivars().previous.clone().into()
        }
    }

    unsafe impl NSObjectProtocol for SiteUiDelegate {}
    unsafe impl WKUIDelegate for SiteUiDelegate {
        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn javascript_alert(
            &self,
            view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            reply: &Block<dyn Fn()>,
        ) {
            let Some(window) = view.window() else {
                reply.call(());
                return;
            };
            let alert = javascript_dialog(view, frame, message);
            let reply = reply.copy();
            let completion = RcBlock::new(move |_| reply.call(()));
            alert.beginSheetModalForWindow_completionHandler(&window, Some(&completion));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn javascript_confirm(
            &self,
            view: &WKWebView,
            message: &NSString,
            frame: &WKFrameInfo,
            reply: &Block<dyn Fn(Bool)>,
        ) {
            let Some(window) = view.window() else {
                reply.call((Bool::NO,));
                return;
            };
            let alert = javascript_dialog(view, frame, message);
            alert
                .addButtonWithTitle(&NSString::from_str("Cancel"))
                .setKeyEquivalent(&NSString::from_str("\u{1b}"));
            let reply = reply.copy();
            let completion = RcBlock::new(move |response| {
                reply.call((Bool::new(response == NSAlertFirstButtonReturn),));
            });
            alert.beginSheetModalForWindow_completionHandler(&window, Some(&completion));
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn javascript_prompt(
            &self,
            _: &WKWebView,
            message: &NSString,
            default_text: Option<&NSString>,
            frame: &WKFrameInfo,
            reply: &Block<dyn Fn(*mut NSString)>,
        ) {
            let source = unsafe { frame.securityOrigin() };
            let title = security_origin(&source).unwrap_or_else(|| "JavaScript Prompt".into());
            let message = message.to_string();
            let default_text = default_text.map(ToString::to_string).unwrap_or_default();
            let reply = reply.copy();

            // Enter GPUI after the WebKit callback returns to the event loop.
            self.ivars()
                .window
                .spawn(async move |cx| {
                    let completion = reply.clone();
                    let opened = cx.update(move |_, cx| {
                        PromptWindow::open(cx, title, message, default_text, move |value, _| {
                            let value = value.map(|text| NSString::from_str(text.as_ref()));
                            let result = value.as_ref().map_or(std::ptr::null_mut(), |text| {
                                Retained::as_ptr(text).cast_mut()
                            });
                            completion.call((result,));
                        });
                    });
                    if opened.is_err() {
                        reply.call((std::ptr::null_mut(),));
                    }
                })
                .detach();
        }

        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn media_permission(
            &self,
            view: &WKWebView,
            source: &WKSecurityOrigin,
            _: &WKFrameInfo,
            kind: WKMediaCaptureType,
            reply: &Block<dyn Fn(WKPermissionDecision)>,
        ) {
            let permissions: &[SitePermission] = match kind {
                WKMediaCaptureType::Camera => &[SitePermission::Camera],
                WKMediaCaptureType::Microphone => &[SitePermission::Microphone],
                WKMediaCaptureType::CameraAndMicrophone => &[SitePermission::Camera, SitePermission::Microphone],
                _ => {
                    reply.call((WKPermissionDecision::Deny,));
                    return;
                }
            };
            request_permission(view, source, permissions, self.ivars().persist, reply);
        }

        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn new_window(
            &self,
            view: &WKWebView,
            configuration: &WKWebViewConfiguration,
            action: &WKNavigationAction,
            features: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            if external_navigation(view, action) {
                None
            } else { unsafe {
                self.ivars().previous.webView_createWebViewWithConfiguration_forNavigationAction_windowFeatures(
                    view, configuration, action, features,
                )
            }}
        }
    }

    impl SiteUiDelegate {
        #[unsafe(method(webView:requestGeolocationPermissionForOrigin:initiatedByFrame:decisionHandler:))]
        fn location_permission(
            &self,
            view: &WKWebView,
            source: &WKSecurityOrigin,
            _: &WKFrameInfo,
            reply: &Block<dyn Fn(WKPermissionDecision)>,
        ) {
            request_permission(view, source, &[SitePermission::Location], self.ivars().persist, reply);
        }
    }
);

define_class!(
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[ivars = Retained<ProtocolObject<dyn WKNavigationDelegate>>]
    struct SiteNavigationDelegate;

    impl SiteNavigationDelegate {
        #[unsafe(method(respondsToSelector:))]
        fn responds(&self, selector: Sel) -> bool {
            let own: bool = unsafe { msg_send![super(self), respondsToSelector: selector] };
            own || self.ivars().respondsToSelector(selector)
        }

        #[unsafe(method_id(forwardingTargetForSelector:))]
        fn forwarding_target(&self, _: Sel) -> Retained<AnyObject> {
            self.ivars().clone().into()
        }
    }

    unsafe impl NSObjectProtocol for SiteNavigationDelegate {}
    unsafe impl WKNavigationDelegate for SiteNavigationDelegate {
        #[unsafe(method(webView:decidePolicyForNavigationAction:preferences:decisionHandler:))]
        fn navigation(
            &self,
            view: &WKWebView,
            action: &WKNavigationAction,
            preferences: &WKWebpagePreferences,
            reply: &Block<dyn Fn(WKNavigationActionPolicy, NonNull<WKWebpagePreferences>)>,
        ) {
            let main_frame = unsafe { action.targetFrame() }.is_some_and(|frame| unsafe { frame.isMainFrame() });
            // A targetless link is handled by the UI delegate when WebKit creates a window.
            if unsafe { action.targetFrame() }.is_some() && external_navigation(view, action) {
                reply.call((WKNavigationActionPolicy::Cancel, NonNull::from(preferences)));
                return;
            }
            if objc2::available!(macos = 11.0)
                && main_frame
                && let Some(url) = unsafe { action.request() }.URL()
                && let Some(url) = url.absoluteString()
                && let Some(source) = origin(&url.to_string())
                && let Some(allowed) = setting(&source, SitePermission::JavaScript)
            {
                unsafe { preferences.setAllowsContentJavaScript(allowed) };
            }

            if preferences.respondsToSelector(sel!(setGlobalPrivacyControlEnabled:)) {
                let enabled = Bool::new(Config::load_or_default().gpc);
                // The runtime check keeps this compatible with older WebKit versions.
                let _: () = unsafe { msg_send![preferences, setGlobalPrivacyControlEnabled: enabled] };
            }

            let previous = self.ivars();
            if previous.respondsToSelector(sel!(webView:decidePolicyForNavigationAction:decisionHandler:)) {
                let reply = reply.copy();
                let preferences = preferences.retain();
                let bridge = RcBlock::new(move |policy| {
                    reply.call((policy, NonNull::from(&*preferences)));
                });
                unsafe { previous.webView_decidePolicyForNavigationAction_decisionHandler(view, action, &bridge) };
            } else {
                reply.call((WKNavigationActionPolicy::Allow, NonNull::from(preferences)));
            }
        }
    }
);

// WebKit holds these delegates weakly. Each proxy forwards the selectors owned by Wry.
pub(crate) struct Delegates {
    _ui: Option<Retained<SiteUiDelegate>>,
    _navigation: Option<Retained<SiteNavigationDelegate>>,
}

impl Delegates {
    pub(crate) fn install(
        webview: &wry::WebView,
        persist: bool,
        window: AsyncWindowContext,
    ) -> Self {
        let view = webview.webview();
        let mtm = view.mtm();
        unsafe {
            let ui = view.UIDelegate().map(|previous| {
                let delegate: Retained<SiteUiDelegate> = msg_send![
                    super(SiteUiDelegate::alloc(mtm).set_ivars(SiteUiState { previous, persist, window })),
                    init
                ];
                view.setUIDelegate(Some(ProtocolObject::from_ref(&*delegate)));
                delegate
            });
            let navigation = view.navigationDelegate().map(|previous| {
                let delegate: Retained<SiteNavigationDelegate> = msg_send![
                    super(SiteNavigationDelegate::alloc(mtm).set_ivars(previous)),
                    init
                ];
                view.setNavigationDelegate(Some(ProtocolObject::from_ref(&*delegate)));
                delegate
            });
            Self {
                _ui: ui,
                _navigation: navigation,
            }
        }
    }
}

fn current_origin(view: &WKWebView) -> Option<String> {
    origin(&unsafe { view.URL() }?.absoluteString()?.to_string())
}

pub(crate) fn popup_blocked(view: &WKWebView) -> bool {
    current_origin(view)
        .is_some_and(|source| setting(&source, SitePermission::Popups) == Some(false))
}

pub(crate) fn apply_change(
    webview: &wry::WebView,
    source: &str,
    permission: SitePermission,
    allowed: bool,
) {
    let view = webview.webview();
    if current_origin(&view).as_deref() != Some(source) {
        return;
    }
    match permission {
        SitePermission::JavaScript | SitePermission::Location => {
            if let Err(error) = webview.reload() {
                eprintln!("Could not reload after site permission change: {error}");
            }
        }
        SitePermission::Camera if !allowed => unsafe {
            view.setCameraCaptureState_completionHandler(WKMediaCaptureState::None, None);
        },
        SitePermission::Microphone if !allowed => unsafe {
            view.setMicrophoneCaptureState_completionHandler(WKMediaCaptureState::None, None);
        },
        _ => {}
    }
}
