// What the app may do by itself: the profile page, a farm's own settings, and the log of what was done.

const MODES = { watch: "Only watch", rehearse: "Rehearse: open the screens, press nothing", act: "Do it" };
const RESOURCES = { zent: "Zent", food: "Food", wood: "Wood", electricity: "Electricity", steel: "Steel" };
let catalog = null;
let shown = 0; // which profile the page shows

const select = (props, options, value) => {
  const s = el("select", props, ...options.map(([v, t]) => el("option", { value: v }, t)));
  s.value = value;
  return s;
};
const copy = (x) => JSON.parse(JSON.stringify(x));

/** Fields for tasks and limits. With `farm`, each line can be switched between the profile's setting and the farm's own. */
function editor(profile, farm) {
  const tasks = [], limits = [];
  const ownBox = (has, apply) => {
    if (!farm) return null;
    const box = el("input", { type: "checkbox" });
    box.checked = has;
    box.onchange = () => apply(box.checked);
    return { box, label: el("label", { class: "own" }, box, "Own setting") };
  };

  const taskCard = (info) => {
    const usual = profile.tasks[info.task] ?? info.usual;
    const own = farm?.tasks[info.task];
    const o = own ?? usual;
    const on = el("input", { type: "checkbox", class: "on" });
    const num = (value, max) => { const i = el("input", { type: "number", min: 0, max, required: true }); i.value = value; return i; };
    const words = (value) => { const i = el("input", { class: "words" }); i.value = value; return i; };
    const every = num(o.every_mins, 10080), day = num(o.per_day, 999), prio = num(o.priority, 10);
    const from = el("input", { type: "time", required: true }), to = el("input", { type: "time", required: true });
    const mine = info.choices.map((c) => {
      const v = o.own[c.key] ?? c.usual;
      const input = c.values.length ? select({}, c.values, v) : c.usual === "" ? words(v) : num(v, 1e12);
      return [c, input];
    });
    const fill = (x) => {
      on.checked = x.on; every.value = x.every_mins; day.value = x.per_day; prio.value = x.priority; from.value = x.from; to.value = x.to;
      for (const [c, i] of mine) i.value = x.own[c.key] ?? c.usual;
    };
    fill(o);
    const all = [on, every, day, prio, from, to, ...mine.map(([, i]) => i)];
    const lock = (off) => all.forEach((i) => (i.disabled = off));
    const own_ = ownBox(!!own, (yes) => { lock(!yes); if (!yes) fill(usual); });
    if (farm) lock(!own);
    tasks.push([info.task, () => (!farm || own_.box.checked) && {
      on: on.checked, every_mins: Number(every.value), per_day: Number(day.value), priority: Number(prio.value), from: from.value, to: to.value,
      own: Object.fromEntries(mine.map(([c, i]) => [c.key, i.value])),
    }]);
    const line = (text, input, after) => el("label", {}, text, input, after ?? null);
    return el("div", { class: "task" },
      el("div", { class: "head" }, el("label", {}, on, info.title), own_?.label ?? null),
      el("small", {}, info.about),
      mine.length ? el("div", { class: "fields" }, ...mine.map(([c, i]) => line(c.label, i))) : null,
      el("div", { class: "fields" }, line("Every", every, "min (0 = each check)"), line("Game time", from, null), line("to", to), line("At most", day, "a day (0 = no limit)"), line("Priority", prio)));
  };

  const limitLine = (key, title) => {
    const none = { keep: 0, per_day: null };
    const usual = profile.limits[key] ?? none, own = farm?.limits[key];
    const keep = el("input", { type: "number", min: 0, class: "amount", required: true }), day = el("input", { type: "number", min: 0, class: "amount", placeholder: "no limit" });
    const fill = (l) => { keep.value = l.keep; day.value = l.per_day ?? ""; };
    fill(own ?? usual);
    const lock = (off) => [keep, day].forEach((i) => (i.disabled = off));
    const own_ = ownBox(!!own, (yes) => { lock(!yes); if (!yes) fill(usual); });
    if (farm) lock(!own);
    limits.push([key, () => (!farm || own_.box.checked) && { keep: Number(keep.value), per_day: day.value === "" ? null : Number(day.value) }]);
    return el("div", { class: "task" }, el("div", { class: "head" }, el("strong", {}, title), own_?.label ?? null),
      el("div", { class: "fields" }, el("label", {}, "Always keep", keep), el("label", {}, "Spend at most", day, "a day")));
  };

  const read = (list) => Object.fromEntries(list.map(([k, get]) => [k, get()]).filter(([, v]) => v));
  return {
    parts: [el("h3", {}, "Tasks"), ...catalog.map(taskCard), el("h3", {}, "Resources"), ...Object.entries(RESOURCES).map(([k, t]) => limitLine(k, t))],
    tasks: () => read(tasks),
    limits: () => read(limits),
  };
}

