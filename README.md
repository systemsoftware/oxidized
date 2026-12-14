# Oxidized

**A lightweight web browser written in Rust.**

Oxidized is a minimal web browser built with GPUI and Wry, designed to be fast, responsive, and unobtrusive. It uses the platform's existing web rendering engine rather than bundling its own, keeping the application small without sacrificing modern web compatibility.

More browser, less browser UI.

## Features

- **Compact interface** — A unified tab and address bar that maximizes space for web content.
- **Native rendering** — A GPU-accelerated browser interface built with GPUI, the UI framework behind Zed.
- **Private tabs** — Browse privately without opening a separate window.
- **Split view** — Browse two pages side by side without leaving the current window.
- **Smart address bar** — Autocomplete using browsing history and DuckDuckGo search suggestions.
- **Bookmarks** — Save and access websites directly from the toolbar.
- **Browsing history** — View, filter, and clear locally stored history.
- **Customization** — Configure your homepage, search engine, and user agent.
- **Adaptive appearance** — Automatically follows the system's light or dark appearance.
- **Lightweight** — An optimized macOS executable of approximately 20 MB.

## Architecture

Oxidized uses a native Rust interface with system-provided webviews.

| Technology | Purpose |
| --- | --- |
| Rust | Application logic |
| GPUI | GPU-accelerated user interface |
| GPUI WebView | Native webview integration |
| Wry | Platform web rendering |
| SQLite | Local bookmarks and history |
| Confy | Persistent configuration |

By using Wry, Oxidized avoids distributing an entire rendering engine with the application.

| Platform | Web engine |
| --- | --- |
| macOS | WebKit |
| Windows | WebView2 |
| Linux | WebKitGTK |

Platform support is still under development.

## Building from source

### Requirements

- Rust and Cargo (Rust 2024 edition)
- Platform-specific GPUI and Wry dependencies
- Git

### Build

```sh
git clone https://github.com/systemsoftware/oxidized.git
cd oxidized
cargo build --release
```

### Run

```sh
cargo run --release
```

The compiled executable is located at `target/release/browser` (`browser.exe` on Windows).

Release builds use link-time optimization and stripped symbols to reduce executable size.

## Privacy

Private tabs use incognito webviews and are excluded from Oxidized's browsing history. Address bar autocomplete is also disabled while using a private tab.

Bookmarks and browsing history are stored locally using SQLite. Browsing history can be cleared manually or automatically when quitting the browser.

Search suggestions in regular tabs are provided by DuckDuckGo.

## Philosophy

A browser should be a window to the web, not something that gets in its way.

Oxidized focuses on a responsive interface, a small application footprint, and useful browsing features without unnecessary complexity.

## Development

Oxidized is currently in early development. Features, interfaces, and platform compatibility may change.
