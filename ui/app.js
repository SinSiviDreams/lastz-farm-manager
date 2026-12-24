const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

let farms = [];
let picked = null;

/** el("td", {class: "n"}, "text", child...): text is always set as text, never as HTML, because names come from the game. */
function el(tag, props = {}, ...children) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(props)) {
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (v === true) e.setAttribute(k, "");
    else if (v !== false && v != null) e.setAttribute(k, v);
  }
  e.append(...children.filter((c) => c != null));
  return e;
}

const short = new Intl.NumberFormat("en", { notation: "compact", maximumFractionDigits: 1 });
const num = (n) => (n == null ? "–" : short.format(n));
const plural = (n, word) => `${n} ${word}${n === 1 ? "" : "s"}`;

function span(ms) {
  const m = Math.max(0, Math.round(ms / 60000));
  if (m < 60) return `${m} min`;
  if (m < 48 * 60) return `${Math.round(m / 60)} h`;
  return `${Math.round(m / 1440)} days`;
}
const ago = (t) => (Date.now() - t < 60000 ? "just now" : `${span(Date.now() - t)} ago`);
const busy = (f) => f.job && (f.job.kind === "waiting" || f.job.kind === "running");
const wasteOf = (f, level) => f.advice.filter((a) => a.level === level).length;

async function act(promise) {
  try {
    const r = await promise;
    $("error").hidden = true;
    return r;
  } catch (e) {
    $("error").textContent = String(e);
    $("error").hidden = false;
  }
}

async function load() {
  const r = await act(invoke("farms"));
  if (!r) return;
  farms = r;
  if (picked == null) picked = farms.find((f) => f.selected)?.index ?? null;
  drawList();
  await drawDetail();
}

function status(f) {
  if (f.job?.kind === "waiting") return "Waiting its turn";
  if (f.job?.kind === "running") return `${f.job.text}…`;
  if (f.job?.kind === "inuse") return el("span", { class: "today" }, "Being played");
  if (f.job?.kind === "failed") return el("span", { class: "waste" }, "Check failed");
  return f.state ? ago(f.state.captured_at) : "Never checked";
}

function drawList() {
  const mine = farms.filter((f) => f.selected).sort((a, b) => wasteOf(b, "waste") - wasteOf(a, "waste") || a.index - b.index);
  const read = mine.filter((f) => f.state);
  $("summary").textContent = mine.length
    ? `${read.length} of ${mine.length} checked. ${plural(read.reduce((n, f) => n + wasteOf(f, "waste"), 0), "thing")} standing still.`
    : "Choose which emulators are farms.";
  const ready = mine.filter((f) => f.rooted && !busy(f));
  $("refresh-all").disabled = !ready.length;

  const row = (f) => {
    const s = f.state, w = wasteOf(f, "waste"), t = wasteOf(f, "today");
    const pick = () => { picked = f.index; drawList(); drawDetail(); };
    return el("tr", { "aria-selected": String(f.index === picked), tabindex: 0, onclick: pick, onkeydown: (e) => e.key === "Enter" && pick() },
      el("td", {}, el("strong", {}, f.vm), s ? el("div", { class: "dim" }, [s.alliance && `[${s.alliance}]`, s.name].filter(Boolean).join(" ")) : null),
      el("td", {}, w ? el("span", { class: "waste" }, `${w} idle`) : null, w && t ? ", " : null, t ? el("span", { class: "today" }, `${t} today`) : null, s && !w && !t ? "All busy" : null),
      el("td", { class: "n" }, num(s?.hq_level)), el("td", { class: "n" }, num(s?.power)),
      el("td", { class: "n" }, num(s?.resources.zent)), el("td", { class: "n" }, num(s?.resources.wood)), el("td", { class: "n" }, num(s?.resources.electricity)),
      el("td", {}, status(f)));
  };
  const head = [["Farm"], ["To do"], ["HQ", 1], ["Power", 1], ["Zent", 1], ["Wood", 1], ["Electricity", 1], ["Checked"]];
  const others = farms.filter((f) => !f.selected);
  $("list").replaceChildren(
    mine.length
      ? el("table", {}, el("thead", {}, el("tr", {}, ...head.map(([h, n]) => el("th", { class: n && "n" }, h)))), el("tbody", {}, ...mine.map(row)))
      : el("p", { class: "empty" }, "No farms yet. Add one below."),
    ...(others.length ? [el("div", { class: "group" }, "Other emulators")] : []),
    ...others.map((f) => el("div", { class: "other" }, el("span", {}, f.vm, f.rooted ? null : el("span", { class: "dim" }, "  root is off")),
      el("button", { onclick: () => choose(f.index, true) }, "Add"))));
}

