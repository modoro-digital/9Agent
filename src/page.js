// Runs inside the page. Returns JSON text; Rust never evaluates anything the page sends back.
(op, id, offset, first) => {
  const TEXT_MAX = 8000, ITEMS_MAX = 120;
  const store = window.__nineflow ||= { seen: new Map(), ids: new WeakMap() };
  const clean = (s, n) => (s || "").replace(/\s+/g, " ").trim().slice(0, n);
  const secret = (e) => e.type === "password" || /cc-|one-time-code/.test(e.autocomplete || "");
  // What a field holds is never shown: it may be a password the browser or the person filled in.
  const label = (e) => clean(e.getAttribute("aria-label") || lists.uncut(e, e.innerText) ||
    (/^(submit|button|reset)$/.test(e.type) && e.value) || (e.labels && e.labels[0] && e.labels[0].innerText) ||
    e.placeholder || e.title || e.name || (e.querySelector("img") || {}).alt, 90);
  // A button with only an icon is described by the text around it.
  const hint = (e) => {
    const near = e.closest("li,tr,article,section,form,div");
    const text = near ? clean(near.innerText, 60) : "";
    return text ? `no name, near: ${text}` : "";
  };
  // The same without today's numbers, such as a price, to know it again another day.
  const around = (e) => hint(e).replace(/\d+/g, "*");
  //LISTS
  const isSearch = (e) => !secret(e) && (e.type === "search" || e.name === "q" || e.getAttribute("role") === "searchbox" ||
    !!e.closest("[role=search]"));

  if (op === "snapshot") {
    const found = document.querySelectorAll(
      "a[href],button,input:not([type=hidden]),textarea,select,[role=button],[role=link],[role=combobox],[role=checkbox],[role=radio],[role=switch],[role=tab],[role=menuitem],[role=option]");
    // A number is never given to a second element in this tab: an old number must fail, not hit another button.
    // `first` comes from Rust, so counting goes on after a navigation.
    let next = Math.max(first, store.next || 0), shown = 0;
    const lines = [];
    let more = 0;
    for (const e of found) {
      const r = e.getBoundingClientRect();
      if (r.width < 2 || r.height < 2 || getComputedStyle(e).visibility === "hidden") continue;
      const name = label(e) || hint(e);
      const field = /^(INPUT|TEXTAREA|SELECT)$/.test(e.tagName);
      if (!name && !field) continue;
      if (shown >= ITEMS_MAX) { more++; continue; }
      // A link that opens a new tab would leave the agent behind on the old one.
      if (e.target === "_blank") e.target = "_self";
      const kind = field ? (e.type || e.tagName.toLowerCase()) : e.tagName === "A" ? "link" : "button";
      if (!store.ids.has(e)) store.ids.set(e, next++);
      const n = store.ids.get(e);
      lines.push(`[${n}] ${kind} "${name}"` + (e.href ? ` -> ${e.href.slice(0, 160)}` : ""));
      store.seen.set(n, { e, name });
      shown++;
    }
    store.next = next;
    // Headings and columns are marked as in Markdown, which says more to a model than the bare words.
    const heads = new Map([...document.querySelectorAll("h1,h2,h3")].map((h) => [clean(h.innerText, 300), "#".repeat(h.tagName[1]) + " "]));
    const text = (document.body ? document.body.innerText : "").replace(/ *\t[ \t]*/g, " | ").replace(/ +/g, " ")
      .replace(/\n\s*\n+/g, "\n").split("\n").map((l) => (l.trim() && heads.get(l.trim()) || "") + l).join("\n");
    // Detected so the agent can stop for a person. 9Flow never tries to solve or avoid one.
    // On a page with real content it only guards a form (or is a site-wide badge), so reading can go on.
    const captcha = location.pathname.startsWith("/sorry/") || text.length < 1500 &&
      [...document.querySelectorAll("iframe[src*='recaptcha/api2/anchor'],iframe[src*='hcaptcha.com'],iframe[src*='challenges.cloudflare.com']")]
        .some((f) => { const r = f.getBoundingClientRect(); return r.width > 200 && r.height > 50; });
    // Short pages only, by their first words: an article about it is not one.
    const turned_away = text.length < 1500 &&
      /too many requests|rate limit exceeded|(error|status|http)[ :]*429\b/i.test(document.title + "\n" + text.slice(0, 300));
    return JSON.stringify({
      url: location.href, title: document.title, captcha, turned_away, items: lines, more, next,
      text: text.slice(offset, offset + TEXT_MAX), offset, total: text.length,
    });
  }

  // Of elements with the same words, those a click could go to. The same link twice, as picture and title, is one.
  const alike = (name) => {
    const all = [...store.seen.values()].filter((s) => s.name === name && s.e.isConnected && s.e.getBoundingClientRect().width >= 2);
    return all.length > 1 && all[0].e.href && all.every((s) => s.e.href === all[0].e.href) ? [all[0]] : all;
  };
  if (op === "take") return JSON.stringify({ rows: lists.take(id) });
  if (op === "learn") return JSON.stringify({ rule: lists.learn(id) });
  if (id && id.by) {
    const e = lists.pick(id);
    if (!e || !store.ids.has(e)) return JSON.stringify({ error: "gone" });
    id = store.ids.get(e);
  } else if (typeof id === "object") {
    let all = alike(id.label);
    if (id.near) all = all.filter((s) => around(s.e) === id.near);
    if (all.length !== 1) return JSON.stringify({ error: all.length ? "several" : "gone" });
    id = store.ids.get(all[0].e);
  }
  const { e, name } = store.seen.get(id) || {};
  if (!e || !e.isConnected) return JSON.stringify({ error: "gone" });
  // Sites reuse a button for something else, so its words must still be the ones the agent read.
  if (op === "locate" && (label(e) || hint(e)) !== name) return JSON.stringify({ error: "changed" });
  if (op === "select") {
    e.focus();
    if (e.select) e.select();
    return JSON.stringify({});
  }
  e.scrollIntoView({ block: "center", inline: "center" });
  const r = e.getBoundingClientRect();
  const x = r.left + Math.min(r.width / 2, 200), y = r.top + r.height / 2;
  // Otherwise the click would land on something other than what was checked or approved.
  const hit = document.elementFromPoint(x, y);
  const owner = hit && hit.closest("label");
  if (!hit || !(e.contains(hit) || hit.contains(e) || (owner && owner.control === e))) {
    return JSON.stringify({ error: "covered" });
  }
  // Read through the prototype: a field named "method" would hide the form's own.
  const method = e.form && (e.hasAttribute("formmethod") ? e.formMethod :
    Object.getOwnPropertyDescriptor(HTMLFormElement.prototype, "method").get.call(e.form));
  const searchForm = e.form && (e.form.getAttribute("role") === "search" || !!e.form.querySelector("[name=q],[type=search]"));
  return JSON.stringify({
    x, y, id, ranks: lists.ranks(e), near: alike(name).length > 1 ? around(e) : null, label: label(e) || name, unnamed: !label(e), link: e.tagName === "A", secret: secret(e),
    editable: e.tagName === "TEXTAREA" || (e.tagName === "INPUT" &&
      /^(text|search|email|url|tel|number|date|time|month|week|datetime-local|password)$/.test(e.type)),
    // Searching changes nothing, so it needs no approval, whichever method the site uses.
    posts: method === "post" && /^(submit|image)$/.test(e.type) && !searchForm, enter_sends: !isSearch(e),
  });
}
