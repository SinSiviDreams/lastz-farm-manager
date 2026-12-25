// Trends page: one small chart per measure, because their scales differ too much to share an axis.

const MEASURES = [["power", "Power"], ["zent", "Zent"], ["food", "Food"], ["wood", "Wood"], ["electricity", "Electricity"], ["steel", "Steel"], ["speed_up_hours", "Speed-ups, hours"], ["hq_level", "HQ level"]];

function svg(tag, props = {}, ...children) {
  const e = document.createElementNS("http://www.w3.org/2000/svg", tag);
  for (const [k, v] of Object.entries(props)) e.setAttribute(k, v);
  e.append(...children);
  return e;
}

/** Sum over farms at every reading. Starts when all of them have been read once, or a new farm would look like growth. */
function fleet(histories) {
  const all = histories.filter((h) => h.length);
  if (!all.length) return [];
  const start = Math.max(...all.map((h) => h[0].at));
  const times = [...new Set(all.flatMap((h) => h.map((p) => p.at)))].filter((t) => t >= start).sort((a, b) => a - b);
  return times.map((at) => {
    const now = all.map((h) => h.findLast((p) => p.at <= at));
    const sum = (k) => (now.some((p) => p[k] == null) ? null : now.reduce((n, p) => n + p[k], 0));
    return Object.fromEntries([["at", at], ...MEASURES.map(([k]) => [k, sum(k)])]);
  });
}

/** Round steps for an axis from `lo` to `hi`. */
function ticks(lo, hi, whole) {
  if (lo === hi) { const pad = whole ? 1 : Math.max(1, Math.abs(hi) * 0.05); lo = Math.max(0, lo - pad); hi += pad; }
  const raw = (hi - lo) / 3, mag = 10 ** Math.floor(Math.log10(raw));
  let step = [1, 2, 2.5, 5, 10].map((m) => m * mag).find((s) => s >= raw);
  if (whole) step = Math.max(1, Math.ceil(step));
  const out = [];
  for (let t = Math.floor(lo / step) * step; ; t += step) { out.push(t); if (t >= hi) return out; }
}

