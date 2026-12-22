export interface RowDrag {
  el: HTMLElement;
  from: number;
  count: number;
  rowH: number;
  top: number;
  edge?: number;
  onTarget: (to: number | null) => void;
  onDrop: (from: number, to: number) => void;
}

export function startRowDrag(e: { button: number; clientY: number }, o: RowDrag) {
  if (e.button !== 0) return;
  const y0 = e.clientY;
  let y = y0, active = false, done = false, to = o.from, raf = 0;
  const tick = () => {
    const rect = o.el.getBoundingClientRect();
    const top = rect.top + (o.edge ?? o.top) + 40, bottom = rect.bottom - 40;
    const v = y < top ? y - top : y > bottom ? y - bottom : 0;
    if (v) o.el.scrollTop += Math.max(-24, Math.min(24, v / 2));
    to = Math.max(0, Math.min(o.count, Math.round((y - rect.top + o.el.scrollTop - o.top) / o.rowH)));
    o.onTarget(to);
    raf = requestAnimationFrame(tick);
  };
  const swallow = (ev: Event) => {
    ev.stopPropagation();
    ev.preventDefault();
  };
  const unswallow = () => setTimeout(() => window.removeEventListener("click", swallow, true), 0);
  const end = (how: "drop" | "esc" | "cancel") => {
    if (done) return;
    done = true;
    cancelAnimationFrame(raf);
    window.removeEventListener("pointermove", move);
    window.removeEventListener("pointerup", up);
    window.removeEventListener("pointercancel", cancel);
    window.removeEventListener("keydown", key, true);
    if (!active) return;
    document.body.classList.remove("row-dragging");
    o.onTarget(null);
    if (how !== "cancel") {
      window.addEventListener("click", swallow, { capture: true, once: true });
      if (how === "drop") unswallow();
      else window.addEventListener("pointerup", unswallow, { capture: true, once: true });
    }
    if (how === "drop" && to !== o.from && to !== o.from + 1) o.onDrop(o.from, to);
  };
  const move = (ev: PointerEvent) => {
    y = ev.clientY;
    if (active || Math.abs(y - y0) < 6) return;
    active = true;
    document.body.classList.add("row-dragging");
    tick();
  };
  const up = () => end("drop");
  const cancel = () => end("cancel");
  const key = (ev: KeyboardEvent) => {
    if (!active || ev.key !== "Escape") return;
    swallow(ev);
    end("esc");
  };
  window.addEventListener("pointermove", move);
  window.addEventListener("pointerup", up);
  window.addEventListener("pointercancel", cancel);
  window.addEventListener("keydown", key, true);
}
