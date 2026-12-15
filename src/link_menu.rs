use base64::{Engine, engine::general_purpose::STANDARD};
use gpui_kit::{App, ClipboardItem, Window, base::Root, http_client::Url};
use percent_encoding::percent_decode_str;
use reqwest::{
    blocking::Response,
    header::{CONTENT_DISPOSITION, CONTENT_TYPE},
};
use wry::{NewWindowResponse, WebViewBuilder};

use crate::{Browser, BrowserLaunch, open_browser};

fn web_url(value: &str) -> Option<Url> {
    let url = Url::parse(value).ok()?;
    matches!(url.scheme(), "http" | "https").then_some(url)
}

fn safe_filename(name: &str) -> Option<String> {
    let name = name.rsplit(['/', '\\']).next()?.trim();
    let name = name.replace(
        |ch: char| ch.is_control() || matches!(ch, ':' | '*' | '?' | '"' | '<' | '>' | '|'),
        "_",
    );
    let name = name.trim_matches('.');
    (!name.is_empty()).then(|| name.to_owned())
}

fn disposition_filename(header: &str) -> Option<String> {
    let (mut quoted, mut escaped) = (false, false);
    let parameters = header.split(|ch| match ch {
        _ if std::mem::take(&mut escaped) => false,
        '\\' if quoted => {
            escaped = true;
            false
        }
        '"' => {
            quoted = !quoted;
            false
        }
        ';' => !quoted,
        _ => false,
    });
    let mut filename = None;
    for parameter in parameters.skip(1) {
        let Some((key, value)) = parameter.trim().split_once('=') else {
            continue;
        };
        let value = value.trim();
        if key.trim().eq_ignore_ascii_case("filename*")
            && let Some((charset, rest)) = value.split_once('\'')
            && charset.eq_ignore_ascii_case("utf-8")
            && let Some((_, encoded)) = rest.split_once('\'')
            && let Ok(decoded) = percent_decode_str(encoded).decode_utf8()
            && let Some(name) = safe_filename(&decoded)
        {
            return Some(name);
        }
        if key.trim().eq_ignore_ascii_case("filename") {
            filename = safe_filename(value.trim_matches('"'));
        }
    }
    filename
}

fn url_filename(url: &Url) -> Option<String> {
    let segment = url.path_segments()?.next_back()?;
    safe_filename(&percent_decode_str(segment).decode_utf8().ok()?)
}

fn filename_with_type(mut name: String, mime: &str, image: bool) -> String {
    let path = std::path::Path::new(&name);
    let extension = path.extension().and_then(|value| value.to_str());
    let mime = mime.split(';').next().unwrap_or_default().trim();
    if let Some(extensions) = mime_guess::get_mime_extensions_str(mime)
        && let Some(preferred) = extensions.first()
        && (extension.is_none()
            || (image
                && !extensions.iter().any(|candidate| {
                    extension.is_some_and(|value| value.eq_ignore_ascii_case(candidate))
                })))
    {
        if image
            && extension.is_some()
            && let Some(stem) = path.file_stem().and_then(|value| value.to_str())
        {
            name.truncate(stem.len());
        }
        name.push('.');
        name.push_str(preferred);
    }
    name
}

fn response_type(response: &Response) -> &str {
    response
        .headers()
        .get(CONTENT_TYPE)
        .and_then(|value| value.to_str().ok())
        .unwrap_or_default()
}

async fn download_url(
    url: Url,
    image: bool,
    cx: &mut gpui_kit::AsyncWindowContext,
) -> gpui_kit::Result<()> {
    let response = cx
        .background_executor()
        .spawn(async move { reqwest::blocking::get(url)?.error_for_status() })
        .await?;
    let mime = response_type(&response);
    if image && !mime.starts_with("image/") {
        return Err(std::io::Error::other("The server did not return an image").into());
    }
    let name = response
        .headers()
        .get(CONTENT_DISPOSITION)
        .and_then(|value| value.to_str().ok())
        .and_then(disposition_filename)
        .or_else(|| url_filename(response.url()))
        .unwrap_or_else(|| "download".to_owned());
    let filename = filename_with_type(name, mime, image);
    save_download(response, filename, cx).await
}

