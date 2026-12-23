import { useEffect, useState } from "react";
import { cancelRecordingWarning, init, openUpdates, refreshConnections, setView, toast } from "./actions";
import { Icon } from "./components/Icon";
import { LiveView } from "./components/LiveView";
import { Player } from "./components/Player";
import { RecordingsView } from "./components/RecordingsView";
import { Search } from "./components/Search";
import { Settings } from "./components/Settings";
import { Detail, VodView } from "./components/VodView";
import { onKeyDown } from "./keys";
import { toggleSidebar, useSidebarOpen } from "./sidebar";
import { set, subscribe, get, updatePending, updatePercent, useStore, type UpdateUI, type View } from "./store";
import { cx, errText } from "./util";
import { useVideoPlacement } from "./video";

const NAV: { view: View; icon: string; label: string; key: string }[] = [
  { view: "live", icon: "tv", label: "Live TV", key: "L" },
  { view: "movies", icon: "film", label: "Movies", key: "M" },
  { view: "series", icon: "layers", label: "Series", key: "S" },
  { view: "recordings", icon: "record", label: "Recordings", key: "D" },
  { view: "guide", icon: "guide", label: "TV Guide", key: "G" },
];

const VIEW_LABEL: Record<View, string> = { live: "Live TV", guide: "TV Guide", movies: "Movies", series: "Series", recordings: "Recordings", settings: "Settings" };

function RailTip({ tip }: { tip: { label: string; top: number } | null }) {
  if (!tip) return null;
  return <div className="rail-tip" style={{ top: tip.top }}>{tip.label}</div>;
}

function TopBar() {
  const view = useStore(s => s.view);
  const open = useSidebarOpen();
  const crumb = useStore(s => {
    if (s.view === "live" || s.view === "guide") {
      const g = s.group;
      if (g.kind === "favourites") return "Favourites";
      if (g.kind === "recent") return "Recently watched";
      if (g.kind === "reminders") return "Reminders";
      return s.groups?.groups.find(x => x.id === g.id)?.dn ?? "";
    }
    if (s.view === "movies" || s.view === "series") {
      const c = s.vod.cat;
      return c ? (s.vod.cats.find(x => x.sourceId === c.sourceId && x.id === c.id)?.dn ?? "") : "";
    }
    return "";
  });
  return (
    <header className="topbar">
      <button className="sb-trigger" onClick={toggleSidebar} aria-expanded={open} aria-label={open ? "Collapse the sidebar" : "Expand the sidebar"} title={`${open ? "Collapse" : "Expand"} the sidebar (B)`}>
        <Icon id="panel" />
      </button>
      <span className="topbar-sep" />
      <nav className="crumb" aria-label="Location">
        {crumb ? <span>{VIEW_LABEL[view]}</span> : <b>{VIEW_LABEL[view]}</b>}
        {crumb && <><i aria-hidden="true">›</i><b>{crumb}</b></>}
      </nav>
    </header>
  );
}

/** What the update hint on Settings says: the short tag and the tooltip line. */
function updateHint(u: UpdateUI): { tag: string; tip: string } | null {
  if (!updatePending(u)) return null;
  const v = u.info?.version ?? "";
  if (u.state === "installing") return { tag: "Installing", tip: `Installing ${v}…` };
  if (u.state === "downloading") {
    const pct = updatePercent(u);
    return pct === null ? { tag: "Updating", tip: `Downloading ${v}…` } : { tag: `${pct}%`, tip: `Downloading ${v}… ${pct}%` };
  }
  return { tag: "Update", tip: `Update to ${v}` };
}

