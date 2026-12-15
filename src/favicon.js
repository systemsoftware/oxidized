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