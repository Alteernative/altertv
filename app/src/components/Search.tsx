import { useEffect, useMemo, useRef, useState } from "react";
import { api, type Channel, type Hit, type SearchResults, type VodItem } from "../api";
import { loadChannels, openSettingsAt, safely, setView, tune, userMoved } from "../actions";
import { openDetail, openVodView } from "../vod";
import { requestScrollToSelection } from "../scroll";
import { get, set, useStore } from "../store";
import { cx, errText, fmt, fmtDay, fold, latest } from "../util";
import { Icon, Img, Logo } from "./Icon";

const TITLES: Record<string, string> = { channels: "Channels", groups: "Groups", now: "On now", upcoming: "Upcoming", catchup: "Catchup" };

function Hl({ text, q }: { text: string; q: string }) {
  const n = fold(text);
  const words = fold(q).split(/\s+/).filter(Boolean);
  for (const w of words) {
    const i = n.indexOf(w);
    if (i >= 0) {
      return (
        <>
          {text.slice(0, i)}
          <mark>{text.slice(i, i + w.length)}</mark>
          {text.slice(i + w.length)}
        </>
      );
    }
  }
  return <>{text}</>;
}

type SHit = Hit | { type: "vod"; item: VodItem };

function hitKey(h: SHit) {
  if (h.type === "vod") return `vod:${h.item.kind}:${h.item.sourceId}:${h.item.id}`;
  if (h.type === "group") return `group:${h.id}`;
  if (h.type === "channel") return `channel:${h.channel.id}`;
  return `programme:${h.channel.id}:${h.prog[0]}`;
}

const hits = latest();

async function openHit(h: SHit) {
  const current = hits.begin();
  set({ search: false });
  if (h.type === "vod") {
    const kind = h.item.kind;
    await openVodView(kind);
    if (!current() || get().view !== (kind === "movie" ? "movies" : "series") || get().vod.kind !== kind) return;
    await openDetail(h.item);
    return;
  }
  if (get().view !== "live") setView("live");
  set({ zone: "grid" });
  userMoved();
  if (h.type === "group") {
    await loadChannels({ kind: "group", id: h.id });
    return;
  }
  const c: Channel = h.channel;
  const ft = h.type === "programme" ? h.prog[1] + 1 : get().now;
  const progId = h.type === "programme" ? h.prog[0] : null;
  if (c.group != null) {
    if (!(await loadChannels({ kind: "group", id: c.group }, { ft, select: c, progId, scroll: "programme" }))) return;
  } else {
    requestScrollToSelection();
    set({ row: Math.max(0, get().channels.findIndex(x => x.id === c.id)), ft, progId });
  }
  if (h.type === "channel" && current()) await tune(c);
}