function chart(title, points, key) {
  const W = 420, H = 170, L = 46, R = 14, T = 10, B = 22;
  const pts = points.filter((p) => p[key] != null);
  const card = el("div", { class: "chart" }, el("h3", {}, title));
  if (!pts.length) { card.append(el("p", { class: "dim" }, "Not known.")); return card; }
  const whole = key === "hq_level", fmt = (n) => (whole ? String(n) : num(n));
  const first = pts[0], last = pts.at(-1), d = last[key] - first[key];
  card.append(el("div", { class: "big" }, fmt(last[key]), pts.length > 1 ? el("small", {}, d ? `${d < 0 ? "−" : "+"}${fmt(Math.abs(d))} in ${span(last.at - first.at)}` : "no change") : null));
  const ys = ticks(Math.min(...pts.map((p) => p[key])), Math.max(...pts.map((p) => p[key])), whole);
  const day = 86400000, wide = Math.max(last.at - first.at, 1);
  const x = (t) => (pts.length === 1 ? (L + W - R) / 2 : L + ((t - first.at) / wide) * (W - L - R));
  const y = (v) => T + (1 - (v - ys[0]) / (ys.at(-1) - ys[0])) * (H - T - B);
  const s = svg("svg", { viewBox: `0 0 ${W} ${H}`, role: "img", tabindex: 0, "aria-label": `${title}: ${fmt(first[key])} to ${fmt(last[key])}. Arrow keys step through the readings.` });
  for (const t of ys) s.append(svg("line", { class: "grid", x1: L, x2: W - R, y1: y(t), y2: y(t) }), svg("text", { x: L - 6, y: y(t) + 4, "text-anchor": "end" }, fmt(Math.round(t * 100) / 100)));
  const label = (t) => new Date(t).toLocaleString([], wide < 2 * day ? { hour: "2-digit", minute: "2-digit" } : { day: "numeric", month: "short" });
  s.append(svg("text", { x: x(first.at), y: H - 5, "text-anchor": pts.length === 1 ? "middle" : "start" }, label(first.at)));
  if (pts.length > 1) s.append(svg("text", { x: W - R, y: H - 5, "text-anchor": "end" }, label(last.at)));
  // A level holds until it changes, so it is drawn as steps; the others are joined up.
  const path = pts.map((p, i) => (i === 0 ? `M${x(p.at)},${y(p[key])}` : whole ? `H${x(p.at)}V${y(p[key])}` : `L${x(p.at)},${y(p[key])}`)).join("");
  const cross = svg("line", { class: "cross", y1: T, y2: H - B, visibility: "hidden" });
  const dot = svg("circle", { class: "dot", r: 5, cx: x(last.at), cy: y(last[key]) });
  s.append(cross, svg("path", { class: "line", d: path }), dot);

  const tip = el("div", { class: "tip", hidden: true });
  let at = pts.length - 1;
  const point = (i) => {
    at = Math.min(Math.max(i, 0), pts.length - 1);
    const p = pts[at], px = x(p.at);
    for (const k of ["x1", "x2"]) cross.setAttribute(k, px);
    cross.setAttribute("visibility", "visible");
    dot.setAttribute("cx", px); dot.setAttribute("cy", y(p[key]));
    tip.replaceChildren(el("strong", {}, p[key].toLocaleString("en")), new Date(p.at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" }));
    tip.hidden = false;
    const box = s.getBoundingClientRect(), left = 16 + (px / W) * box.width;
    tip.style.top = `${s.offsetTop ?? 60}px`;
    tip.style.left = `${Math.min(Math.max(8, left - tip.offsetWidth / 2), card.clientWidth - tip.offsetWidth - 8)}px`;
  };
  const leave = () => { tip.hidden = true; cross.setAttribute("visibility", "hidden"); dot.setAttribute("cx", x(last.at)); dot.setAttribute("cy", y(last[key])); };
  s.onpointermove = (e) => {
    const box = s.getBoundingClientRect(), px = ((e.clientX - box.left) / box.width) * W;
    point(pts.reduce((best, p, i) => (Math.abs(x(p.at) - px) < Math.abs(x(pts[best].at) - px) ? i : best), 0));
  };
  s.onpointerleave = leave;
  s.onfocus = () => point(pts.length - 1);
  s.onblur = leave;
  s.onkeydown = (e) => { const step = { ArrowLeft: -1, ArrowRight: 1 }[e.key]; if (step) { e.preventDefault(); point(at + step); } };
  card.append(s, tip);
  return card;
}

let trendTurn = 0, trendsAsTable = false;
async function drawTrends() {
  const turn = ++trendTurn;
  const mine = farms.filter((f) => f.selected && f.state);
  const pick = $("trend-farm"), chosen = pick.value;
  pick.replaceChildren(el("option", { value: "" }, "All farms together"), ...mine.map((f) => el("option", { value: f.index }, f.vm)));
  pick.value = mine.some((f) => String(f.index) === chosen) ? chosen : "";
  const days = Number($("trend-range").value), from = days ? Date.now() - days * 86400000 : 0;
  const which = pick.value ? mine.filter((f) => String(f.index) === pick.value) : mine;
  $("charts").style.opacity = 0.5;
  const got = await act(Promise.all(which.map((f) => invoke("history", { index: f.index, from }))));
  if (turn !== trendTurn) return;
  $("charts").style.opacity = 1;
  if (!got) return;
  const one = !!pick.value, points = one ? got[0] : fleet(got);
  const measures = MEASURES.filter(([k]) => one || k !== "hq_level"); // adding up levels means nothing
  $("trend-note").textContent = !points.length ? "No readings in this period."
    : one ? "" : `Total of ${plural(got.filter((h) => h.length).length, "farm")}, from the first moment all of them had been read.`;
  $("charts").replaceChildren(...(!points.length ? [] : !trendsAsTable ? measures.map(([k, t]) => chart(t, points, k)) : [
    el("table", {}, el("thead", {}, el("tr", {}, el("th", {}, "Time"), ...measures.map(([, t]) => el("th", { class: "n" }, t)))),
      el("tbody", {}, ...points.toReversed().map((p) => el("tr", {}, el("td", {}, new Date(p.at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })),
        ...measures.map(([k]) => el("td", { class: "n" }, p[k] == null ? "–" : p[k].toLocaleString("en")))))))]));
}
$("trend-range").onchange = $("trend-farm").onchange = drawTrends;
$("trend-table").onclick = (e) => { trendsAsTable = !trendsAsTable; e.target.textContent = trendsAsTable ? "Show as charts" : "Show as table"; drawTrends(); };
