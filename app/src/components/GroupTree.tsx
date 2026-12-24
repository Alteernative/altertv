import { useCallback, useEffect, useMemo, useRef, useState, type KeyboardEvent as ReactKeyboardEvent, type PointerEvent as ReactPointerEvent } from "react";
import { api, type Group, type TreeChannel } from "../api";
import { hideGroups, setGroupOrderList, showGroups, toast, treeChanged } from "../actions";
import { countryLabel } from "../countries";
import { cx, errText, fold } from "../util";
import { Icon } from "./Icon";

type Filter = "all" | "shown" | "hidden";
type Check = "on" | "part" | "off";

interface Country {
  cc: string;
  label: string;
  groups: Group[];
}

type Row =
  | { id: string; k: "c"; depth: 0; country: Country; open: boolean }
  | { id: string; k: "g"; depth: 1; group: Group; open: boolean; parent: string }
  | { id: string; k: "h"; depth: 2; group: Group; ch: TreeChannel; parent: string };

const SEARCH_MIN = 2;
const SEARCH_DELAY_MS = 200;

const groupCheck = (g: Group): Check => (g.hidden ? "off" : g.count < g.total ? "part" : "on");
function countryCheck(c: Country): Check {
  const s = c.groups.map(groupCheck);
  if (s.every(x => x === "on")) return "on";
  if (s.every(x => x === "off")) return "off";
  return "part";
}

function Checkbox({ state, label, onToggle }: { state: Check; label: string; onToggle: () => void }) {
  return (
    <button
      className={cx("tcb", state)}
      role="checkbox"
      tabIndex={-1}
      aria-checked={state === "on" ? true : state === "part" ? "mixed" : false}
      aria-label={label}
      onClick={e => {
        e.stopPropagation();
        onToggle();
      }}
    />
  );
}

