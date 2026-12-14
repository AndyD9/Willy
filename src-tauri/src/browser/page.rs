//! Ce que Willy lit et fait dans la page : le script qui numérote ses éléments cliquables, ceux
//! qui retrouvent un élément et y placent le curseur, et le texte qu'en reçoit le modèle.

use serde_json::Value;

/// Éléments cliquables listés, et texte de la page rendu au modèle, au plus.
pub(super) const MAX_ELEMENTS: usize = 120;
const MAX_TEXT: usize = 6000;

/// L'état de la page tel que le modèle le lit.
pub(super) fn describe(state: &Value) -> String {
    let text = |key: &str| state[key].as_str().unwrap_or("");
    let number = |key: &str| state[key].as_u64().unwrap_or(0);
    let mut out = format!("Page: {}\nURL: {}\nViewport: {}×{}", text("title"), text("url"), number("width"), number("height"));
    let (page_height, scroll) = (number("pageHeight"), number("scrollY"));
    if page_height > number("height") {
        out.push_str(&format!(" (page height {page_height}, scrolled to {scroll})"));
    }
    let elements = state["elements"].as_array().map(Vec::as_slice).unwrap_or_default();
    if elements.is_empty() {
        out.push_str("\n\nNo interactive element.");
    } else {
        out.push_str("\n\nInteractive elements (their number is the target of browser_click and browser_type):");
        for e in elements {
            let field = |key: &str| e[key].as_str().unwrap_or("");
            out.push_str(&format!("\n[{}] {} \"{}\"", e["n"], field("kind"), field("label")));
            if !field("value").is_empty() {
                out.push_str(&format!(" = \"{}\"", field("value")));
            }
            for flag in ["checked", "disabled"] {
                if e[flag] == true {
                    out.push_str(&format!(" ({flag})"));
                }
            }
        }
        if state["more"] == true {
            out.push_str("\n… more elements further down: scroll with browser_look.");
        }
    }
    let body = text("text").trim();
    if !body.is_empty() {
        out.push_str(&format!("\n\nText:\n{}", crate::tools::clip(body, MAX_TEXT)));
    }
    out
}

/// Numérote les éléments cliquables visibles (attributs `data-willy` et `data-willy-label`, que
/// `LOCATE_JS` relit) et rend l'état de la page.
pub(super) const SNAPSHOT_JS: &str = r#"(() => {
  const visible = el => {
    const r = el.getBoundingClientRect(), s = getComputedStyle(el);
    return r.width > 0 && r.height > 0 && s.visibility !== 'hidden' && s.display !== 'none';
  };
  const clean = t => String(t || '').trim().replace(/\s+/g, ' ').slice(0, 80);
  // Le texte d'un label sans celui du champ qu'il entoure (les options d'une liste, par exemple).
  const labelText = l => {
    const copy = l.cloneNode(true);
    copy.querySelectorAll('input,select,textarea,button').forEach(c => c.remove());
    return copy.textContent;
  };
  document.querySelectorAll('[data-willy]').forEach(e => { e.removeAttribute('data-willy'); e.removeAttribute('data-willy-label'); });
  const all = [...document.querySelectorAll('a[href],button,input:not([type=hidden]),select,textarea,summary,[role=button],[role=link],[role=tab],[role=menuitem],[role=checkbox],[role=switch],[contenteditable=true],[onclick]')].filter(visible);
  const kept = all.slice(0, __MAX__);
  const elements = kept.map((el, i) => {
    el.setAttribute('data-willy', i + 1);
    const tag = el.tagName.toLowerCase();
    const field = tag === 'input' || tag === 'textarea' || tag === 'select';
    const kind = tag === 'a' ? 'link' : tag === 'input' ? 'input ' + (el.type || 'text') : el.getAttribute('role') || tag;
    const label = field
      ? (el.labels && el.labels[0] && clean(labelText(el.labels[0]))) || el.getAttribute('aria-label') || el.placeholder || el.name || el.id
      : el.getAttribute('aria-label') || el.innerText || el.value || el.title || (el.querySelector('img') || {}).alt;
    const value = field && el.type !== 'password' && el.type !== 'checkbox' && el.type !== 'radio'
      ? (tag === 'select' && el.selectedOptions[0] ? el.selectedOptions[0].text : el.value) : '';
    el.setAttribute('data-willy-label', clean(label));
    return { n: i + 1, kind, label: clean(label), value: clean(value), checked: el.checked === true, disabled: el.disabled === true };
  });
  const root = document.documentElement;
  return {
    title: document.title, url: location.href, width: innerWidth, height: innerHeight,
    pageHeight: root.scrollHeight, scrollY: Math.round(scrollY), elements, more: all.length > kept.length,
    text: (document.body ? document.body.innerText : '').replace(/\n{3,}/g, '\n\n').slice(0, 20000),
  };
})()"#;

/// Trouve l'élément visé (numéro de la liste, texte visible, ou sélecteur CSS), l'amène à l'écran
/// et rend son centre. Un lien qui ouvrirait un nouvel onglet s'ouvre dans la page.
pub(super) const LOCATE_JS: &str = r#"target => {
  const find = () => {
    if (/^\d+$/.test(target.trim())) return document.querySelector('[data-willy="' + target.trim() + '"]');
    const wanted = target.trim().toLowerCase();
    const label = e => e.getAttribute('data-willy-label').toLowerCase();
    const listed = [...document.querySelectorAll('[data-willy]')];
    const byText = listed.find(e => label(e) === wanted) || listed.find(e => label(e).includes(wanted));
    if (byText) return byText;
    try { return document.querySelector(target); } catch (e) { return null; }
  };
  const el = find();
  if (!el) return null;
  window.__willyTarget = el;
  const link = el.closest('a[target]');
  if (link) link.removeAttribute('target');
  el.scrollIntoView({ block: 'center', inline: 'center' });
  const r = el.getBoundingClientRect();
  return { x: r.left + r.width / 2, y: r.top + r.height / 2 };
}"#;

/// Sur l'élément trouvé par `LOCATE_JS` : avec un texte, choisit l'option d'une liste (« select »,
/// ou « missing-option ») ; sans texte, y met le curseur et sélectionne son contenu, que la saisie
/// remplacera.
pub(super) const FOCUS_JS: &str = r#"text => {
  const el = window.__willyTarget;
  if (!el) return null;
  if (el.tagName === 'SELECT') {
    if (text === null) return 'select';
    const wanted = text.trim().toLowerCase();
    const option = [...el.options].find(o => o.text.trim().toLowerCase() === wanted || o.value.toLowerCase() === wanted);
    if (!option) return 'missing-option';
    el.value = option.value;
    el.dispatchEvent(new Event('input', { bubbles: true }));
    el.dispatchEvent(new Event('change', { bubbles: true }));
    return 'select';
  }
  if (text !== null) return 'field';
  el.focus();
  if (el.select) el.select(); else if (el.isContentEditable) document.execCommand('selectAll');
  return 'field';
}"#;
