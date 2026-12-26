import { useCallback, useEffect, useEffectEvent, useLayoutEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import type { Channel, Prog } from "../api";
import { activate } from "../keys";
import { channelMenu, hasReminder, moveChannel, NO_PROG, openMenu, reminderMenu, rowProgs, safely, selected, tune, userMoved, windowRange } from "../actions";
import { catchupOk, ensureEpg } from "../epg";
import { get, set, useStore } from "../store";
import { startRowDrag } from "../drag";
import { NOW_EVENT, takeScrollRequest } from "../scroll";
import { cx, fmt, fmtDay } from "../util";
import { Icon, Logo } from "./Icon";

export const PPM = 6.4;
const NOW_LEAD = 2.2 * 30 * PPM;
const OVERSCAN_ROWS = 6;
const TIME_MARGIN = 2 * 3600;


const cssPx = (name: string) => parseFloat(getComputedStyle(document.documentElement).getPropertyValue(name));

const readDims = () => ({ rowH: cssPx("--row"), chanW: cssPx("--chan"), head: cssPx("--epg-head"), gap: cssPx("--epg-gap") });

interface Viewport {
  left: number;
  top: number;
  w: number;
  h: number;
}

const measure = (el: HTMLElement): Viewport => ({ left: el.scrollLeft, top: el.scrollTop, w: el.clientWidth, h: el.clientHeight });

export function EpgGrid() {
  const channels = useStore(s => s.channels);
  const group = useStore(s => s.group);
  const row = useStore(s => s.row);
  useStore(s => s.progId);
  useStore(s => s.ft);
  const now = useStore(s => s.now);
  const density = useStore(s => s.density);
  const playing = useStore(s => s.playing);
  const reorder = useStore(s => s.reorder);
  useStore(s => s.epgVersion);
  const generation = useStore(s => s.epgGeneration);
  useStore(s => s.reminders);
  useStore(s => s.range);

  const ref = useRef<HTMLDivElement>(null);
  const [vp, setVp] = useState<Viewport | null>(null);
  const [dims, setDims] = useState(readDims);
  const { W0, W1 } = windowRange();
  const X = useCallback((t: number) => ((Math.max(W0, Math.min(W1, t)) - W0) / 60) * PPM, [W0, W1]);
  const width = ((W1 - W0) / 60) * PPM;

  const [measuredFor, setMeasuredFor] = useState(density);
  if (measuredFor !== density) {
    setMeasuredFor(density);
    setDims(readDims());
  }

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setVp(measure(el)));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  const groupKey = JSON.stringify(group);
  const shownAt = useRef<{ group: string; W0: number } | null>(null);
  const showSelection = useEffectEvent(() => {
    const el = ref.current;
    if (!el) return;
    el.scrollTop = Math.max(0, row * dims.rowH - (el.clientHeight - dims.head) / 3);
    el.scrollLeft = Math.max(0, X(get().ft) - NOW_LEAD);
    setVp(measure(el));
  });
  const keepPlace = useEffectEvent((from: number) => {
    const el = ref.current;
    if (!el) return;
    el.scrollLeft = Math.max(0, el.scrollLeft + ((from - W0) / 60) * PPM);
    setVp(measure(el));
  });
  useLayoutEffect(() => {
    const before = shownAt.current;
    shownAt.current = { group: groupKey, W0 };
    if (before?.group === groupKey) keepPlace(before.W0);
    else showSelection();
  }, [groupKey, W0]);

  const r0 = vp ? Math.max(0, Math.floor((vp.top - dims.head) / dims.rowH) - OVERSCAN_ROWS) : 0;
  const r1 = vp ? Math.min(channels.length, Math.ceil((vp.top + vp.h) / dims.rowH) + OVERSCAN_ROWS) : 0;
  const left = vp?.left ?? 0;
  const t0 = W0 + (left / PPM) * 60 - TIME_MARGIN;
  const t1 = W0 + ((left + (vp?.w ?? 0)) / PPM) * 60 + TIME_MARGIN;

  const ft = get().ft;
  const ftHour = Math.floor(ft / 3600);
  const t0Hour = Math.floor(t0 / 3600);
  const t1Hour = Math.floor(t1 / 3600);
  useEffect(() => {
    const vis = channels.slice(r0, r1);
    if (!vis.length) return;
    ensureEpg(vis, Math.max(W0, t0Hour * 3600 - 6 * 3600), Math.min(W1, t1Hour * 3600 + 7 * 3600));
    ensureEpg(vis, Math.max(W0, ftHour * 3600 - 6 * 3600), Math.min(W1, ftHour * 3600 + 7 * 3600));
  }, [channels, r0, r1, t0Hour, t1Hour, ftHour, W0, W1, generation]);

  const sel = selected();
  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !sel.p) return;
    const to = takeScrollRequest();
    if (!to) return;
    const top = dims.head + row * dims.rowH;
    if (top < el.scrollTop + dims.head) el.scrollTop = top - dims.head;
    else if (top + dims.rowH > el.scrollTop + el.clientHeight) el.scrollTop = top + dims.rowH - el.clientHeight;
    if (to === "row") return;
    const x0 = X(sel.p[1]), x1 = X(sel.p[2]);
    const viewL = el.scrollLeft, viewW = el.clientWidth - dims.chanW;
    if (x0 < viewL) el.scrollLeft = Math.max(0, x0 - dims.gap);
    else if (x1 > viewL + viewW) el.scrollLeft = Math.min(x0 - dims.gap, x1 - viewW + dims.gap);
  });

  const onScroll = () => {
    const el = ref.current;
    if (el) setVp(measure(el));
  };

  const [drag, setDrag] = useState<{ from: number; to: number } | null>(null);

  const grab = (e: ReactPointerEvent, from: number) => {
    const el = ref.current;
    if (group.kind !== "group" || !reorder || !el) return;
    startRowDrag(e, {
      el,
      from,
      count: channels.length,
      rowH: dims.rowH,
      top: dims.head,
      onTarget: to => setDrag(d => (to === null ? null : d && d.to === to ? d : { from, to })),
      onDrop: (from, to) => safely(moveChannel, from, to),
    });
  };

  const nowX = X(now);
  const nowAway = !!vp && now >= W0 && now <= W1 && (nowX < vp.left || nowX > vp.left + vp.w - dims.chanW);
  const backToNow = () => {
    set({ ft: get().now, progId: null });
    const el = ref.current;
    if (el) el.scrollLeft = Math.max(0, X(get().now) - NOW_LEAD);
  };
  useEffect(() => {
    window.addEventListener(NOW_EVENT, backToNow);
    return () => window.removeEventListener(NOW_EVENT, backToNow);
  });

  const slots: number[] = [];
  for (let s = Math.max(W0, Math.floor(t0 / 1800) * 1800); s < Math.min(W1, t1); s += 1800) slots.push(s);

  const emptyText =
    group.kind === "recent" ? "Channels you watch will appear here."
      : group.kind === "reminders" ? "No reminders yet. Press Enter on an upcoming programme to set one."
        : group.kind === "favourites" ? "No favourites yet. Press F on a channel to add it."
          : "This group is empty.";

  return (
    <div className={cx("epg", reorder && group.kind === "group" && "reorder")} ref={ref} tabIndex={-1} onScroll={onScroll}>
      <div className="epg-inner" style={{ width: `calc(var(--chan) + ${width}px)`, height: dims.head + channels.length * dims.rowH }}>
        <div className="tl">
          <div className={cx("corner", reorder && "hint")}>
            {reorder ? (
              group.kind === "group" ? "Drag channels to reorder" : "This list can't be reordered"
            ) : nowAway ? (
              <button className="back-now" onClick={backToNow} title="Jump to the current time (N)" aria-label={`Jump to now, ${fmt(now)}`}>
                <i aria-hidden="true" />Now <b>{fmt(now)}</b>
              </button>
            ) : (
              fmtDay(Math.max(W0, t0 + TIME_MARGIN))
            )}
          </div>
          <div className="nowpill" style={{ left: `calc(var(--chan) + ${nowX}px)` }}>{fmt(now)}</div>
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
            top={dims.head + (r0 + i) * dims.rowH}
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
        {drag && <div className="dropline" style={{ top: dims.head + drag.to * dims.rowH, left }} />}
        <div className="nowline" style={{ left: `calc(var(--chan) + ${nowX}px)` }} />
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
          userMoved();
          set({ row: r, progId: null, ft: get().now, zone: "grid" });
          safely(tune, c);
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
    userMoved();
    set({ row: r, progId: p[0], ft: Math.max(p[1], get().now - 1) + (p[1] < get().now ? 0 : 1), zone: "grid" });
  };
  const onMenu = (e: React.MouseEvent) => {
    onClick();
    openMenu(e, reminderMenu(c, none ? undefined : p));
  };
  const onDouble = () => {
    onClick();
    safely(activate);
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
