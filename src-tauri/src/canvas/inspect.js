// Retouche d'un cadre du canevas, glissé par Willy dans la page quand elle est demandée avec
// ?inspect=1 (voir server.rs). La page est isolée de l'app : tout passe par des messages.
//
// Page → app : ready, hover {rect}, select {path, tag, label, text, inline, styles, rect},
//              tree {nodes, scripted}, html {html}.
// App → page : mode {on}, select {path}, style {path, prop, value}, text {path, value},
//              restore {path, style, text}, serialize.
//
// Chaque message porte `willy: "page"` ou `willy: "app"` : une page ouverte seule est son propre
// parent, elle ne doit pas prendre ses messages pour ceux de l'app.
//
// Un élément est désigné par son chemin depuis <body> : les rangs de ses ancêtres, « 0/2/1 ».
// Les retouches ne changent pas la structure, donc les chemins restent valables.
(() => {
  if (window.__willyInspect) return;
  window.__willyInspect = true;
  const ID = "__willy_inspect";
  const PROPS = [
    "width", "height", "display", "flexDirection", "gap", "justifyContent", "alignItems",
    "paddingTop", "paddingRight", "paddingBottom", "paddingLeft",
    "marginTop", "marginRight", "marginBottom", "marginLeft",
    "backgroundColor", "opacity", "borderRadius", "borderTopWidth", "borderTopColor", "borderTopStyle",
    "color", "fontFamily", "fontSize", "fontWeight", "lineHeight", "letterSpacing", "textAlign",
  ];
  let on = false;
  let selected = null;

  const post = (m) => parent.postMessage({ willy: "page", ...m }, "*");
  const pathOf = (el) => {
    const steps = [];
    while (el && el !== document.body && el.parentElement) {
      steps.unshift([...el.parentElement.children].indexOf(el));
      el = el.parentElement;
    }
    return steps.join("/");
  };
  const byPath = (path) => (path ? path.split("/").reduce((el, i) => el && el.children[+i], document.body) : document.body);
  const rectOf = (el) => {
    const r = el.getBoundingClientRect();
    return { x: r.left, y: r.top, width: r.width, height: r.height };
  };
  const label = (el) => (el.id ? `#${el.id}` : el.classList.length ? `.${el.classList[0]}` : "");
  const skipped = (el) => el.id === ID || ["SCRIPT", "STYLE", "LINK", "META", "TEMPLATE"].includes(el.tagName);
  const info = (el) => {
    const cs = getComputedStyle(el);
    const styles = {};
    for (const p of PROPS) styles[p] = cs[p];
    return {
      path: pathOf(el),
      tag: el.tagName.toLowerCase(),
      label: label(el),
      // Seul un élément sans enfant a un texte qu'on peut changer sans casser sa structure.
      text: el.children.length === 0 ? el.textContent : null,
      inline: el.getAttribute("style"),
      styles,
      rect: rectOf(el),
    };
  };
  const tree = () => {
    const nodes = [];
    const walk = (el, depth) => {
      for (const c of el.children) {
        if (skipped(c)) continue;
        const text = c.children.length === 0 ? c.textContent.trim().slice(0, 40) : "";
        nodes.push({ path: pathOf(c), tag: c.tagName.toLowerCase(), label: label(c), text, depth });
        if (depth < 12) walk(c, depth + 1);
      }
    };
    walk(document.body, 0);
    return nodes;
  };
  const select = (el) => {
    selected = el && el !== document.documentElement ? el : document.body;
    post({ type: "select", ...info(selected) });
  };
  const sendTree = () => post({ type: "tree", nodes: tree(), scripted: [...document.scripts].some((s) => s.id !== ID) });

  document.addEventListener("mouseover", (e) => on && post({ type: "hover", rect: rectOf(e.target) }), true);
  document.addEventListener("mouseleave", () => on && post({ type: "hover", rect: null }));
  // En retouche, un clic choisit l'élément au lieu d'agir (lien, bouton, formulaire).
  for (const kind of ["click", "mousedown", "submit"]) {
    document.addEventListener(
      kind,
      (e) => {
        if (!on) return;
        e.preventDefault();
        e.stopPropagation();
        if (kind === "click") select(e.target);
      },
      true,
    );
  }
  addEventListener("scroll", () => on && selected && post({ type: "select", ...info(selected) }), true);
  addEventListener("resize", () => on && selected && post({ type: "select", ...info(selected) }));

  addEventListener("message", (e) => {
    const m = e.data;
    if (!m || m.willy !== "app" || e.source !== parent) return;
    if (m.type === "mode") {
      on = !!m.on;
      selected = null;
      if (on) sendTree();
      return;
    }
    if (m.type === "serialize") {
      const root = document.documentElement.cloneNode(true);
      root.querySelector(`#${ID}`)?.remove();
      const doctype = document.doctype ? `<!DOCTYPE ${document.doctype.name}>\n` : "";
      post({ type: "html", html: `${doctype}${root.outerHTML}\n` });
      return;
    }
    const el = byPath(m.path);
    if (!el) return;
    if (m.type === "select") return select(el);
    if (m.type === "style") el.style.setProperty(m.prop, m.value);
    if (m.type === "text") el.textContent = m.value;
    if (m.type === "restore") {
      if (m.style == null) el.removeAttribute("style");
      else el.setAttribute("style", m.style);
      if (m.text != null) el.textContent = m.text;
    }
    if (el.getAttribute("style") === "") el.removeAttribute("style");
    select(el);
    if (m.type !== "style") sendTree();
  });

  post({ type: "ready" });
})();