async fn save_image_data(
    value: &str,
    cx: &mut gpui_kit::AsyncWindowContext,
) -> gpui_kit::Result<()> {
    let invalid = || std::io::Error::other("Invalid image data");
    let (source, data) = value.split_once('\n').ok_or_else(invalid)?;
    let (mime, encoded) = data
        .strip_prefix("data:")
        .and_then(|data| data.split_once(";base64,"))
        .filter(|(mime, encoded)| {
            mime.starts_with("image/") && encoded.len() <= (32 * 1024 * 1024 + 2) / 3 * 4
        })
        .ok_or_else(invalid)?;
    let name = web_url(source)
        .as_ref()
        .and_then(url_filename)
        .unwrap_or_else(|| "image".to_owned());
    let filename = filename_with_type(name, mime, true);
    let encoded = encoded.to_owned();
    let image = cx
        .background_executor()
        .spawn(async move { STANDARD.decode(encoded) })
        .await?;
    save_download(std::io::Cursor::new(image), filename, cx).await
}

async fn save_download(
    mut response: impl std::io::Read + Send + 'static,
    filename: String,
    cx: &mut gpui_kit::AsyncWindowContext,
) -> gpui_kit::Result<()> {
    let executor = cx.background_executor().clone();
    let directory = dirs::download_dir()
        .or_else(dirs::home_dir)
        .unwrap_or(std::env::current_dir()?);
    let selection = cx.update(|_, cx| cx.prompt_for_new_path(&directory, Some(&filename)))?;
    let Some(path) = selection.await?? else {
        return Ok(());
    };

    executor
        .spawn(async move {
            // Stage beside the destination so a failed transfer leaves any existing file intact.
            let directory = path
                .parent()
                .filter(|parent| !parent.as_os_str().is_empty());
            let mut file = tempfile::NamedTempFile::new_in(
                directory.unwrap_or_else(|| std::path::Path::new(".")),
            )?;
            std::io::copy(&mut response, file.as_file_mut())?;
            file.persist(path)?;
            Ok(())
        })
        .await
}

pub(crate) fn install<'a>(
    builder: WebViewBuilder<'a>,
    window: &Window,
    cx: &App,
    add_to_history: bool,
    on_other_message: impl Fn(&str) + 'static,
) -> WebViewBuilder<'a> {
    let source = window.to_async(cx);
    let popup_source = source.clone();
    let token = uuid::Uuid::new_v4().to_string();
    let script = include_str!("link_menu.js").replace("__OX_LINK_MENU_TOKEN__", &token);
    let prefix = format!("{token}\n");
    builder
        .with_initialization_script_for_main_only(script, false)
        .with_new_window_req_handler(move |value, _features| {
            #[cfg(target_os = "macos")]
            if crate::web_permissions::popup_blocked(&_features.opener.webview) {
                return NewWindowResponse::Deny;
            }
            let Some(url) = web_url(&value) else {
                return NewWindowResponse::Allow;
            };
            popup_source
                .spawn(async move |cx| {
                    let _ = cx.update(|_, cx| {
                        open_browser(
                            cx,
                            BrowserLaunch::Link {
                                url,
                                add_to_history,
                            },
                        );
                    });
                })
                .detach();
            NewWindowResponse::Deny
        })
        .with_ipc_handler(move |request| {
            let body = request.body();
            let Some(message) = body.strip_prefix(&prefix) else {
                on_other_message(body);
                return;
            };
            let Some((action, value)) = message.split_once('\n') else {
                return;
            };
            if action == "image-data" {
                let value = value.to_owned();
                source
                    .spawn(async move |cx| {
                        if let Err(error) = save_image_data(&value, cx).await {
                            eprintln!("Could not save image: {error}");
                        }
                    })
                    .detach();
                return;
            }
            let Some(url) = web_url(value) else {
                return;
            };
            let action = action.to_owned();
            source
                .spawn(async move |cx| {
                    if matches!(action.as_str(), "download" | "download-image") {
                        if let Err(error) = download_url(url, action == "download-image", cx).await
                        {
                            eprintln!("Could not download: {error}");
                        }
                        return;
                    }
                    let _ = cx.update(|window, cx| match action.as_str() {
                        "tab" => {
                            if let Some(Some(root)) = window.root::<Root>()
                                && let Ok(browser) =
                                    root.read(cx).view().clone().downcast::<Browser>()
                            {
                                browser.update(cx, |browser, cx| {
                                    browser.open_tab_at(
                                        window,
                                        cx,
                                        add_to_history,
                                        Some(url.as_str()),
                                    );
                                });
                            }
                        }
                        "window" => open_browser(
                            cx,
                            BrowserLaunch::Link {
                                url,
                                add_to_history,
                            },
                        ),
                        "copy" => cx.write_to_clipboard(ClipboardItem::new_string(url.to_string())),
                        _ => {}
                    });
                })
                .detach();
        })
}
