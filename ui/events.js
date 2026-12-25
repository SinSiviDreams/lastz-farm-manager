/** Which part of the stored speed-ups scores where; "Any" ones fit all three. */
const SPEED_FOR = { "Building speed-ups": "Building", "Research speed-ups": "Research", "Training speed-ups": "Training" };

async function drawEvents() {
  const p = await act(invoke("events"));
  if (!p) return;
  const now = Date.now();
  const mine = farms.filter((f) => f.selected && f.state);
  const held = (kind) => mine.reduce((n, f) => n + (f.speed_ups.find((s) => s.kind === kind)?.minutes ?? 0), 0);
  const box = (title, name, until, next) => el("div", { class: "chart" }, el("h3", {}, title), el("div", { class: "big" }, name), el("p", { class: "dim" }, `Until ${clock(until)}${next ? `, then ${next}` : ""}`));
  const row = (a) => el("tr", {}, el("td", {}, el("strong", {}, a.what)),
    el("td", {}, a.from <= now ? el("span", { class: "today" }, `Now, until ${clock(a.to)}`) : `${clock(a.from)} to ${clock(a.to)}`),
    el("td", {}, a.twice ? "Full Preparedness and duel" : "Duel only"),
    el("td", { class: "n" }, SPEED_FOR[a.what] ? long(held(SPEED_FOR[a.what])) : ""));
  const any = held("Any");
  $("events").replaceChildren(
    el("div", { class: "now" }, box("Full Preparedness", p.slot, p.slot_until, p.next_slot), box("Alliance duel", p.duel, p.duel_until, p.next_duel)),
    el("h3", {}, "Best time to use what you saved"),
    el("table", {}, el("thead", {}, el("tr", {}, ...["Save", "Use it", "Scores in"].map((h) => el("th", {}, h)), el("th", { class: "n" }, "All farms hold"))), el("tbody", {}, ...p.save.map(row))),
    el("p", { class: "dim" }, `${any ? `Your farms also hold ${long(any)} of speed-ups that fit any of these. ` : ""}Times are your own. The radar task keeps its chests for these days by itself. The rest you use in the game.`));
}
