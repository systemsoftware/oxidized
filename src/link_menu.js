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

    window.addEventListener("contextmenu", event => {
        dismiss();
        if (!event.isTrusted || event.defaultPrevented || event.shiftKey) return;

        const link = event.composedPath().find(node =>
            node instanceof Element && node.matches("a[href], area[href]")
        );
        if (!link) return;
        const href = link.getAttribute("href");
        if (!URL.canParse(href, link.baseURI)) return;
        const url = new URL(href, link.baseURI);
        if (url.protocol !== "https:" && url.protocol !== "http:") return;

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
        actions.setAttribute("aria-label", "Link actions");
        const buttons = [
            ["tab", "Open in New Tab"],
            ["window", "Open in New Window"],
            ["copy", "Copy Link"],
            ['download', 'Download Link'],
        ].map(([action, label]) => {
            const button = document.createElement("button");
            button.textContent = label;
            button.addEventListener("click", click => {
                if (!click.isTrusted) return;
                dismiss();
                send(token + "\n" + action + "\n" + url.href);
            });
            actions.append(button);
            return button;
        });
        shadow.append(actions);
        (document.fullscreenElement || document.documentElement).append(menu);

        const anchor = link.getBoundingClientRect();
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