async function drawProfiles() {
  const s = await act(invoke("settings"));
  catalog ??= await act(invoke("tasks"));
  if (!s || !catalog) return;
  shown = Math.min(shown, s.profiles.length - 1);
  const p = s.profiles[shown], fixed = p.name === "Watch only";
  $("profile-pick").replaceChildren(...s.profiles.map((x, i) => el("option", { value: i }, x.name)));
  $("profile-pick").value = shown;
  $("profile-pick").onchange = (e) => { shown = Number(e.target.value); drawProfiles(); };
  const save = async (now) => { await invoke("save_settings", { settings: now }); await drawProfiles(); };
  const fresh = () => invoke("settings");
  $("profile-copy").onclick = () => act((async () => {
    const now = await fresh();
    let name = `${p.name} (copy)`;
    for (let n = 2; now.profiles.some((x) => x.name === name); n++) name = `${p.name} (copy ${n})`;
    now.profiles.push({ ...copy(p), name, mode: "rehearse" });
    shown = now.profiles.length - 1;
    await save(now);
  })());
  const users = farms.filter((f) => s.farm_options[f.index]?.profile === p.name).map((f) => f.vm);
  $("profile-delete").disabled = fixed || users.length > 0;
  $("profile-delete").title = users.length ? `Used by ${users.join(", ")}` : "";
  $("profile-delete").onclick = () => act((async () => {
    const now = await fresh();
    now.profiles = now.profiles.filter((x) => x.name !== p.name);
    await save(now);
  })());

  const form = $("profile-form");
  if (fixed) return form.replaceChildren(el("p", { class: "empty" }, "Farms with this profile are read and never touched."));
  const name = el("input", { required: true, maxlength: 40 }), mode = select({}, Object.entries(MODES), p.mode), error = el("p", { class: "formerror", role: "alert" });
  name.value = p.name;
  const ed = editor(p);
  form.replaceChildren(el("div", { class: "editor" },
    el("div", { class: "top" }, el("label", {}, "Name", name), el("label", {}, "What the app may do", mode)),
    el("p", { class: "dim" }, users.length ? `Used by ${users.join(", ")}.` : "No farm uses this profile yet. Choose it on the farm's page."), ...ed.parts),
    error, el("div", { class: "actions" }, el("button", { class: "primary" }, "Save profile")));
  form.onsubmit = async (e) => {
    e.preventDefault();
    try {
      const now = await fresh(), at = now.profiles.findIndex((x) => x.name === p.name);
      if (now.profiles.some((x, i) => i !== at && x.name === name.value.trim())) throw "There already is a profile with this name.";
      now.profiles[at] = { name: name.value.trim(), mode: mode.value, tasks: ed.tasks(), limits: ed.limits() };
      for (const f of Object.values(now.farm_options)) if (f.profile === p.name) f.profile = name.value.trim();
      await save(now);
    } catch (x) { error.textContent = String(x); }
  };
}

async function changeFarm(index, change) {
  const now = await invoke("settings");
  const f = (now.farm_options[index] ??= { profile: "Watch only", mode: null, tasks: {}, limits: {} });
  change(f, now);
  await invoke("save_settings", { settings: now });
}

async function editFarm(f) {
  const s = await act(invoke("settings"));
  const own = s?.farm_options[f.index], profile = s?.profiles.find((p) => p.name === own?.profile);
  if (!profile) return;
  const dialog = $("farm-options"), form = dialog.querySelector("form"), error = dialog.querySelector(".formerror"), ed = editor(profile, own);
  dialog.querySelector("h2").textContent = `${f.vm}: ${profile.name}`;
  dialog.querySelector(".editor").replaceChildren(...ed.parts);
  error.textContent = "";
  form.onsubmit = async (e) => {
    if (e.submitter?.value !== "save") return;
    e.preventDefault();
    try {
      await changeFarm(f.index, (o) => { o.tasks = ed.tasks(); o.limits = ed.limits(); });
      dialog.close();
    } catch (x) { error.textContent = String(x); }
  };
  dialog.showModal();
}

const OUTCOMES = { done: ["done", "Done"], ready: ["today", "Rehearsed"], nothing: ["dim", "Nothing to do"], failed: ["waste", "Failed"] };

/** The part of a farm's page about what the app does there. */
async function actionParts(f) {
  if (!f.selected) return [];
  catalog ??= await act(invoke("tasks"));
  const [s, log] = await Promise.all([act(invoke("settings")), act(invoke("actions", { index: f.index }))]);
  if (!s || !catalog || !log) return [];
  const own = s.farm_options[f.index] ?? { profile: "Watch only", mode: null, tasks: {}, limits: {} };
  const profile = s.profiles.find((p) => p.name === (own.profile || "Watch only")), watching = !profile || profile.name === "Watch only";
  const pick = select({ "aria-label": "Profile", onchange: (e) => act(changeFarm(f.index, (o) => (o.profile = e.target.value))) }, s.profiles.map((p) => [p.name, p.name]), profile?.name);
  const mode = select({ "aria-label": "What the app may do", onchange: (e) => act(changeFarm(f.index, (o) => (o.mode = e.target.value || null))) },
    [["", `As the profile: ${{ watch: "only watch", rehearse: "rehearse", act: "do it" }[profile?.mode] ?? ""}`], ["watch", "Only watch"], ["rehearse", "Rehearse"], ["act", "Do it"]], own.mode ?? "");
  const differs = Object.keys(own.tasks).length + Object.keys(own.limits).length;
  const title = (k) => catalog.find((t) => t.task === k)?.title ?? k;
  return [el("h3", {}, "What the app does here"),
    el("div", { class: "pick" }, pick, watching ? null : mode, watching ? null : el("button", { onclick: () => editFarm(f) }, differs ? `Own settings (${differs})` : "Own settings")),
    ...(log.length ? [el("h3", {}, "Done so far"), el("ul", { class: "log" }, ...log.map((a) => {
      const [css, word] = OUTCOMES[a.outcome];
      const spent = Object.entries(a.spent).filter(([, n]) => n > 0).map(([k, n]) => `${short.format(n)} ${RESOURCES[k]}`).join(", ");
      return el("li", {}, el("span", { class: css }, word), ` ${title(a.task)}`, a.outcome === "nothing" ? null : el("small", {}, a.text), spent ? el("small", {}, `Spent ${spent}`) : null, el("time", {}, ago(a.at)));
    }))] : [])];
}
