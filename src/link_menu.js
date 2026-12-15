(() => {
    const bridge = window.webkit?.messageHandlers?.ipc || window.chrome?.webview || window.ipc;
    if (!bridge) return;
    const send = bridge.postMessage.bind(bridge);
    const token = "__OX_LINK_MENU_TOKEN__";
    let menu;

    function dismiss() {
        menu?.remove();
        menu = undefined;
    }

    function httpUrl(value, base) {
        if (value == null || !URL.canParse(value, base)) return;
        const url = new URL(value, base);
        if (url.protocol === "https:" || url.protocol === "http:") return url;
    }

    async function downloadImage(url) {
        try {
            const response = await fetch(url, { credentials: "include" });
            if (!response.ok) throw new Error("Image request failed");
            const blob = await response.blob();
            if (!blob.type.startsWith("image/") || blob.size > 32 * 1024 * 1024) {
                throw new Error("Image cannot be transferred from the page");
            }
            const reader = new FileReader();
            reader.onload = () => {
                send(token + "\nimage-data\n" + url.href + "\n" + reader.result);
            };
            reader.onerror = () => send(token + "\ndownload-image\n" + url.href);
            reader.readAsDataURL(blob);
        } catch {
            send(token + "\ndownload-image\n" + url.href);
        }
    }

    window.addEventListener("contextmenu", event => {
        dismiss();
        if (!event.isTrusted || event.defaultPrevented || event.shiftKey) return;

        const path = event.composedPath();
        const link = path.find(node =>
            node instanceof Element && node.matches("a[href], area[href]")
        );
        const image = path.find(node => node instanceof HTMLImageElement);
        const linkUrl = httpUrl(link?.getAttribute("href"), link?.baseURI);
        const imageSource = image?.currentSrc || image?.src;
        const imageUrl = imageSource ? new URL(imageSource, image.baseURI) : undefined;
        if (!linkUrl && !imageUrl) return;

        event.preventDefault();
        menu = document.createElement("div");
        menu.style.cssText = "all:initial!important;position:fixed!important;" +
            "inset:0 auto auto 0!important;z-index:2147483647!important";
        const shadow = menu.attachShadow({ mode: "closed" });
        const sheet = new CSSStyleSheet();
        sheet.replaceSync(`
            :host { color-scheme: light dark; }
            div { background: Canvas; color: CanvasText; border: 1px solid GrayText;
                  border-radius: 8px; box-shadow: 0 4px 16px #0004; padding: 4px;
                  min-width: 185px; font: 13px system-ui; }
            button { display: block; width: 100%; border: 0; border-radius: 4px;
                     padding: 7px 10px; text-align: start; font: inherit;
                     background: transparent; color: inherit; }
            button:hover, button:focus-visible { background: Highlight; color: HighlightText; }
        `);
        shadow.adoptedStyleSheets = [sheet];
        const actions = document.createElement("div");
        actions.setAttribute("aria-label", imageUrl ? "Image actions" : "Link actions");
        const items = [];
        if (imageUrl) {
            items.push(["download-image", "Download Image", imageUrl]);
        }
        if (linkUrl) {
            items.push(
                ["tab", "Open in New Tab", linkUrl],
                ["window", "Open in New Window", linkUrl],
                ["copy", "Copy Link", linkUrl],
                ["download", "Download Link", linkUrl],
            );
        }
        const buttons = items.map(([action, label, url]) => {
            const button = document.createElement("button");
            button.textContent = label;
            button.addEventListener("click", click => {
                if (!click.isTrusted) return;
                dismiss();
                if (action === "download-image") {
                    downloadImage(url);
                } else {
                    send(token + "\n" + action + "\n" + url.href);
                }
            });
            actions.append(button);
            return button;
        });
        shadow.append(actions);
        (document.fullscreenElement || document.documentElement).append(menu);

        const anchor = (imageUrl ? image : link).getBoundingClientRect();
        const x = event.clientX || anchor.left;
        const y = event.clientY || anchor.bottom;
        const bounds = menu.getBoundingClientRect();
        menu.style.setProperty("left", Math.max(0, Math.min(x, innerWidth - bounds.width)) + "px", "important");
        menu.style.setProperty("top", Math.max(0, Math.min(y, innerHeight - bounds.height)) + "px", "important");
        buttons[0].focus({ preventScroll: true });
    }, true);

    window.addEventListener("pointerdown", event => {
        if (menu && !event.composedPath().includes(menu)) dismiss();
    }, true);
    window.addEventListener("keydown", event => {
        if (menu && event.key === "Escape") {
            event.preventDefault();
            dismiss();
        }
    }, true);
    window.addEventListener("scroll", dismiss, true);
    window.addEventListener("resize", dismiss);
    window.addEventListener("blur", dismiss);
})();
