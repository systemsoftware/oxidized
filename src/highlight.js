(() => {    
    const OX_FIND_QUERY = "FIND_QUERY";
    const OX_HIGHLIGHT_CLASS = "oxidized-highlight";
    const OX_HIGHLIGHT_STYLE = "background-color: yellow; color: black;";

    console.log("Highlighting text:", OX_FIND_QUERY);

    const existingHighlights = document.querySelectorAll("." + OX_HIGHLIGHT_CLASS);
    existingHighlights.forEach((highlight) => {
        const parent = highlight.parentNode;
        if (parent) {
            parent.replaceChild(document.createTextNode(highlight.textContent || ""), highlight);
            parent.normalize();
        }
    });

    if (OX_FIND_QUERY) {
        const regex = new RegExp(OX_FIND_QUERY, "gi");
        const walker = document.createTreeWalker(document.body, NodeFilter.SHOW_TEXT, null, false);
        let node;
        while ((node = walker.nextNode())) {
            const matches = node.nodeValue?.match(regex);
            if (matches) {
                const span = document.createElement("span");
                span.className = OX_HIGHLIGHT_CLASS;
                span.style.cssText = OX_HIGHLIGHT_STYLE;
                span.textContent = node.nodeValue;
                node.parentNode?.replaceChild(span, node);
            }
        }
    }
})();