async function choose(index, on) {
  const s = await act(invoke("settings"));
  if (!s) return;
  s.farms = on ? [...new Set([...s.farms, index])] : s.farms.filter((i) => i !== index);
  picked = on ? index : null;
  await act(invoke("save_settings", { settings: s }));
}

let drawing = 0;
async function drawDetail() {
  const turn = ++drawing;
  const f = farms.find((x) => x.index === picked);
  if (!f) return $("detail").replaceChildren(el("p", { class: "dim" }, "Select a farm to see what it needs."));
  const s = f.state;
  const past = s ? await act(invoke("history", { index: f.index, from: Date.now() - 7 * 86400000 })) : null;
  if (turn !== drawing) return; // a newer selection is already being drawn

  const parts = [el("h2", {}, f.vm)];
  if (s) parts.push(el("p", { class: "dim" }, `State ${s.server ?? "?"}, checked ${ago(s.captured_at)}`));
  if (f.job?.kind === "failed") parts.push(el("p", { class: "waste" }, f.job.text));
  if (f.job?.kind === "inuse") parts.push(el("p", { class: "today" }, f.job.text));
  if (!f.rooted) parts.push(el("p", { class: "today" }, "Root is off, so this farm can't be read. In LDPlayer, turn on Settings > Other settings > Root permission, then restart it."));
  const check = (takeover) => () => invoke("refresh", { farms: [f.index], takeover });
  parts.push(el("div", { class: "actions" },
    busy(f) ? el("button", { onclick: () => invoke("cancel", { index: f.index }) }, "Stop")
      : f.job?.kind === "inuse" ? el("button", { onclick: check(true) }, "Restart the game and check")
      : el("button", { class: "primary", disabled: !f.rooted, onclick: check(false) }, "Check now"),
    f.selected && !busy(f) ? el("button", { onclick: () => choose(f.index, false) }, "Remove") : null));
  if (s) {
    for (const [level, title] of [["waste", "Standing still"], ["today", "Available"], ["note", "Good to know"]]) {
      const list = f.advice.filter((a) => a.level === level);
      if (list.length) parts.push(el("h3", {}, title), el("ul", {}, ...list.map((a) =>
        el("li", {}, a.text, a.since ? el("small", {}, `For ${span(Date.now() - a.since)}`) : null))));
    }
    const change = (k) => {
      const first = past?.find((p) => p[k] != null);
      const now = past?.at(-1)?.[k];
      if (!first || now == null || past.length < 2) return "";
      const d = now - first[k];
      return `  (${d < 0 ? "−" : "+"}${num(Math.abs(d))} in ${span(Date.now() - first.at)})`;
    };
    const facts = [["Power", num(s.power) + change("power")], ["Zent", num(s.resources.zent) + change("zent")], ["Wood", num(s.resources.wood) + change("wood")],
      ["Electricity", num(s.resources.electricity) + change("electricity")], ["Steel", num(s.resources.steel)], ["Diamonds", num(s.diamonds)], ["Fuel", num(s.fuel)], ["VIP", num(s.vip_level)],
      ["Shield", s.shield_until == null ? "–" : s.shield_until > Date.now() ? `${span(s.shield_until - Date.now())} left` : "None"]];
    parts.push(el("h3", {}, "Account"), el("dl", {}, ...facts.flatMap(([k, v]) => [el("dt", {}, k), el("dd", {}, v)])));
  }
  $("detail").replaceChildren(...parts);
}

$("refresh-all").onclick = () => invoke("refresh", { farms: farms.filter((f) => f.selected && f.rooted && !busy(f)).map((f) => f.index), takeover: false });

$("open-settings").onclick = async () => {
  const s = await act(invoke("settings"));
  if (!s) return;
  const form = $("settings").querySelector("form");
  for (const i of form.elements) if (i.name) i.value = s[i.name];
  $("settings").onclose = async () => {
    if ($("settings").returnValue !== "save") return;
    const now = await act(invoke("settings")); // farms may have changed meanwhile
    for (const i of form.elements) if (i.name) now[i.name] = i.type === "number" ? Number(i.value) : i.value;
    await act(invoke("save_settings", { settings: now }));
  };
  $("settings").returnValue = "";
  $("settings").showModal();
};

listen("changed", load);
setInterval(load, 60000); // times and "ready" states move on by themselves
load();