export function GroupTree({ sourceId, groups }: { sourceId: number; groups: Group[] }) {
  const [openCc, setOpenCc] = useState<Set<string>>(() => new Set());
  const [openG, setOpenG] = useState<Set<number>>(() => new Set());
  const [chans, setChans] = useState<Record<number, TreeChannel[]>>({});
  const [query, setQuery] = useState("");
  const [found, setHits] = useState<TreeChannel[] | null>(null);
  const hits = query.trim().length >= SEARCH_MIN ? found : null;
  const [filter, setFilter] = useState<Filter>("all");
  const [sel, setSel] = useState<string | null>(null);
  const [drop, setDrop] = useState<{ id: string; after: boolean } | null>(null);
  const [busy, setBusy] = useState(false);
  const listRef = useRef<HTMLDivElement>(null);

  const countries = useMemo(() => {
    const m = new Map<string, Country>();
    for (const g of groups) {
      const c = m.get(g.cc) ?? { cc: g.cc, label: countryLabel(g.cc), groups: [] };
      c.groups.push(g);
      m.set(g.cc, c);
    }
    return [...m.values()];
  }, [groups]);

  const loadGroup = useCallback(async (id: number) => {
    try {
      const list = await api.groupTreeChannels(id);
      setChans(c => ({ ...c, [id]: list }));
    } catch (e) {
      toast(`Couldn't load the channels of this group: ${errText(e)}`);
    }
  }, []);

  useEffect(() => {
    const q = query.trim();
    if (q.length < SEARCH_MIN) return;
    const t = window.setTimeout(() => {
      api.groupTreeSearch(sourceId, q).then(setHits, () => setHits([]));
    }, SEARCH_DELAY_MS);
    return () => clearTimeout(t);
  }, [query, sourceId]);

  const run = async (f: () => Promise<unknown>, reload: number[]) => {
    setBusy(true);
    try {
      await f();
      await Promise.all(reload.filter(id => chans[id]).map(loadGroup));
      if (hits && query.trim().length >= SEARCH_MIN) setHits(await api.groupTreeSearch(sourceId, query.trim()).catch(() => hits));
    } catch (e) {
      toast(errText(e));
    } finally {
      setBusy(false);
    }
  };

  const toggleGroups = (list: Group[], state: Check) =>
    run(() => (state === "on" ? hideGroups(list, true) : showGroups(list)), list.map(g => g.id));

  const toggleChannel = (g: Group, ch: TreeChannel) =>
    run(async () => {
      if (g.hidden) {
        const all = await api.groupTreeChannels(g.id);
        const others = all.filter(x => x.key !== ch.key).map(x => x.key);
        if (others.length) await api.setChannelsHidden(sourceId, g.extId, others, true);
        await api.setChannelsHidden(sourceId, g.extId, [ch.key], false);
        await hideGroups([g], false);
        return;
      }
      if (ch.hidden) {
        await api.setChannelsHidden(sourceId, g.extId, [ch.key], false);
      } else if (g.count <= 1) {
        await api.showGroupChannels(sourceId, g.extId);
        await hideGroups([g], true);
        return;
      } else {
        await api.setChannelsHidden(sourceId, g.extId, [ch.key], true);
      }
      await treeChanged([g.id]);
    }, [g.id]);

  const searching = hits !== null;
  const q = fold(query.trim());
  const hitsByGroup = useMemo(() => {
    const m = new Map<number, TreeChannel[]>();
    for (const h of hits ?? []) m.set(h.groupId, [...(m.get(h.groupId) ?? []), h]);
    return m;
  }, [hits]);

  const groupPasses = (g: Group) => {
    const st = groupCheck(g);
    if (filter === "shown" && st === "off") return false;
    if (filter === "hidden" && st === "on") return false;
    if (!searching) return true;
    return fold(g.dn).includes(q) || hitsByGroup.has(g.id);
  };
  const channelPasses = (g: Group, ch: TreeChannel) => {
    const shown = !g.hidden && !ch.hidden;
    return filter === "all" || (filter === "shown" ? shown : !shown);
  };

  const rows: Row[] = [];
  for (const c of countries) {
    const id = `c:${c.cc}`;
    const gs = c.groups.filter(groupPasses);
    const countryHit = searching && (fold(c.label).includes(q) || fold(c.cc).includes(q));
    if (!gs.length && !countryHit) continue;
    const open = openCc.has(c.cc) || (searching && gs.length > 0);
    rows.push({ id, k: "c", depth: 0, country: c, open });
    if (!open) continue;
    for (const g of searching && !countryHit ? gs : c.groups.filter(groupPasses)) {
      const gid = `g:${g.id}`;
      const matches = searching ? hitsByGroup.get(g.id) : undefined;
      const gOpen = openG.has(g.id) || !!matches;
      rows.push({ id: gid, k: "g", depth: 1, group: g, open: gOpen, parent: id });
      if (!gOpen) continue;
      const list = matches ?? (openG.has(g.id) ? chans[g.id] : undefined);
      for (const ch of (list ?? []).filter(x => channelPasses(g, x))) {
        rows.push({ id: `h:${g.id}:${ch.key}`, k: "h", depth: 2, group: g, ch, parent: gid });
      }
    }
  }

  const toggleOpen = (r: Row) => {
    if (r.k === "c") {
      setOpenCc(s => {
        const n = new Set(s);
        if (r.open) n.delete(r.country.cc);
        else n.add(r.country.cc);
        return n;
      });
    } else if (r.k === "g") {
      const id = r.group.id;
      if (!r.open && !chans[id]) loadGroup(id);
      setOpenG(s => {
        const n = new Set(s);
        if (openG.has(id)) n.delete(id);
        else n.add(id);
        return n;
      });
    }
  };

  const siblingsOf = (r: Row) => rows.filter(x => x.k === r.k && (x.k === "c" || (x as { parent: string }).parent === (r as { parent?: string }).parent));

  const move = async (r: Row, target: Row, after: boolean) => {
    if (r.id === target.id || r.k !== target.k) return;
    if (r.k === "c" && target.k === "c") {
      const order = countries.filter(c => c.cc !== r.country.cc);
      order.splice(order.indexOf(target.country) + (after ? 1 : 0), 0, r.country);
      await run(() => setGroupOrderList(sourceId, order.flatMap(c => c.groups)), []);
    } else if (r.k === "g" && target.k === "g" && r.group.cc === target.group.cc) {
      const order = countries.map(c => {
        if (c.cc !== r.group.cc) return c.groups;
        const gs = c.groups.filter(g => g.id !== r.group.id);
        gs.splice(gs.indexOf(target.group) + (after ? 1 : 0), 0, r.group);
        return gs;
      });
      await run(() => setGroupOrderList(sourceId, order.flat()), []);
    } else if (r.k === "h" && target.k === "h" && r.group.id === target.group.id) {
      const all = chans[r.group.id];
      if (!all) return;
      const list = all.filter(x => x.key !== r.ch.key);
      list.splice(list.findIndex(x => x.key === target.ch.key) + (after ? 1 : 0), 0, r.ch);
      setChans(c => ({ ...c, [r.group.id]: list }));
      await run(async () => {
        await api.setChannelOrder(sourceId, r.group.extId, list.map(x => x.key));
        await treeChanged([r.group.id]);
      }, [r.group.id]);
    } else {
      toast(r.k === "g" ? "Groups move within their country" : "Channels move within their group");
    }
  };

  const grab = (e: ReactPointerEvent, r: Row) => {
    if (e.button !== 0) return;
    if (r.k === "h" && !(openG.has(r.group.id) && chans[r.group.id])) {
      toast("Open the group (not a search result) to reorder its channels");
      return;
    }
    e.preventDefault();
    const el = listRef.current;
    if (!el) return;
    focusRow(r.id);
    const peers = new Map(siblingsOf(r).map(x => [x.id, x]));
    let target: { id: string; after: boolean } | null = null;
    let raf = 0;
    let lastY = e.clientY;
    const scroll = () => {
      const b = el.getBoundingClientRect();
      const edge = 40;
      const dy = lastY < b.top + edge ? -12 : lastY > b.bottom - edge ? 12 : 0;
      if (dy) el.scrollTop += dy;
      raf = requestAnimationFrame(scroll);
    };
    raf = requestAnimationFrame(scroll);
    const onMove = (ev: PointerEvent) => {
      lastY = ev.clientY;
      const hit = (document.elementFromPoint(ev.clientX, ev.clientY) as HTMLElement | null)?.closest<HTMLElement>("[data-row]");
      const id = hit?.dataset.row;
      if (!hit || !id || !peers.has(id) || id === r.id) {
        target = null;
        setDrop(null);
        return;
      }
      const b = hit.getBoundingClientRect();
      target = { id, after: ev.clientY > b.top + b.height / 2 };
      setDrop(target);
    };
    const end = (commit: boolean) => {
      cancelAnimationFrame(raf);
      window.removeEventListener("pointermove", onMove);
      window.removeEventListener("pointerup", onUp);
      window.removeEventListener("keydown", onKey, true);
      setDrop(null);
      const t = target && peers.get(target.id);
      if (commit && t && target) move(r, t, target.after);
    };
    const onUp = () => end(true);
    const onKey = (ev: KeyboardEvent) => {
      if (ev.key === "Escape") {
        ev.stopPropagation();
        end(false);
      }
    };
    window.addEventListener("pointermove", onMove);
    window.addEventListener("pointerup", onUp);
    window.addEventListener("keydown", onKey, true);
  };

  const toggleRow = (r: Row) => {
    if (busy) return;
    if (r.k === "c") toggleGroups(r.country.groups, countryCheck(r.country));
    else if (r.k === "g") toggleGroups([r.group], groupCheck(r.group));
    else toggleChannel(r.group, r.ch);
  };

  const current = rows.some(r => r.id === sel) ? sel : rows[0]?.id;

  const focusRow = (id: string) => {
    setSel(id);
    const el = [...(listRef.current?.querySelectorAll<HTMLElement>("[data-row]") ?? [])].find(x => x.dataset.row === id);
    el?.focus({ preventScroll: true });
    el?.scrollIntoView({ block: "nearest" });
  };

  const onKeyDown = (e: ReactKeyboardEvent) => {
    const i = rows.findIndex(x => x.id === current);
    const r = rows[i];
    if (!r || e.ctrlKey || e.metaKey) return;
    const go = (to: Row | undefined) => to && focusRow(to.id);
    if (e.altKey) {
      if (e.key !== "ArrowUp" && e.key !== "ArrowDown") return;
      e.preventDefault();
      if (busy) return;
      const peers = siblingsOf(r);
      const t = peers[peers.findIndex(x => x.id === r.id) + (e.key === "ArrowUp" ? -1 : 1)];
      if (t) void move(r, t, e.key === "ArrowDown").then(() => focusRow(r.id));
      return;
    }
    const open = r.k !== "h" && r.open;
    switch (e.key) {
      case "ArrowUp": go(rows[i - 1]); break;
      case "ArrowDown": go(rows[i + 1]); break;
      case "Home": go(rows[0]); break;
      case "End": go(rows[rows.length - 1]); break;
      case "ArrowRight":
        if (r.k !== "h" && !open) toggleOpen(r);
        else if (rows[i + 1]?.depth === r.depth + 1) go(rows[i + 1]);
        break;
      case "ArrowLeft":
        if (open) toggleOpen(r);
        else if (r.k !== "c") go(rows.find(x => x.id === r.parent));
        break;
      case "Enter": toggleOpen(r); break;
      case " ": toggleRow(r); break;
      default: return;
    }
    e.preventDefault();
  };

  const shownCh = groups.reduce((a, g) => a + (g.hidden ? 0 : g.count), 0);
  const totalCh = groups.reduce((a, g) => a + g.total, 0);
  const shownG = groups.filter(g => !g.hidden).length;

  return (
    <div className={cx("gtree", busy && "busy")}>
      <div className="gt-head">
        <small>
          {shownCh.toLocaleString()} of {totalCh.toLocaleString()} channels shown · {shownG} of {groups.length} groups
        </small>
        <label className="gt-search">
          <Icon id="search" sm />
          <input value={query} onChange={e => setQuery(e.target.value)} placeholder="Find a country, group or channel…" spellCheck={false} />
          {query && (
            <button onClick={() => setQuery("")} aria-label="Clear the search">
              <Icon id="x" sm />
            </button>
          )}
        </label>
        <div className="seg sm">
          {(["all", "shown", "hidden"] as Filter[]).map(f => (
            <button key={f} className={cx(filter === f && "on")} onClick={() => setFilter(f)}>
              {f === "all" ? "All" : f === "shown" ? "Shown" : "Hidden"}
            </button>
          ))}
        </div>
        <button className="btn sm" onClick={() => setOpenCc(new Set(countries.map(c => c.cc)))}>Expand all</button>
        <button
          className="btn sm"
          onClick={() => {
            setOpenCc(new Set());
            setOpenG(new Set());
          }}
        >
          Collapse all
        </button>
      </div>
      <div className="gt-list" ref={listRef} tabIndex={-1} onKeyDown={onKeyDown} role="tree" aria-label="Groups and channels">
        {!rows.length && <div className="gt-empty">{searching ? "Nothing matches." : "No groups."}</div>}
        {rows.map(r => {
          const state: Check = r.k === "c" ? countryCheck(r.country) : r.k === "g" ? groupCheck(r.group) : r.group.hidden || r.ch.hidden ? "off" : "on";
          const label = r.k === "c" ? r.country.label : r.k === "g" ? r.group.dn : r.ch.dn;
          const isDrop = drop?.id === r.id;
          return (
            <div
              key={r.id}
              data-row={r.id}
              role="treeitem"
              tabIndex={r.id === current ? 0 : -1}
              onFocus={() => setSel(r.id)}
              aria-selected={sel === r.id}
              aria-level={r.depth + 1}
              aria-expanded={r.k === "h" ? undefined : r.open}
              className={cx("gt-row", `d${r.depth}`, state === "off" && "off", sel === r.id && "sel", isDrop && (drop.after ? "drop-after" : "drop-before"))}
              style={{ ["--d" as string]: r.depth }}
              onClick={() => {
                focusRow(r.id);
                if (r.k !== "h") toggleOpen(r);
              }}
            >
              <span className="gt-grip" title="Drag to reorder (or Alt + ↑ ↓)" onPointerDown={e => grab(e, r)} onClick={e => e.stopPropagation()}>
                <Icon id="grip" sm />
              </span>
              <span className={cx("gt-caret", r.k === "h" ? "leaf" : r.open && "open")} aria-hidden="true">
                <Icon id="down" />
              </span>
              <Checkbox
                state={state}
                label={`${state === "on" ? "Hide" : "Show"} ${label}`}
                onToggle={() => {
                  focusRow(r.id);
                  toggleRow(r);
                }}
              />
              {r.k === "c" && r.country.label !== r.country.cc && <span className="flag">{r.country.cc || "··"}</span>}
              {r.k === "h" && <span className="gt-num">{r.ch.num}</span>}
              <span className="gt-label">{label}</span>
              {r.k === "h" && r.ch.quality && <span className={cx("badge q", r.ch.quality === "4K" && "k4")}>{r.ch.quality}</span>}
              {r.k === "c" && (
                <span className={cx("gt-count", state === "part" && "part")}>
                  {r.country.groups.reduce((a, g) => a + (g.hidden ? 0 : g.count), 0)}/{r.country.groups.reduce((a, g) => a + g.total, 0)}
                </span>
              )}
              {r.k === "g" && (
                <span className={cx("gt-count", state === "part" && "part")}>
                  {r.group.hidden ? 0 : r.group.count}/{r.group.total}
                </span>
              )}
            </div>
          );
        })}
        {hits && hits.length >= 400 && <div className="gt-empty">Showing the first 400 matching channels. Type more to narrow it down.</div>}
      </div>
      <div className="gt-foot">
        <span>Tick or untick to show or hide · drag the grip to reorder · changes apply right away</span>
        <span>
          <kbd>↑↓</kbd> <kbd>←→</kbd> browse · <kbd>Space</kbd> ticks · <kbd>Alt</kbd> <kbd>↑↓</kbd> moves the row
        </span>
      </div>
    </div>
  );
}