function Rail() {
  const view = useStore(s => s.view);
  const upd = updateHint(useStore(s => s.upd));
  const rec = useStore(s => s.activeRec != null);
  const recPaused = useStore(s => s.recPaused);
  const open = useSidebarOpen();
  const [tip, setTip] = useState<{ label: string; top: number } | null>(null);
  const hover = (e: React.MouseEvent) => {
    if (open) return setTip(null);
    const b = (e.target as HTMLElement).closest<HTMLElement>("[data-tip]");
    if (!b) return setTip(null);
    const r = b.getBoundingClientRect();
    setTip({ label: b.dataset.tip ?? "", top: r.top + r.height / 2 });
  };
  return (
    <nav className="rail" aria-label="Main" onMouseOver={hover} onMouseLeave={() => setTip(null)}>
      <RailTip tip={open ? null : tip} />
      <button className="rail-edge" tabIndex={-1} aria-hidden="true" data-tip={open ? undefined : "Expand the sidebar (B)"} title={open ? "Collapse the sidebar (B)" : undefined} onClick={toggleSidebar} />
      <div className={cx("brand", rec && "rec", rec && recPaused && "paused")} aria-label={rec ? "AlterTV, recording" : "AlterTV"} title={rec ? (recPaused ? "Recording paused" : "Recording") : undefined}>
        <svg className="brand-mark" viewBox="0 0 24 24" aria-hidden="true">
          <path className="brand-a" fillRule="evenodd" d="M1 22 7 2.5h4L17 22h-3.8l-1.3-4H6.1l-1.3 4H1Zm6.1-7.2h3.8L9 8.6 7.1 14.8Z" />
          <rect className="brand-dot" x="18.5" y="1" width="4.5" height="4.5" />
        </svg>
        <span className="brand-name" aria-hidden="true">Alter<b>TV</b></span>
      </div>
      <button className="nav" data-tip="Search  /" onClick={() => set({ search: true })}><Icon id="search" /><span>Search</span><kbd>/</kbd></button>
      {NAV.map(n => (
        <button key={n.view} className={cx("nav", view === n.view && "on")} data-tip={`${n.label}  ${n.key}`} onClick={() => setView(n.view)}>
          <Icon id={n.icon} /><span>{n.label}</span><kbd>{n.key}</kbd>
        </button>
      ))}
      <div className="rail-spacer" />
      <button
        className={cx("nav", view === "settings" && "on")}
        data-tip={upd ? `Settings  ,\n${upd.tip}` : "Settings  ,"}
        aria-label={upd ? `Settings, ${upd.tip}` : undefined}
        onClick={() => (upd ? openUpdates() : setView("settings"))}
      >
        <span className="nav-ic"><Icon id="sliders" />{upd && <i className="upd-dot" />}</span>
        <span>Settings</span>
        {upd ? <span className="upd-tag">{upd.tag}</span> : <kbd>,</kbd>}
      </button>
    </nav>
  );
}

const CONS_EVERY_MS = 5 * 60 * 1000;
const CONS_AFTER_CHANGE_MS = 6000;

function useConnections() {
  useEffect(() => {
    refreshConnections(false);
    const every = window.setInterval(() => {
      if (!document.hidden) refreshConnections(false);
    }, CONS_EVERY_MS);
    let last = "";
    let soon = 0;
    const unsub = subscribe(() => {
      const s = get();
      const sig = `${s.playState}|${s.playing?.id ?? ""}|${s.player ? 1 : 0}|${s.sources.length}`;
      if (sig === last) return;
      last = sig;
      clearTimeout(soon);
      soon = window.setTimeout(() => refreshConnections(true), CONS_AFTER_CHANGE_MS);
    });
    return () => {
      clearInterval(every);
      clearTimeout(soon);
      unsub();
    };
  }, []);
}

function ConnectionCounter() {
  const cons = useStore(s => s.cons);
  if (!cons) return null;
  const full = cons.max > 0 && cons.active >= cons.max;
  const who = cons.thisDevice ? " (this device)" : full ? (cons.recentOwn ? " (maybe your last stream)" : " (another device)") : "";
  return (
    <button
      className={cx("cons-pill", full && !cons.thisDevice && !cons.recentOwn && "full")}
      title="Connections in use on your account, according to your provider; it can take a minute to update. Click to check again."
      onClick={() => refreshConnections(true)}
    >
      <b>{cons.active} / {cons.max}</b> Connections in use{who}
    </button>
  );
}

