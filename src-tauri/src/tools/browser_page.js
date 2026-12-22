// Runs in the page: numbers what can be used, reads the text, acts on one element.
(() => {
  const USABLE = "a[href],button,input:not([type=hidden]),select,textarea,summary,[contenteditable=''],[contenteditable=true],[onclick],[role=button],[role=link],[role=tab],[role=checkbox],[role=radio],[role=switch],[role=menuitem],[role=option],[role=combobox],[role=textbox]";
  const clean = (text, max) => {
    text = (text || "").replace(/\s+/g, " ").trim();
    return text.length > max ? text.slice(0, max) + "…" : text;
  };
  const visible = (el) => {
    const box = el.getBoundingClientRect();
    const style = getComputedStyle(el);
    return box.width > 0 && box.height > 0 && style.visibility !== "hidden" && style.display !== "none";
  };
  // Shadow roots included: many sites draw their buttons there.
  const all = (root, out = []) => {
    for (const el of root.querySelectorAll("*")) {
      if (el.matches(USABLE)) out.push(el);
      if (el.shadowRoot) all(el.shadowRoot, out);
    }
    return out;
  };
  // The text of a label without the field it wraps: a list would add its choices.
  const words = (item) => {
    const copy = item.cloneNode(true);
    copy.querySelectorAll("select,textarea,input,button").forEach((field) => field.remove());
    return copy.textContent;
  };
  const label = (el) => {
    const by = (el.getAttribute("aria-labelledby") || "").split(/\s+/).map((id) => id && document.getElementById(id)?.innerText).filter(Boolean).join(" ");
    const labels = el.labels ? [...el.labels].map(words).join(" ") : "";
    const button = el.tagName === "INPUT" && /^(submit|button|reset)$/.test(el.type) ? el.value : "";
    const text = /^(INPUT|SELECT|TEXTAREA)$/.test(el.tagName) ? "" : el.innerText;
    return clean(el.getAttribute("aria-label") || by || labels || button || text || el.placeholder || el.title || el.querySelector?.("img[alt]")?.alt || el.name || "", 100);
  };
  const describe = (el, ref) => {
    const tag = el.tagName.toLowerCase();
    const item = { ref, kind: el.getAttribute("role") || (tag === "a" ? "link" : tag === "input" ? el.type : tag), name: label(el) };
    if (tag === "a") item.url = clean(el.href, 200);
    if (tag === "select") {
      item.value = clean(el.selectedOptions[0]?.label, 100);
      item.options = [...el.options].slice(0, 30).map((option) => clean(option.label, 60));
    } else if (el.type === "checkbox" || el.type === "radio") item.checked = el.checked;
    else if (el.type === "password") item.value = el.value ? "(rempli)" : "";
    else if (/^(input|textarea)$/.test(tag) && !/^(submit|button|reset|image)$/.test(el.type)) item.value = clean(el.value, 200);
    if (el.disabled) item.disabled = true;
    return item;
  };
  const find = (ref) => {
    const el = (window.__agionRefs || [])[ref - 1];
    if (!el || !el.isConnected) throw new Error(`élément ${ref} absent : la page a changé, relis-la avec read`);
    return el;
  };
  const change = (el) => {
    el.dispatchEvent(new Event("input", { bubbles: true, composed: true }));
    el.dispatchEvent(new Event("change", { bubbles: true }));
  };
  return {
    read(find, offset, max) {
      const usable = all(document).filter(visible);
      window.__agionRefs = usable;
      const wanted = (find || "").toLowerCase();
      const items = usable.map((el, index) => describe(el, index + 1)).filter((item) => (item.name || item.value !== undefined) && (!wanted || JSON.stringify(item).toLowerCase().includes(wanted)));
      const text = (document.body?.innerText || "").replace(/\n{3,}/g, "\n\n");
      const part = text.slice(offset, offset + max);
      const page = { url: location.href, title: document.title, text: part, elements: items.slice(0, 120) };
      if (offset + max < text.length) page.next_offset = offset + max;
      if (items.length > 120) page.elements_left_out = items.length - 120;
      return page;
    },
    // Where to click: the centre of what is really on top.
    point(ref) {
      const el = find(ref);
      if (el.disabled) throw new Error(`« ${label(el)} » est désactivé`);
      el.scrollIntoView({ block: "center", inline: "center", behavior: "instant" });
      const box = [...el.getClientRects()].find((rect) => rect.width > 0 && rect.height > 0);
      if (!box) throw new Error(`« ${label(el)} » n'est plus visible`);
      const x = box.x + box.width / 2, y = box.y + box.height / 2;
      let top = document.elementFromPoint(x, y);
      while (top?.shadowRoot?.elementFromPoint(x, y) && top.shadowRoot.elementFromPoint(x, y) !== top) top = top.shadowRoot.elementFromPoint(x, y);
      const same = top && (el.contains(top) || top.contains(el) || [...(el.labels || [])].some((item) => item.contains(top)));
      if (!same) throw new Error(`« ${label(el)} » est couvert par « ${clean(top?.innerText, 80) || top?.tagName || "autre chose"} » : ferme-le d'abord`);
      return { x, y, name: label(el) };
    },
    fill(ref, value) {
      const el = find(ref);
      if (el.disabled || el.readOnly) throw new Error(`« ${label(el)} » n'est pas modifiable`);
      el.scrollIntoView({ block: "center", behavior: "instant" });
      el.focus();
      if (el.tagName === "SELECT") {
        const wanted = String(value).trim().toLowerCase();
        const option = [...el.options].find((item) => item.label.trim().toLowerCase() === wanted || item.value.toLowerCase() === wanted);
        if (!option) throw new Error(`choix « ${value} » absent de « ${label(el)} » : ${[...el.options].slice(0, 30).map((item) => item.label).join(", ")}`);
        el.value = option.value;
        change(el);
      } else if (el.type === "checkbox" || el.type === "radio") {
        if (el.checked !== /^(true|1|oui|yes|on)$/i.test(String(value))) el.click();
      } else if (el.type === "file") {
        throw new Error("l'envoi de fichier n'est pas possible : laisse l'utilisateur le faire dans la fenêtre");
      } else if (el.isContentEditable) {
        document.getSelection().selectAllChildren(el);
        document.execCommand("insertText", false, String(value));
      } else if ("value" in el) {
        // Through the native setter: React and others ignore a plain assignment.
        const proto = el.tagName === "TEXTAREA" ? HTMLTextAreaElement.prototype : HTMLInputElement.prototype;
        Object.getOwnPropertyDescriptor(proto, "value").set.call(el, String(value));
        change(el);
        if (String(value) && !el.value) throw new Error(`« ${label(el)} » (${el.type}) refuse la valeur « ${value} »`);
      } else throw new Error(`« ${label(el)} » ne se remplit pas`);
      return true;
    },
    // Changes while the page loads or redraws.
    state: () => `${document.readyState} ${location.href} ${document.body?.innerText.length} ${document.getElementsByTagName("*").length}`,
  };
})()
