// drag the line between two panels, any of these grids. no extra markup needed
import { setPanel } from "./panels";

const GRIDS = ".app-shell, .agents-grid, .git-layout, .editor-layout, .chat-layout, .memory-layout, .music-layout";

function edgeAt(e: PointerEvent) {
  const grid = (e.target as Element).closest?.(GRIDS) as HTMLElement | null;
  if (!grid) return null;
  const cols = getComputedStyle(grid).gridTemplateColumns.split(" ").map(parseFloat);
  // measure the real panels, gaps and padding were throwing off the old math
  const boxes = [...grid.children].map((c) => c.getBoundingClientRect());
  for (let i = 0; i < cols.length - 1 && i < boxes.length - 1; i++) {
    if (e.clientX >= boxes[i].right - 5 && e.clientX <= boxes[i + 1].left + 5) return { grid, cols, i };
  }
  return null;
}

export function enableResize() {
  let drag: (NonNullable<ReturnType<typeof edgeAt>> & { start: number }) | null = null;
  addEventListener("pointerdown", (e) => {
    const edge = edgeAt(e);
    if (!edge) return;
    e.preventDefault();
    drag = { ...edge, start: e.clientX };
    document.body.classList.add("resizing"); // iframes eat the mouse otherwise, rude
  }, true);
  addEventListener("pointermove", (e) => {
    if (!drag) {
      document.body.style.cursor = edgeAt(e) ? "col-resize" : "";
      return;
    }
    const { cols, i, grid, start } = drag;
    const pair = cols[i] + cols[i + 1];
    // yank a side panel far enough left and it just dips
    if (i === 0 && cols[0] + e.clientX - start < 90 && !grid.matches(".music-layout")) {
      drag = null;
      document.body.classList.remove("resizing");
      return setPanel(grid.matches(".app-shell") ? "rail" : "nopanel", true);
    }
    const left = Math.min(Math.max(cols[i] + e.clientX - start, 120), pair - 120);
    const next = [...cols];
    next[i] = left;
    next[i + 1] = pair - left;
    // last column stays flexible so window resizing doesn't go feral
    grid.style.gridTemplateColumns = next.map((w, n) => (n === next.length - 1 ? "minmax(0, 1fr)" : `${w}px`)).join(" ");
  });
  addEventListener("pointerup", () => {
    drag = null;
    document.body.classList.remove("resizing");
  });
}
