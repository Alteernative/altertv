import { useCallback, useEffect, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import type { Channel, Prog } from "../api";
import { activate } from "../keys";
import { channelMenu, hasReminder, moveChannel, NO_PROG, openMenu, reminderMenu, rowProgs, selected, tune, windowRange } from "../actions";
import { catchupOk, ensureEpg } from "../epg";
import { get, set, useStore } from "../store";
import { takeScrollRequest } from "../scroll";
import { cx, fmt, fmtDay } from "../util";
import { Icon, Logo } from "./Icon";

export const PPM = 6.4;
const HEAD = 34;
const OVERSCAN_ROWS = 6;
const TIME_MARGIN = 2 * 3600;


const cssPx = (name: string, fallback: number) => {
  const v = parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name));
  return Number.isFinite(v) ? v : fallback;
};

export function EpgGrid() {
  const channels = useStore(s => s.channels);
  const group = useStore(s => s.group);
  const row = useStore(s => s.row);
  useStore(s => s.progId);
  useStore(s => s.ft);
  const now = useStore(s => s.now);
  const density = useStore(s => s.density);
  const playing = useStore(s => s.playing);
  useStore(s => s.epgVersion);
  useStore(s => s.reminders);
  useStore(s => s.range);

  const ref = useRef<HTMLDivElement>(null);
  const [vp, setVp] = useState({ left: 0, top: 0, w: 1200, h: 600 });
  const [dims, setDims] = useState({ rowH: 58, chanW: 232 });
  const { W0, W1 } = windowRange();
  const X = useCallback((t: number) => ((Math.max(W0, Math.min(W1, t)) - W0) / 60) * PPM, [W0, W1]);
  const width = ((W1 - W0) / 60) * PPM;

  useLayoutEffect(() => {
    setDims({ rowH: cssPx("--row", 58), chanW: cssPx("--chan", 232) });
  }, [density]);

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setVp(v => ({ ...v, w: el.clientWidth, h: el.clientHeight })));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const groupKey = `${JSON.stringify(group)}|${W0}`;
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el) return;
    el.scrollTop = Math.max(0, row * dims.rowH - el.clientHeight / 3);
    el.scrollLeft = Math.max(0, X(get().ft) - 2.2 * 30 * PPM);
    setVp({ left: el.scrollLeft, top: el.scrollTop, w: el.clientWidth, h: el.clientHeight });
  }, [groupKey]);

  const r0 = Math.max(0, Math.floor((vp.top - HEAD) / dims.rowH) - OVERSCAN_ROWS);
  const r1 = Math.min(channels.length, Math.ceil((vp.top + vp.h) / dims.rowH) + OVERSCAN_ROWS);
  const t0 = W0 + (vp.left / PPM) * 60 - TIME_MARGIN;
  const t1 = W0 + ((vp.left + vp.w) / PPM) * 60 + TIME_MARGIN;

  const ft = get().ft;
  const ftHour = Math.floor(ft / 3600);
  const t0Hour = Math.floor(t0 / 3600);
  const t1Hour = Math.floor(t1 / 3600);
  useEffect(() => {
    const vis = channels.slice(r0, r1);
    if (!vis.length) return;
    ensureEpg(vis, Math.max(W0, t0Hour * 3600 - 6 * 3600), Math.min(W1, t1Hour * 3600 + 7 * 3600));
    ensureEpg(vis, Math.max(W0, ftHour * 3600 - 6 * 3600), Math.min(W1, ftHour * 3600 + 7 * 3600));
  }, [channels, r0, r1, t0Hour, t1Hour, ftHour, W0, W1]);

  const sel = selected();
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !sel.p || !takeScrollRequest()) return;
    const top = HEAD + row * dims.rowH;
    if (top < el.scrollTop + HEAD) el.scrollTop = top - HEAD;
    else if (top + dims.rowH > el.scrollTop + el.clientHeight) el.scrollTop = top + dims.rowH - el.clientHeight;
    const x0 = X(sel.p[1]), x1 = X(sel.p[2]);
    const viewL = el.scrollLeft, viewW = el.clientWidth - dims.chanW;
    if (x0 < viewL) el.scrollLeft = Math.max(0, x0 - 8);
    else if (x1 > viewL + viewW) el.scrollLeft = Math.min(x0 - 8, x1 - viewW + 8);
  });

  const onScroll = () => {
    const el = ref.current;
    if (el) setVp({ left: el.scrollLeft, top: el.scrollTop, w: el.clientWidth, h: el.clientHeight });
  };

  const [drag, setDrag] = useState<{ from: number; to: number } | null>(null);

  const grab = (e: ReactPointerEvent, from: number) => {
    const el = ref.current;
    if (group.kind !== "group" || e.button !== 0 || !el) return;
    const n = channels.length;
    const rowH = dims.rowH;
    const y0 = e.clientY;
    let y = y0, active = false, done = false, to = from, raf = 0;
    const tick = () => {
      const rect = el.getBoundingClientRect();
      const top = rect.top + HEAD + 40, bottom = rect.bottom - 40;
      const v = y < top ? y - top : y > bottom ? y - bottom : 0;
      if (v) el.scrollTop += Math.max(-24, Math.min(24, v / 2));
      to = Math.max(0, Math.min(n, Math.round((y - rect.top + el.scrollTop - HEAD) / rowH)));
      setDrag(d => (d && d.to === to ? d : { from, to }));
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
      document.body.classList.remove("ch-dragging");
      setDrag(null);
      if (how !== "cancel") {
        window.addEventListener("click", swallow, { capture: true, once: true });
        if (how === "drop") unswallow();
        else window.addEventListener("pointerup", unswallow, { capture: true, once: true });
      }
      if (how === "drop") moveChannel(from, to);
    };
    const move = (ev: PointerEvent) => {
      y = ev.clientY;
      if (active || Math.abs(y - y0) < 6) return;
      active = true;
      document.body.classList.add("ch-dragging");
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
  };

  const slots: number[] = [];
  for (let s = Math.max(W0, Math.floor(t0 / 1800) * 1800); s < Math.min(W1, t1); s += 1800) slots.push(s);

  const emptyText =
    group.kind === "recent" ? "Channels you watch will appear here."
      : group.kind === "reminders" ? "No reminders yet. Press Enter on an upcoming programme to set one."
        : group.kind === "favourites" ? "No favourites yet. Press F on a channel to add it."
          : "This group is empty.";

  return (
    <div className="epg" ref={ref} tabIndex={-1} onScroll={onScroll}>
      <div className="epg-inner" style={{ width: `calc(var(--chan) + ${width}px)`, height: HEAD + channels.length * dims.rowH }}>
        <div className="tl">
          <div className="corner">{fmtDay(Math.max(W0, t0 + TIME_MARGIN))}</div>
          {slots.map(s => (
            <div key={s} className="slot" style={{ left: `calc(var(--chan) + ${X(s)}px)`, width: 30 * PPM }}>
              {fmt(s)}
            </div>
          ))}
        </div>
        {!channels.length && <div className="epg-empty">{emptyText}</div>}
        {channels.slice(r0, r1).map((c, i) => (
          <Row
            key={c.id}
            c={c}
            r={r0 + i}
            top={HEAD + (r0 + i) * dims.rowH}
            width={width}
            sel={r0 + i === row}
            selId={r0 + i === row ? sel.p?.[0] ?? null : null}
            t0={t0}
            t1={t1}
            now={now}
            X={X}
            playing={playing?.id === c.id}
            dragging={drag?.from === r0 + i}
            onGrab={grab}
          />
        ))}
        {drag && <div className="dropline" style={{ top: HEAD + drag.to * dims.rowH - 2, left: vp.left }} />}
        <div className="nowline" style={{ left: `calc(var(--chan) + ${X(now)}px)` }} />
        <div className="nowpill" style={{ left: `calc(var(--chan) + ${X(now)}px)` }}>{fmt(now)}</div>
      </div>
    </div>
  );
}