function Hints() {
  const view = useStore(s => s.view);
  useConnections();
  const h: Record<View, React.ReactNode> = {
    live: <><span><kbd>↑↓←→</kbd>navigate</span><span><kbd>Enter</kbd>watch / catchup / remind</span><span><kbd>F</kbd>favourite</span><span><kbd>/</kbd>search</span><span><kbd>Esc</kbd>stop</span><span><kbd>L G M S ,</kbd>views</span><span><kbd>B</kbd>sidebar</span></>,
    guide: <><span><kbd>↑↓←→</kbd>navigate</span><span><kbd>Enter</kbd>watch full screen</span><span><kbd>F</kbd>favourite</span><span><kbd>/</kbd>search</span></>,
    movies: <><span><kbd>↑↓←→</kbd>browse</span><span><kbd>Enter</kbd>open</span><span><kbd>Esc</kbd>back</span><span><kbd>/</kbd>search</span><span><kbd>L G M S</kbd>views</span></>,
    series: <><span><kbd>↑↓←→</kbd>browse</span><span><kbd>Enter</kbd>open</span><span><kbd>Esc</kbd>back</span><span><kbd>/</kbd>search</span><span><kbd>L G M S</kbd>views</span></>,
    recordings: <><span><kbd>↑↓</kbd>scroll</span><span><kbd>R</kbd>record while watching</span><span><kbd>L G M S D</kbd>views</span></>,
    settings: <span>Theme and density apply immediately</span>,
  };
  return (
    <>
      <div className="hints">
        {h[view]}
        <span className="r" />
        <ConnectionCounter />
      </div>
    </>
  );
}

function ContextMenu() {
  const menu = useStore(s => s.menu);
  if (!menu) return null;
  const x = Math.min(menu.x, window.innerWidth - 280);
  const y = Math.min(menu.y, window.innerHeight - 16 - menu.items.length * 38);
  return (
    <div className="ctx" style={{ left: x, top: y }} role="menu" onMouseDown={e => e.stopPropagation()}>
      {menu.items.map(it => (
        <button
          key={it.label}
          role="menuitem"
          className={cx(it.danger && "danger")}
          disabled={it.disabled}
          onClick={() => {
            set({ menu: null });
            it.run();
          }}
        >
          {it.label}
        </button>
      ))}
    </div>
  );
}

function RecordingBanner() {
  const w = useStore(s => s.recWarn);
  const [left, setLeft] = useState(0);
  useEffect(() => {
    if (!w) return;
    const tick = () => {
      const l = Math.ceil(w.seconds - (Date.now() - w.at) / 1000);
      if (l <= 0) set({ recWarn: null });
      setLeft(Math.max(0, l));
    };
    const first = window.setTimeout(tick, 0);
    const t = window.setInterval(tick, 250);
    return () => {
      clearTimeout(first);
      clearInterval(t);
    };
  }, [w]);
  if (!w) return null;
  return (
    <div className="rec-banner" role="alertdialog" aria-live="assertive">
      <span className="rec-dot" />
      <div>
        <b>Recording starts in {left} s</b>
        <small>{w.title} · {w.channel}. The app will switch to this channel and record it.</small>
      </div>
      <button className="btn sm" onClick={() => cancelRecordingWarning(w.id)}>Cancel recording</button>
      <button className="btn sm pri" onClick={() => set({ recWarn: null })}>Keep</button>
    </div>
  );
}

function Toast() {
  const t = useStore(s => s.toast);
  return <div className={cx("toast", t && "on")} role="status" aria-live="polite">{t?.text}</div>;
}

export default function App() {
  const view = useStore(s => s.view);
  useVideoPlacement();
  useEffect(() => {
    init().catch(e => toast(`Start-up failed: ${errText(e)}`));
    const kd = (e: KeyboardEvent) => onKeyDown(e);
    const click = (e: MouseEvent) => {
      const t = e.target as HTMLElement;
      if (!t.closest(".ctx")) set({ menu: null });
    };
    const ctx = (e: MouseEvent) => {
      const t = e.target as HTMLElement;
      if (!t.closest("input, textarea")) e.preventDefault();
    };
    window.addEventListener("keydown", kd);
    window.addEventListener("mousedown", click);
    window.addEventListener("contextmenu", ctx);
    return () => {
      window.removeEventListener("keydown", kd);
      window.removeEventListener("mousedown", click);
      window.removeEventListener("contextmenu", ctx);
    };
  }, []);
  return (
    <>
      <div id="app">
        <Rail />
        <main id="main">
          <TopBar />
          {view === "settings" ? <Settings /> : view === "recordings" ? <RecordingsView /> : view === "movies" || view === "series" ? <VodView /> : <LiveView guide={view === "guide"} />}
        </main>
      </div>
      <Detail />
      <Player />
      <Search />
      <ContextMenu />
      <RecordingBanner />
      <Toast />
      <Hints />
    </>
  );
}

