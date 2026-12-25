// Lists in a page: which one of its items a step means, and which of their fields it reads. Added to page.js.
// A rule is only ever learned if it gives back exactly what the model chose or read on this very page.
const lists = (() => {
  const squeeze = (s) => (s || "").replace(/\s+/g, " ").trim();
  const shown = (e) => { const r = e.getBoundingClientRect(); return r.width >= 2 && r.height >= 2; };
  const kind = (e) => e.localName + [...e.classList].filter((c) => !/\d{3,}/.test(c)).map((c) => "." + CSS.escape(c)).join("");
  const own = (e) => squeeze([...e.childNodes].filter((n) => n.nodeType === 3).map((n) => n.data).join(" "));

  // From the page to one place in it. Null if these words do not lead back to it.
  const address = (e) => {
    const parts = [];
    for (let at = e; at && at !== document.documentElement; at = at.parentElement) {
      if (at.id && !/\d/.test(at.id)) { parts.unshift("#" + CSS.escape(at.id)); break; }
      const same = [...at.parentElement.children].filter((c) => c.localName === at.localName);
      parts.unshift(at.localName + (same.length > 1 ? `:nth-of-type(${same.indexOf(at) + 1})` : ""));
    }
    const words = parts.join(">");
    return document.querySelector(words) === e ? words : null;
  };
  // From an item to a part of it, such as "a.title/0", the first one of its kind.
  const inside = (item, e) => e === item ? "" : `${kind(e)}/${[...item.querySelectorAll(kind(e))].indexOf(e)}`;
  const reach = (item, path) => {
    if (!path) return item;
    const cut = path.lastIndexOf("/");
    return item.querySelectorAll(path.slice(0, cut))[+path.slice(cut + 1)];
  };
  const items = (list) => [...document.querySelectorAll(list)].filter(shown);
  // Alike neighbours of `e`, and the words that select them all.
  const group = (e) => {
    const box = e.parentElement;
    if (!box || e === document.body) return null;
    const to = address(box);
    const list = to && `${to}>${kind(e)}`;
    const all = list ? items(list) : [];
    return all.length > 1 && all.includes(e) ? { list, all } : null;
  };

  // "1.099.000 ₫", "$1,099.50" and "12,5" as numbers.
  const value = (s) => {
    const last = Math.max(s.lastIndexOf("."), s.lastIndexOf(","));
    const cents = last > 0 && s.length - last - 1 !== 3 && s.split(s[last]).length === 2;
    const digits = (t) => t.replace(/\D/g, "");
    return cents ? +`${digits(s.slice(0, last))}.${digits(s.slice(last))}` : +digits(s);
  };
  // Every number of an item by its place, amounts of money apart from the rest: a size in one name must not move the price.
  const numbers = (item) => {
    const out = {};
    for (const e of [item, ...item.querySelectorAll("*")]) {
      let money = 0, other = 0;
      for (const m of own(e).matchAll(/([$€£¥₫]\s?)?(\d[\d.,]*\d|\d)(\s?(?:[$€£¥₫]|đ|vnd|usd|eur)(?![a-z]))?/gi)) {
        out[`${inside(item, e)}|${m[1] || m[3] ? "m" + money++ : "n" + other++}`] = value(m[2]);
      }
    }
    return out;
  };

  // Every simple rule by which `e` would have been the one to click.
  const ranks = (e) => {
    for (let at = e; at && at !== document.body; at = at.parentElement) {
      const found = group(at);
      if (!found || !found.all.every((i) => reach(i, inside(at, e)))) continue;
      const { list, all } = found, ix = all.indexOf(at), link = inside(at, e), out = [];
      if (ix === 0) out.push({ list, link, by: "first" });
      if (ix === all.length - 1) out.push({ list, link, by: "last" });
      const each = all.map(numbers);
      for (const [by, sign] of [["lowest", 1], ["highest", -1]]) {
        const fits = Object.keys(each[ix]).filter((k) => each.every((n) => k in n) &&
          each.every((n, i) => sign * n[k] > sign * each[ix][k] || (n[k] === each[ix][k] && i >= ix)));
        const money = fits.filter((k) => /\|m\d+$/.test(k));
        // Two numbers that fit, such as price and number of reviews, leave open which one was meant.
        const sure = money.length ? money : fits;
        if (sure.length === 1) out.push({ list, link, by, number: sure[0] });
      }
      return out;
    }
    return [];
  };
  const pick = ({ list, link, by, number }) => {
    const all = items(list);
    let ix = by === "last" ? all.length - 1 : 0;
    if (by === "lowest" || by === "highest") {
      const each = all.map((i) => numbers(i)[number]);
      // An item without the number could be the right one.
      if (each.some((n) => n === undefined)) return null;
      ix = each.indexOf(by === "lowest" ? Math.min(...each) : Math.max(...each));
    }
    return all[ix] && reach(all[ix], link);
  };

  // Shops cut long names off with "..." and keep the whole one in the title.
  const uncut = (e, s) => {
    const start = /^(.+?)\s*(\.\.\.|…)$/.exec(squeeze(s));
    return start && squeeze(e.title).startsWith(start[1]) ? squeeze(e.title) : s;
  };
  const text = (e) => uncut(e, own(e) || squeeze(e.innerText));
  const whole = (item, path) => {
    const link = path.endsWith("@href");
    const e = reach(item, link ? path.slice(0, -5) : path);
    return e ? (link ? e.href || "" : text(e)).slice(0, 300) : "";
  };
  // Without the words that stand around the value in every row, such as "costs".
  const read = (item, { at, before = "", after = "" }) => {
    const t = whole(item, at);
    const same = t.length > before.length + after.length && t.startsWith(before) && t.endsWith(after);
    return same ? t.slice(before.length, t.length - after.length).trim() : t;
  };
  const take = ({ list, fields, limit }) =>
    items(list).slice(0, limit || 200).map((i) => Object.fromEntries(Object.entries(fields).map(([k, p]) => [k, read(i, p)])));

  // Finds the items and fields behind the rows the model read, or null.
  const learn = (rows) => {
    const names = Object.keys(rows[0] || {});
    const plain = (v) => squeeze(String(v ?? ""));
    if (!names.length || !rows.every((r) => names.every((n) => plain(r[n])))) return null;
    // Links are cut off in what the model sees.
    const has = (item, path, v) => { const t = whole(item, path); return path.endsWith("@href") ? t.startsWith(v) : t.includes(v); };
    const paths = (item, v) => {
      const all = [item, ...item.querySelectorAll("*")];
      if (/^https?:/.test(v)) return all.filter((e) => e.href && e.href.startsWith(v)).map((e) => inside(item, e) + "@href");
      return all.filter((e) => text(e).includes(v)).sort((a, b) => text(a).length - text(b).length).map((e) => inside(item, e));
    };
    const fit = (list, all, chosen) => {
      const fields = {};
      for (const n of names) {
        const path = paths(chosen[0], plain(rows[0][n])).find((p) => chosen.every((item, r) => has(item, p, plain(rows[r][n]))));
        if (path === undefined) return null;
        fields[n] = { at: path };
        // One row cannot tell which of its words are always there.
        const around = chosen.map((item, r) => whole(item, path).split(plain(rows[r][n])));
        const [before, after] = around[0];
        if (rows.length > 1 && !path.endsWith("@href") && around.every((a) => a.length === 2 && a[0] === before && a[1] === after)) {
          if (before) fields[n].before = before;
          if (after) fields[n].after = after;
        }
      }
      const first = chosen.every((item, r) => item === all[r]);
      // Rows picked by some other rule: the report's writer gets the whole list to pick from again.
      return { list, fields, limit: first && rows.length < all.length ? rows.length : null, picked: !first };
    };
    if (rows.length === 1) return fit("body", [document.body], [document.body]);
    let best = null, size = Infinity;
    const seen = new Set();
    for (const e of document.body.querySelectorAll("*")) {
      if (seen.has(e)) continue;
      const found = group(e);
      if (!found) continue;
      found.all.forEach((i) => seen.add(i));
      if (found.all.length < rows.length) continue;
      const texts = found.all.map((i) => [squeeze(i.innerText),
        ...[i, ...i.querySelectorAll("[href],[title]")].flatMap((a) => [a.href || "", squeeze(a.title)])].join(" "));
      const total = texts.join("").length;
      if (total >= size) continue;
      let from = 0;
      const chosen = rows.map((r) => {
        const ix = texts.findIndex((t, i) => i >= from && names.every((n) => t.includes(plain(r[n]))));
        from = ix + 1 || Infinity;
        return found.all[ix];
      });
      const spec = chosen.every(Boolean) && fit(found.list, found.all, chosen);
      if (spec) { best = spec; size = total; }
    }
    return best;
  };
  return { ranks, pick, take, learn, uncut };
})();