function Row(props: {
  c: Channel; r: number; top: number; width: number; sel: boolean; selId: number | null;
  t0: number; t1: number; now: number; X: (t: number) => number; playing: boolean;
  dragging: boolean; onGrab: (e: ReactPointerEvent, r: number) => void;
}) {
  const { c, r, top, width, sel, selId, t0, t1, now, X, playing, dragging, onGrab } = props;
  const ps = rowProgs(c).filter(p => p[2] > t0 && p[1] < t1);
  return (
    <div className={cx("erow", sel && "sel", dragging && "dragging")} style={{ top, width: `calc(var(--chan) + ${width}px)` }}>
      <div
        className="ch"
        onClick={() => {
          set({ row: r, progId: null, ft: get().now, zone: "grid" });
          tune(c);
        }}
        onPointerDown={e => onGrab(e, r)}
        onDragStart={e => e.preventDefault()}
        onContextMenu={e => openMenu(e, channelMenu(c))}
      >
        <span className="num">{c.num}</span>
        <Logo c={c} />
        <span className="cn">
          <b>{c.dn}</b>
          <span>
            {c.q && <span className="q">{c.q}</span>}
            {c.archiveDays > 0 && (
              <span className="q" title={`Catchup ${c.archiveDays}d`}>
                <Icon id="catchup" sm />
              </span>
            )}
            {c.fav && (
              <span className="star">
                <Icon id="star" sm fill />
              </span>
            )}
            {playing && (
              <span className="eq">
                <i />
                <i />
                <i />
              </span>
            )}
          </span>
        </span>
      </div>
      <div className="pl" style={{ width }}>
        {ps.map(p => (
          <Block key={p[0] === NO_PROG ? `none${r}` : p[0]} c={c} p={p} r={r} sel={selId === p[0]} now={now} X={X} />
        ))}
      </div>
    </div>
  );
}

