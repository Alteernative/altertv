import { useEffect, useState } from "react";
import { cancelRecordingWarning, init, jobAmount, jobFraction, openUpdates, refreshConnections, refreshJob, safely, setView, toast, togglePauseRefresh, updateNow } from "./actions";
import { Icon } from "./components/Icon";
import { LiveView } from "./components/LiveView";
import { Player } from "./components/Player";
import { RecordingsView } from "./components/RecordingsView";
import { Search } from "./components/Search";
import { Settings } from "./components/Settings";
import { ShortcutsDialog } from "./components/Shortcuts";
import { Detail, VodView } from "./components/VodView";
import { onKeyDown } from "./keys";
import { toggleSidebar, useSidebarOpen } from "./sidebar";
import { set, subscribe, get, updatePending, updatePercent, useStore, type State, type UpdateUI, type View } from "./store";
import { cx, errText, fmt } from "./util";
import { useVideoPlacement } from "./video";

// The keys (L, M, S, D, /, ,) are listed in Settings › Keyboard shortcuts, not in the sidebar.
const NAV: { view: View; icon: string; label: string }[] = [
  { view: "live", icon: "tv", label: "Live TV" },
  { view: "movies", icon: "film", label: "Movies" },
  { view: "series", icon: "layers", label: "Series" },
  { view: "recordings", icon: "record", label: "Recordings" },
];

const VIEW_LABEL: Record<View, string> = { live: "Live TV", movies: "Movies", series: "Series", recordings: "Recordings", settings: "Settings" };

function RailTip({ tip }: { tip: { label: string; top: number } | null }) {
  if (!tip) return null;
  return <div className="rail-tip" style={{ top: tip.top }}>{tip.label}</div>;
}

function TopBar() {
  const view = useStore(s => s.view);
  const open = useSidebarOpen();
  useConnections();
  const crumb = useStore(s => {
    if (s.view === "live") {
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
      <button className="sb-trigger" onClick={toggleSidebar} aria-expanded={open} aria-label={open ? "Collapse the sidebar" : "Expand the sidebar"} title={`${open ? "Collapse" : "Expand"} the sidebar`}>
        <Icon id="panel" />
      </button>
      <span className="topbar-sep" />
      <nav className="crumb" aria-label="Location">
        {crumb ? <span>{VIEW_LABEL[view]}</span> : <b>{VIEW_LABEL[view]}</b>}
        {crumb && <><i aria-hidden="true">›</i><b>{crumb}</b></>}
      </nav>
      <RefreshStatus />
      <ConnectionCounter />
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
      <button className="rail-edge" tabIndex={-1} aria-hidden="true" data-tip={open ? undefined : "Expand the sidebar"} title={open ? "Collapse the sidebar" : undefined} onClick={toggleSidebar} />
      <div className={cx("brand", rec && "rec", rec && recPaused && "paused")} aria-label={rec ? "AlterTV, recording" : "AlterTV"} title={rec ? (recPaused ? "Recording paused" : "Recording") : undefined}>
        <svg className="brand-mark" viewBox="0 0 24 24" aria-hidden="true">
          <path className="brand-a" fillRule="evenodd" d="M1 22 7 2.5h4L17 22h-3.8l-1.3-4H6.1l-1.3 4H1Zm6.1-7.2h3.8L9 8.6 7.1 14.8Z" />
          <rect className="brand-dot" x="18.5" y="1" width="4.5" height="4.5" />
        </svg>
        <span className="brand-name" aria-hidden="true">Alter<b>TV</b></span>
      </div>
      <button className="nav" data-tip="Search" onClick={() => set({ search: true })}><Icon id="search" /><span>Search</span></button>
      {NAV.map(n => (
        <button key={n.view} className={cx("nav", view === n.view && "on")} data-tip={n.label} onClick={() => setView(n.view)}>
          <Icon id={n.icon} /><span>{n.label}</span>
        </button>
      ))}
      <div className="rail-spacer" />
      <button
        className={cx("nav", view === "settings" && "on")}
        data-tip={upd ? `Settings\n${upd.tip}` : "Settings"}
        aria-label={upd ? `Settings, ${upd.tip}` : undefined}
        onClick={() => (upd ? openUpdates() : setView("settings"))}
      >
        <span className="nav-ic"><Icon id="sliders" />{upd && <i className="upd-dot" />}</span>
        <span>Settings</span>
        {upd && <span className="upd-tag">{upd.tag}</span>}
      </button>
    </nav>
  );
}

function RefreshStatus() {
  const sources = useStore(s => s.sources);
  const importing = useStore(s => s.importing);
  const job = refreshJob({ sources, importing });
  if (job) {
    const text = job.p?.message ?? "Starting the update";
    const frac = jobFraction(job.p);
    const amount = jobAmount(job.p);
    return (
      <div className="refresh-st" role="status">
        <div className={cx("rs-box", job.paused && "paused")}>
          <span className="rs-l1">
            <span className="rs-t">{job.paused ? `Paused · ${text}` : text}</span>
            {amount && <span className="rs-n">{amount}</span>}
          </span>
          {frac !== null && <span className="rs-bar"><i style={{ width: `${(frac * 100).toFixed(1)}%` }} /></span>}
        </div>
        {(job.paused || job.p?.download) && (
          <button className="rs-btn" onClick={() => safely(togglePauseRefresh, job)} aria-label={job.paused ? "Resume the download" : "Pause the download"} title={job.paused ? "Resume the download" : "Pause the download"}>
            <Icon id={job.paused ? "play" : "pause"} sm />
          </button>
        )}
      </div>
    );
  }
  const failed = sources.find(x => x.auto.error && x.auto.retryAt);
  if (failed) {
    return (
      <div className="refresh-st" role="status">
        <div className="rs-box bad" title={failed.auto.error ?? ""}>
          <span className="rs-l1">
            <span className="rs-t">Update failed</span>
            <span className="rs-n">next try {fmt(failed.auto.retryAt ?? 0)}</span>
          </span>
        </div>
        <button className="rs-act" onClick={() => safely(updateNow, failed.id)}>Try again</button>
      </div>
    );
  }
  return null;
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
      onClick={() => refreshConnections(true, true)}
    >
      <b>{cons.active} / {cons.max}</b> Connections in use{who}
    </button>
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
            safely(it.run);
          }}
        >
          {it.label}
        </button>
      ))}
    </div>
  );
}

type RecWarn = NonNullable<State["recWarn"]>;

const secondsLeft = (w: RecWarn) => Math.max(0, Math.ceil(w.seconds - (Date.now() - w.at) / 1000));

function RecordingBanner() {
  const w = useStore(s => s.recWarn);
  return w ? <RecordingCountdown key={`${w.id}:${w.at}`} w={w} /> : null;
}

function RecordingCountdown({ w }: { w: RecWarn }) {
  const [left, setLeft] = useState(() => secondsLeft(w));
  useEffect(() => {
    const t = window.setInterval(() => {
      const l = secondsLeft(w);
      if (l <= 0) set({ recWarn: null });
      setLeft(l);
    }, 250);
    return () => clearInterval(t);
  }, [w]);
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
          {view === "settings" ? <Settings /> : view === "recordings" ? <RecordingsView /> : view === "movies" || view === "series" ? <VodView /> : <LiveView />}
        </main>
      </div>
      <Detail />
      <Player />
      <Search />
      <ContextMenu />
      <RecordingBanner />
      <Toast />
      <ShortcutsDialog />
    </>
  );
}

