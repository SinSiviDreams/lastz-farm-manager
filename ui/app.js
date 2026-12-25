const { invoke } = window.__TAURI__.core;
const { listen } = window.__TAURI__.event;
const $ = (id) => document.getElementById(id);

let farms = [];
let picked = null;
let view = { paused: false, scheduled: false };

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
const long = (min) => (min < 60 ? `${min} min` : min < 2880 ? `${Math.floor(min / 60)} h` : `${Math.floor(min / 1440)} d ${Math.floor((min % 1440) / 60)} h`);
const ago = (t) => (Date.now() - t < 60000 ? "just now" : `${span(Date.now() - t)} ago`);
const busy = (f) => f.job && (f.job.kind === "waiting" || f.job.kind === "running");
const wasteOf = (f, level) => f.advice.filter((a) => a.level === level).length;

async function act(promise) {
  try {
    const r = await promise;
    $("error").hidden = true;
    return r;
  } catch (e) {
    showError(String(e));
  }
}

function showError(text) {
  $("error").textContent = text;
  $("error").hidden = false;
}

async function load() {
  const r = await act(invoke("overview"));
  if (!r) return;
  farms = r.farms;
  view = r;
  if (r.alert_error) showError(`The last alert could not be sent. ${r.alert_error}`);
  $("pause").hidden = !r.scheduled && !r.paused;
  $("pause").textContent = r.paused ? "Resume" : "Pause";
  if (picked == null) picked = farms.find((f) => f.selected)?.index ?? null;
  drawList();
  if (!$("trends").hidden && !$("trends").querySelector(".tip:not([hidden])")) drawTrends(); // not under the pointer
  if (!$("events").hidden) drawEvents();
  if (!$("harvest").hidden) drawHarvest();
  await drawDetail();
}

function status(f) {
  if (f.job?.kind === "waiting") return "Waiting its turn";
  if (f.job?.kind === "running") return `${f.job.text}…`;
  if (f.job?.kind === "inuse") return el("span", { class: "today" }, "Being played");
  if (f.job?.kind === "maintenance") return el("span", { class: "today" }, "Maintenance");
  if (f.job?.kind === "failed") return el("span", { class: "waste" }, "Check failed");
  if (f.stopped) return el("span", { class: "waste" }, "Actions stopped");
  if (f.last_error) return el("span", { class: "waste" }, "Last check failed");
  return f.state ? ago(f.state.captured_at) : "Never checked";
}

function nextRound(mine) {
  if (view.paused) return " Paused: nothing runs by itself.";
  const next = Math.min(...mine.map((f) => f.next_check ?? Infinity));
  if (next === Infinity) return "";
  return next <= Date.now() ? " Next check: now." : ` Next check at ${clock(next)}.`;
}
const clock = (t) => new Date(t).toLocaleString([], Date.now() + 20 * 3600000 > t ? { hour: "2-digit", minute: "2-digit" } : { weekday: "short", hour: "2-digit", minute: "2-digit" });