export function Search() {
  const open = useStore(s => s.search);
  const now = useStore(s => s.now);
  const channels = useStore(s => s.channels);
  const [q, setQ] = useState("");
  const searchCc = useStore(s => s.searchCc);
  const [pick, setCc] = useState("");
  // A country removed in Settings stops filtering, instead of filtering with no button lit.
  const cc = searchCc.includes(pick) ? pick : "";
  const [res, setRes] = useState<SearchResults | null>(null);
  const [vodHits, setVodHits] = useState<VodItem[]>([]);
  const [vodErr, setVodErr] = useState<string | null>(null);
  const [err, setErr] = useState<string | null>(null);
  const [kf, setKf] = useState(0);
  const [recent, setRecent] = useState<Channel[]>([]);
  const [favs, setFavs] = useState<Channel[]>([]);
  const inp = useRef<HTMLInputElement>(null);
  const box = useRef<HTMLDivElement>(null);
  const seq = useRef(0);

  useEffect(() => {
    if (!open) return;
    inp.current?.focus();
    inp.current?.select();
    api.channels({ kind: "recent" }).then(r => setRecent(r.slice(0, 5)), e => setErr(errText(e)));
    api.channels({ kind: "favourites" }).then(r => setFavs(r.slice(0, 6)), e => setErr(errText(e)));
  }, [open]);

  useEffect(() => {
    if (!open) return;
    const id = ++seq.current;
    const t = window.setTimeout(() => {
      if (!q.trim()) {
        setRes(null);
        setVodHits([]);
        setVodErr(null);
        return;
      }
      api.searchVod(q).then(
        v => {
          if (id !== seq.current) return;
          setVodHits(v);
          setVodErr(null);
        },
        e => {
          if (id !== seq.current) return;
          setVodHits([]);
          setVodErr(errText(e));
        },
      );
      api.search(q, cc, now).then(
        r => {
          if (id === seq.current) {
            setRes(r);
            setErr(null);
            setKf(0);
          }
        },
        e => {
          if (id === seq.current) setErr(errText(e));
        },
      );
    }, 70);
    return () => clearTimeout(t);
  }, [q, cc, open]);

  const sections = useMemo(() => {
    if (q.trim()) {
      const out: { title: string; total: number; more: boolean; items: SHit[] }[] =
        res?.sections.map(s => ({ title: s.fuzzy ? "Channels · did you mean" : TITLES[s.kind], total: s.total, more: s.more, items: s.items as SHit[] })) ?? [];
      if (vodHits.length) out.push({ title: "Movies & series", total: vodHits.length, more: false, items: vodHits.map(item => ({ type: "vod" as const, item })) });
      return out;
    }
    return [
      { title: "Recent", total: recent.length, more: false, items: recent.map(c => ({ type: "channel" as const, channel: c, now: null })) },
      { title: "Favourites", total: favs.length, more: false, items: favs.map(c => ({ type: "channel" as const, channel: c, now: null })) },
    ].filter(s => s.items.length);
  }, [q, res, recent, favs, vodHits]);
  const flat = sections.flatMap(s => s.items);

  useEffect(() => {
    box.current?.querySelector(".sr.kf")?.scrollIntoView({ block: "nearest" });
  }, [kf]);

  if (!open) return null;

  const onKey = (e: React.KeyboardEvent) => {
    if (e.key === "Escape") {
      e.preventDefault();
      set({ search: false });
    } else if (e.key === "ArrowDown") {
      e.preventDefault();
      setKf(k => Math.min(flat.length - 1, k + 1));
    } else if (e.key === "ArrowUp") {
      e.preventDefault();
      setKf(k => Math.max(0, k - 1));
    } else if (e.key === "Tab") {
      e.preventDefault();
      let i = 0;
      const starts = sections.map(s => {
        const st = i;
        i += s.items.length;
        return st;
      });
      setKf(k => starts.find(s => s > k) ?? starts[0] ?? 0);
    } else if (e.key === "Enter") {
      e.preventDefault();
      if (flat[kf]) safely(openHit, flat[kf]);
    }
  };

  let idx = 0;
  return (
    <div className="search" onMouseDown={e => e.target === e.currentTarget && set({ search: false })}>
      <div className="sbox" role="dialog" aria-label="Search" ref={box}>
        <div className="sin">
          <Icon id="search" />
          <input ref={inp} value={q} onChange={e => setQ(e.target.value)} onKeyDown={onKey} placeholder="Search channels, programmes, movies, series…" autoComplete="off" spellCheck={false} />
          <kbd>Esc</kbd>
        </div>
        <div className="sfil">
          {["", ...searchCc].map(c => (
            <button key={c} className={cx("chip", cc === c && "on")} onClick={() => { setCc(c); inp.current?.focus(); }}>
              {c || "All countries"}
            </button>
          ))}
          <button className="chip cc-edit" title="Choose the countries shown here" onClick={() => { set({ search: false }); openSettingsAt("set-search"); }}>
            <Icon id="sliders" sm /> Edit
          </button>
        </div>
        <div className="sres">
          {err && <div className="empty-s">{err}</div>}
          {vodErr && q.trim() && <div className="empty-s">Movies &amp; series: {vodErr}</div>}
          {!err && q.trim() && res && !sections.length && <div className="empty-s">No results for “{q}”</div>}
          {sections.map(s => (
            <div key={s.title}>
              <h5>
                {s.title}
                {s.total > s.items.length && <span>· {s.more ? `${s.total}+` : s.total} results</span>}
              </h5>
              {s.items.map(h => {
                const i = idx++;
                return <Row key={hitKey(h)} h={h} kf={i === kf} q={q} now={now} onOpen={() => safely(openHit, h)} />;
              })}
            </div>
          ))}
        </div>
        <div className="sfoot">
          <span><kbd>↑</kbd><kbd>↓</kbd> navigate</span>
          <span><kbd>Enter</kbd> open</span>
          <span><kbd>Tab</kbd> next section</span>
          <span className="tm">{res && q.trim() ? `${flat.length} shown · ${res.ms.toFixed(1)} ms (SQLite)` : channels.length ? "Type to search" : ""}</span>
        </div>
      </div>
    </div>
  );
}

function Row({ h, kf, q, now, onOpen }: { h: SHit; kf: boolean; q: string; now: number; onOpen: () => void }) {
  if (h.type === "vod") {
    const it = h.item;
    return (
      <button className={cx("sr vod-sr", kf && "kf")} onClick={onOpen}>
        <Img className="logo" src={it.poster} fallback={<span className="gi"><Icon id={it.kind === "movie" ? "film" : "layers"} sm /></span>} />
        <span style={{ minWidth: 0 }}><b><Hl text={it.title} q={q} /></b><small>{[it.kind === "movie" ? "Movie" : "Series", it.year, it.genre?.split(",")[0]].filter(Boolean).join(" · ")}</small></span>
        <span className="r">{it.quality && <span className="badge q">{it.quality}</span>}{it.cc && <span className="flag">{it.cc}</span>}</span>
      </button>
    );
  }
  if (h.type === "group") {
    return (
      <button className={cx("sr", kf && "kf")} onClick={onOpen}>
        <span className="gi"><Icon id="folder" sm /></span>
        <span><b><Hl text={h.dn} q={q} /></b><small>{h.count} channels</small></span>
        <span className="r"><span className="flag">{h.cc}</span></span>
      </button>
    );
  }
  if (h.type === "channel") {
    const c = h.channel;
    return (
      <button className={cx("sr", kf && "kf")} onClick={onOpen}>
        <Logo c={c} />
        <span style={{ minWidth: 0 }}><b><Hl text={c.dn} q={q} /></b><small>{h.now ? `Now: ${h.now[3]}` : c.name}</small></span>
        <span className="r">{c.q && <span className="badge q">{c.q}</span>}{c.cc && <span className="flag">{c.cc}</span>}{c.num}</span>
      </button>
    );
  }
  const { channel: c, prog: p, alts } = h;
  const live = p[1] <= now && now < p[2];
  return (
    <button className={cx("sr", kf && "kf")} onClick={onOpen}>
      <Logo c={c} />
      <span style={{ minWidth: 0 }}>
        <b><Hl text={p[3]} q={q} /></b>
        <small>{c.dn}{c.q ? ` ${c.q}` : ""}{alts ? ` +${alts} more` : ""} · {fmt(p[1])} – {fmt(p[2])}</small>
      </span>
      <span className="r">
        {live ? <span className="badge live">Live</span> : p[1] > now ? `${fmtDay(p[1]) === fmtDay(now) ? "" : fmtDay(p[1]) + " "}${fmt(p[1])}` : <span className="badge catch"><Icon id="catchup" sm /> {fmtDay(p[1])} {fmt(p[1])}</span>}
      </span>
    </button>
  );
}