function Block({ c, p, r, sel, now, X }: { c: Channel; p: Prog; r: number; sel: boolean; now: number; X: (t: number) => number }) {
  const none = p[0] === NO_PROG;
  const cls = none ? "none" : p[2] <= now ? "past" : p[1] <= now ? "now" : "fut";
  const pct = cls === "now" ? Math.round(((now - p[1]) / (p[2] - p[1])) * 100) : 0;
  const w = Math.max(0, X(p[2]) - X(p[1]) - 3);
  const remind = !none && p[1] > now && hasReminder(c, p);
  const style = { left: X(p[1]), width: w, ["--pct" as string]: `${pct}%` };
  const onClick = () => {
    set({ row: r, progId: p[0], ft: Math.max(p[1], get().now - 1) + (p[1] < get().now ? 0 : 1), zone: "grid" });
  };
  const onMenu = (e: React.MouseEvent) => {
    onClick();
    openMenu(e, reminderMenu(c, none ? undefined : p));
  };
  const onDouble = () => {
    onClick();
    activate();
  };
  if (w < 46) {
    return <div className={cx("pg", cls, "tiny", sel && "sel", remind && "remind")} title={`${p[3]} · ${fmt(p[1])}`} style={style} onClick={onClick} onDoubleClick={onDouble} onContextMenu={onMenu} />;
  }
  return (
    <div className={cx("pg", cls, sel && "sel")} style={style} onClick={onClick} onDoubleClick={onDouble} onContextMenu={onMenu}>
      <div className="t">
        {!none && catchupOk(c, p, now) && <Icon id="catchup" sm />}
        {remind && (
          <span className="rem">
            <Icon id="bell" sm />
          </span>
        )}
        <span style={{ overflow: "hidden", textOverflow: "ellipsis" }}>{p[3]}</span>
      </div>
      {!none && (
        <div className="h">
          {fmt(p[1])} – {fmt(p[2])}
        </div>
      )}
    </div>
  );
}
