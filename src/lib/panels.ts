// two panels you can tuck away: the nav ("rail") and the list next to it ("nopanel")
export type Panel = "rail" | "nopanel";

export function setPanel(panel: Panel, hidden = !document.body.classList.contains(panel)) {
  document.body.classList.toggle(panel, hidden);
  localStorage.setItem(panel, hidden ? "1" : "");
  // dragged widths would fight the collapsed layout, so bin them
  document.querySelectorAll<HTMLElement>(".app-shell, [class$='-layout'], .agents-grid").forEach((g) => (g.style.gridTemplateColumns = ""));
}

export function restorePanels() {
  (["rail", "nopanel"] as const).forEach((p) => localStorage.getItem(p) && document.body.classList.add(p));
  addEventListener("keydown", (e) => {
    if (!e.ctrlKey || e.key.toLowerCase() !== "b") return;
    e.preventDefault();
    setPanel(e.shiftKey ? "nopanel" : "rail");
  }, true);
}