function drawList() {
  const mine = farms.filter((f) => f.selected).sort((a, b) => wasteOf(b, "waste") - wasteOf(a, "waste") || a.index - b.index);
  const read = mine.filter((f) => f.state);
  $("summary").textContent = mine.length
    ? `${read.length} of ${mine.length} checked. ${plural(read.reduce((n, f) => n + wasteOf(f, "waste"), 0), "thing")} standing still.${nextRound(mine)}`
    : "Choose which emulators are farms.";
  const ready = mine.filter((f) => !busy(f));
  $("refresh-all").disabled = !ready.length;

  const row = (f) => {
    const s = f.state, w = wasteOf(f, "waste"), t = wasteOf(f, "today");
    const pick = () => { picked = f.index; drawList(); drawDetail(); };
    return el("tr", { "aria-selected": String(f.index === picked), tabindex: 0, onclick: pick, onkeydown: (e) => e.key === "Enter" && pick() },
      el("td", {}, el("strong", {}, f.vm), s ? el("div", { class: "dim" }, [s.alliance && `[${s.alliance}]`, s.name].filter(Boolean).join(" ")) : null),
      el("td", {}, w ? el("span", { class: "waste" }, `${w} idle`) : null, w && t ? ", " : null, t ? el("span", { class: "today" }, `${t} today`) : null, s && !w && !t ? "All busy" : null),
      el("td", { class: "n" }, num(s?.hq_level)), el("td", { class: "n" }, num(s?.power)),
      el("td", { class: "n" }, num(s?.resources.zent)), el("td", { class: "n" }, num(s?.resources.food)), el("td", { class: "n" }, num(s?.resources.wood)), el("td", { class: "n" }, num(s?.resources.electricity)),
      el("td", {}, status(f)));
  };
  const head = [["Farm"], ["To do"], ["HQ", 1], ["Power", 1], ["Zent", 1], ["Food", 1], ["Wood", 1], ["Electr.", 1], ["Checked"]];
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

/** What the headquarters level the farm is to reach still takes. */
function growthParts(g) {
  const title = el("h3", {}, `Plan: headquarters ${g.goal}`);
  if (!g.upgrades) return [title, el("p", {}, "Reached.")];
  const facts = [["Upgrades left", String(g.upgrades)], ["Now", g.next.join(", ") || "Waiting for upgrades under way"],
    ["Building time", `${g.days < 1 ? "Less than a day" : `${Math.ceil(g.days)} days`} with all builders busy, so ${new Date(Date.now() + g.days * 86400000).toLocaleDateString([], { day: "numeric", month: "long", year: "numeric" })} at the earliest`],
    ...g.need.map(([what, all, missing]) => [what[0].toUpperCase() + what.slice(1), missing ? `${num(missing)} of ${num(all)} missing` : `${num(all)}, all there`])];
  if (g.missing.length) facts.push(["Place by hand first", g.missing.join(", ")]);
  return [title, el("dl", {}, ...facts.flatMap(([k, v]) => [el("dt", {}, k), el("dd", {}, v)]))];
}

let drawing = 0;
async function drawDetail() {
  const turn = ++drawing;
  const f = farms.find((x) => x.index === picked);
  if (!f) return $("detail").replaceChildren(el("p", { class: "dim" }, "Select a farm to see what it needs."));
  const s = f.state;
  const past = s ? await act(invoke("history", { index: f.index, from: Date.now() - 7 * 86400000 })) : null;
  const doing = await actionParts(f);
  if (turn !== drawing) return; // a newer selection is already being drawn

  const parts = [el("h2", {}, f.vm)];
  if (s) parts.push(el("p", { class: "dim" }, `State ${s.server ?? "?"}, checked ${ago(s.captured_at)}`));
  if (!f.job && f.last_error) parts.push(el("p", { class: "waste" }, `Last check failed: ${f.last_error}`));
  if (f.job?.kind === "failed") parts.push(el("p", { class: "waste" }, f.job.text));
  if (f.job?.kind === "maintenance") parts.push(el("p", { class: "today" }, `${f.job.text}${f.next_check ? ` Trying again at ${clock(f.next_check)}.` : ""}`));
  if (f.job?.kind === "inuse") parts.push(el("p", { class: "today" }, f.job.text));
  if (f.stopped) parts.push(el("div", { class: "stopped" }, el("p", {}, `Actions on this farm are stopped. ${f.stopped}`),
    el("button", { onclick: () => act(invoke("allow", { index: f.index })) }, "Allow actions again")));
  if (!f.rooted) parts.push(el("p", { class: "today" }, "Root is off, and the app needs it to read this farm. Checking turns it on, unless you switched that off in Settings."));
  const check = (takeover) => () => invoke("refresh", { farms: [f.index], takeover });
  parts.push(el("div", { class: "actions" },
    busy(f) ? el("button", { onclick: () => invoke("cancel", { index: f.index }) }, "Stop")
      : f.job?.kind === "inuse" ? el("button", { onclick: check(true) }, "Restart the game and check")
      : el("button", { class: "primary", onclick: check(false) }, "Check now"),
    f.selected && !busy(f) ? el("button", { onclick: () => choose(f.index, false) }, "Remove") : null));
  if (s) {
    for (const [level, title] of [["waste", "Standing still"], ["today", "Available"], ["note", "Good to know"]]) {
      const list = f.advice.filter((a) => a.level === level);
      if (list.length) parts.push(el("h3", {}, title), el("ul", {}, ...list.map((a) =>
        el("li", {}, a.text, a.since ? el("small", {}, `For ${span(Date.now() - a.since)}`) : null))));
    }
    if (f.growth) parts.push(...growthParts(f.growth));
    const change = (k) => {
      const first = past?.find((p) => p[k] != null);
      const now = past?.at(-1)?.[k];
      if (!first || now == null || past.length < 2) return "";
      const d = now - first[k];
      return `  (${d < 0 ? "−" : "+"}${num(Math.abs(d))} in ${span(Date.now() - first.at)})`;
    };
    const facts = [["Power", num(s.power) + change("power")], ["Zent", num(s.resources.zent) + change("zent")], ["Food", num(s.resources.food) + change("food")], ["Wood", num(s.resources.wood) + change("wood")],
      ["Electricity", num(s.resources.electricity) + change("electricity")], ["Steel", num(s.resources.steel)], ["Diamonds", num(s.diamonds)], ["Fuel", num(s.fuel)], ["VIP", num(s.vip_level)],
      ["Protected", num(s.protected)], ["Shield", s.shield_until == null ? "–" : s.shield_until > Date.now() ? `${span(s.shield_until - Date.now())} left` : "None"]];
    const speed = f.speed_ups.filter((x) => x.minutes);
    if (speed.length) parts.push(el("h3", {}, `Speed-ups: ${long(speed.reduce((n, x) => n + x.minutes, 0))}`), el("dl", {}, ...speed.flatMap((x) => [el("dt", {}, x.kind),
      el("dd", {}, long(x.minutes), el("small", {}, x.sizes.map(([m, n]) => `${n.toLocaleString("en")} × ${m < 60 ? `${m} min` : m < 1440 ? `${m / 60} h` : `${m / 1440} d`}`).join(", ")))])));
    parts.push(el("h3", {}, "Account"), el("dl", {}, ...facts.flatMap(([k, v]) => [el("dt", {}, k), el("dd", {}, v)])));
  }
  $("detail").replaceChildren(...parts, ...doing);
}

$("refresh-all").onclick = () => invoke("refresh", { farms: farms.filter((f) => f.selected && !busy(f)).map((f) => f.index), takeover: false });

const ALERT_KINDS = { troops: "Troop queues", builders: "Builders", labs: "Labs", marches: "Marches", donations: "Donations full", wounded: "Wounded troops",
  trucks: "Trucks left", bounties: "Bounties", radar: "Radar", shield: "Shield about to end", exposed: "No shield, much to lose", failed: "Checks that failed" };
$("alert-kinds").append(...Object.entries(ALERT_KINDS).map(([k, t]) => el("label", { class: "check" }, el("input", { type: "checkbox", value: k }), t)));

/** "schedule.on" names a field inside settings.schedule. */
const field = (s, name) => { const path = name.split("."), last = path.pop(); return [path.reduce((o, k) => o[k], s), last]; };

$("open-settings").onclick = async () => {
  const s = await act(invoke("settings"));
  if (!s) return;
  const dialog = $("settings"), form = dialog.querySelector("form"), error = form.querySelector(".formerror");
  const inputs = [...form.elements].filter((i) => i.name);
  const kinds = [...$("alert-kinds").querySelectorAll("input")];
  for (const i of inputs) {
    const [o, k] = field(s, i.name);
    if (i.type === "checkbox") i.checked = o[k]; else i.value = Array.isArray(o[k]) ? o[k].join(", ") : o[k];
  }
  for (const i of kinds) i.checked = s.alerts.kinds.includes(i.value);
  $("autostart").checked = (await act(invoke("starts_with_windows"))) ?? false;
  const reset = new Date(Date.UTC(2026, new Date().getMonth(), new Date().getDate(), 2)); // the game's midnight is 02:00 UTC
  $("reset-hint").textContent = `00:00 is the daily reset, ${reset.toLocaleTimeString([], { hour: "numeric", minute: "2-digit" })} your time.`;
  error.textContent = "";
  form.onsubmit = async (e) => {
    if (e.submitter?.value !== "save") return;
    e.preventDefault(); // stay open if something is wrong
    const now = await act(invoke("settings")); // farms may have changed meanwhile
    if (!now) return;
    for (const i of inputs) {
      const [o, k] = field(now, i.name);
      o[k] = i.type === "checkbox" ? i.checked : i.type === "number" ? Number(i.value) : Array.isArray(o[k]) ? i.value.split(",").map((x) => x.trim()).filter(Boolean) : i.value;
    }
    now.alerts.kinds = kinds.filter((i) => i.checked).map((i) => i.value);
    try {
      await invoke("save_settings", { settings: now });
      await invoke("set_starts_with_windows", { on: $("autostart").checked });
      dialog.close();
    } catch (x) {
      error.textContent = String(x);
    }
  };
  dialog.showModal();
};

$("test-alert").onclick = async (e) => {
  const error = $("settings").querySelector(".formerror");
  e.target.disabled = true;
  try { await invoke("test_alert"); error.textContent = ""; } catch (x) { error.textContent = String(x); }
  e.target.disabled = false;
};
$("pause").onclick = () => act(invoke("set_paused", { paused: !view.paused }));

function show(page) {
  for (const p of ["farms", "harvest", "events", "trends", "profiles"]) {
    $(p).hidden = p !== page;
    $(`tab-${p}`).toggleAttribute("aria-current", p === page);
  }
  if (page === "harvest") drawHarvest();
  if (page === "events") drawEvents();
  if (page === "trends") drawTrends();
  if (page === "profiles") drawProfiles();
}
$("tab-farms").onclick = () => show("farms");
$("tab-harvest").onclick = () => show("harvest");
$("tab-events").onclick = () => show("events");
$("tab-trends").onclick = () => show("trends");
$("tab-profiles").onclick = () => show("profiles");

listen("changed", load);
setInterval(load, 60000); // times and "ready" states move on by themselves
load();
