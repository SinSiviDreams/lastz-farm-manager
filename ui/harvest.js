/** Moving resources to the main account: the app shows and prepares, the user attacks. */
const LOOT = [["zent", "Zent"], ["food", "Food"], ["wood", "Wood"], ["electricity", "Electr."]];

function obstacle(r) {
  if (r.obstacle?.kind === "alliance") return el("span", { class: "waste" }, "Same alliance as the main");
  if (r.obstacle?.kind === "shield") return el("span", { class: "today" }, `Shield until ${clock(r.obstacle.until)}`);
  if (r.obstacle?.kind === "little") return el("span", { class: "dim" }, "Too little");
  return "Open to attack";
}

function harvestStep(r) {
  const f = farms.find((x) => x.index === r.index);
  const step = (name) => () => act(invoke("harvest_step", { index: r.index, step: name })).then(load);
  if (f && busy(f)) return [status(f)];
  if (f?.job?.kind === "failed" || f?.job?.kind === "inuse") return [status(f), " ", el("button", { onclick: step(r.ready ? "measure" : "prepare") }, "Try again")];
  if (r.ready) return [el("button", { class: "primary", onclick: step("measure") }, "Measure"), " ", el("button", { onclick: step("end") }, "Don't harvest")];
  return [el("button", { onclick: step("prepare"), disabled: !!r.obstacle && r.obstacle.kind !== "little" }, "Get ready")];
}

async function drawHarvest() {
  const h = await act(invoke("harvest"));
  if (!h) return;
  const cells = (l) => LOOT.map(([k]) => el("td", { class: "n" }, num(l[k])));
  const sum = (l) => LOOT.reduce((n, [k]) => n + l[k], 0);
  const row = (r) => el("tr", {},
    el("td", {}, el("strong", {}, r.vm), el("div", { class: "dim" }, `${r.alliance ? `[${r.alliance}] ` : ""}${r.name}${r.place ? `, X ${r.place[0]} Y ${r.place[1]}` : ""}`)),
    el("td", { class: "n" }, el("strong", {}, num(r.total))), ...cells(r.loot),
    el("td", {}, obstacle(r), el("div", { class: "dim" }, `${r.at_home == null ? "" : r.at_home ? `${plural(r.at_home, "march").replace("marchs", "marches")} at home, ` : "Troops are out, "}${ago(r.checked_at)}`)),
    el("td", {}, r.ready ? el("div", { class: "today" }, `Ready since ${clock(r.ready)}. Attack it now.`) : null,
      r.acts ? null : el("div", { class: "dim" }, "The app may not act here, so send its troops out yourself."), ...harvestStep(r)));
  const open = h.farms.filter((r) => !r.obstacle);
  const name = (i) => farms.find((f) => f.index === i)?.vm ?? `Emulator ${i}`;
  const table = (head, rows) => el("table", {}, el("thead", {}, el("tr", {}, ...head.map(([t, n]) => el("th", { class: n && "n" }, t)))), el("tbody", {}, ...rows));
  const amounts = [["Total", 1], ...LOOT.map(([, t]) => [t, 1])];
  const month = h.done.filter((d) => d.at > Date.now() - 30 * 86400000);
  $("harvest-tables").replaceChildren(...[
    el("p", {}, open.length ? `${num(open.reduce((n, r) => n + r.total, 0))} can be taken from ${plural(open.length, "farm")}.` : "No farm can be harvested right now."),
    h.options.alliance ? null : el("p", { class: "today" }, "Enter your main account's alliance above: members of the same alliance can't attack each other."),
    h.farms.length ? table([["Farm"], ...amounts, ["State"], [""]], h.farms.map(row)) : el("p", { class: "empty" }, "No farm has been checked yet."),
    ...(h.done.length ? [el("h3", {}, `Harvested: ${num(month.reduce((n, d) => n + sum(d.loot), 0))} in the last 30 days`),
      table([["When"], ["Farm"], ...amounts], h.done.slice(-20).reverse().map((d) => el("tr", {}, el("td", {}, new Date(d.at).toLocaleString([], { dateStyle: "medium", timeStyle: "short" })), el("td", {}, name(d.index)), el("td", { class: "n" }, num(sum(d.loot))), ...cells(d.loot))))] : []),
  ].filter(Boolean));
  const form = $("harvest-options");
  if (!form.contains(document.activeElement)) {
    form.alliance.value = h.options.alliance;
    form.minimum.value = h.options.minimum;
  }
}

$("harvest-options").onsubmit = async (e) => {
  e.preventDefault();
  const form = e.target, s = await act(invoke("settings"));
  if (!s) return;
  s.harvest = { alliance: form.alliance.value.trim(), minimum: Number(form.minimum.value) || 0 };
  document.activeElement?.blur();
  await act(invoke("save_settings", { settings: s }));
  drawHarvest();
};
