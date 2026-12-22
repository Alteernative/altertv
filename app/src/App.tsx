import { useEffect, useState } from "react";
import { cancelRecordingWarning, init, setTheme, setView, toast } from "./actions";
import { Icon } from "./components/Icon";
import { LiveView } from "./components/LiveView";
import { Player } from "./components/Player";
import { RecordingsView } from "./components/RecordingsView";
import { Search } from "./components/Search";
import { Settings } from "./components/Settings";
import { Detail, VodView } from "./components/VodView";
import { onKeyDown } from "./keys";
import { initSidebar, sidebarHover } from "./sidebar";
import { set, useStore, type View } from "./store";
import { THEMES } from "./themes";
import { cx, errText } from "./util";
import { useVideoPlacement } from "./video";

const NAV: { view: View; icon: string; label: string; key: string }[] = [
  { view: "live", icon: "tv", label: "Live TV", key: "L" },
  { view: "movies", icon: "film", label: "Movies", key: "M" },
  { view: "series", icon: "layers", label: "Series", key: "S" },
  { view: "recordings", icon: "record", label: "Recordings", key: "D" },
  { view: "guide", icon: "guide", label: "TV Guide", key: "G" },
];

function Rail() {
  const view = useStore(s => s.view);
  const rec = useStore(s => s.activeRec != null);
  const recPaused = useStore(s => s.recPaused);
  return (
    <nav className="rail" aria-label="Main" onMouseEnter={() => sidebarHover(true)} onMouseLeave={() => sidebarHover(false)}>
      <div className={cx("brand", rec && "rec", rec && recPaused && "paused")} aria-label={rec ? "AlterTV, recording" : "AlterTV"} title={rec ? (recPaused ? "Recording paused" : "Recording") : undefined}>
        <svg className="brand-mark" viewBox="0 0 24 24" aria-hidden="true">
          <path className="brand-a" fillRule="evenodd" d="M1 22 7 2.5h4L17 22h-3.8l-1.3-4H6.1l-1.3 4H1Zm6.1-7.2h3.8L9 8.6 7.1 14.8Z" />
          <rect className="brand-dot" x="18.5" y="1" width="4.5" height="4.5" />
        </svg>
        <span className="brand-name" aria-hidden="true">Alter<b>TV</b></span>
      </div>
      <button className="nav" onClick={() => set({ search: true })}><Icon id="search" /><span>Search</span><kbd>/</kbd></button>
      {NAV.map(n => (
        <button key={n.view} className={cx("nav", view === n.view && "on")} onClick={() => setView(n.view)}>
          <Icon id={n.icon} /><span>{n.label}</span><kbd>{n.key}</kbd>
        </button>
      ))}
      <div className="rail-spacer" />
      <button className={cx("nav", view === "settings" && "on")} onClick={() => setView("settings")}>
        <Icon id="sliders" /><span>Settings</span><kbd>,</kbd>
      </button>
    </nav>
  );
}

function Hints() {
  const view = useStore(s => s.view);
  const theme = useStore(s => s.theme);
  const pop = useStore(s => s.themePop);
  const upd = useStore(s => s.upd);
  const pill = !!upd.info && (upd.state === "available" || upd.state === "downloading" || upd.state === "installing") && view !== "settings";
  const h: Record<View, React.ReactNode> = {
    live: <><span><kbd>↑↓←→</kbd>navigate</span><span><kbd>Enter</kbd>watch / catchup / remind</span><span><kbd>F</kbd>favourite</span><span><kbd>/</kbd>search</span><span><kbd>Esc</kbd>stop</span><span><kbd>L G M S ,</kbd>views</span></>,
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
        {pill && (
          <button className="upd-pill" title="Open Settings to install the update" onClick={() => setView("settings")}>
            <Icon id="refresh" sm /> Update {upd.info?.version}
          </button>
        )}
        <span className={cx("r", pill && "after-pill")}><kbd>T</kbd>theme</span>
        <button className="theme-btn" title="Switch theme (T)" onClick={() => set({ themePop: !pop })}>
          <i />{THEMES.find(t => t.id === theme)?.name}
        </button>
      </div>
      {pop && (
        <div className="theme-pop">
          {THEMES.map((t, i) => (
            <button key={t.id} className={cx(t.id === theme && "on")} onClick={() => setTheme(t.id)}>
              <span className="sw4">{t.sw.map(c => <i key={c} style={{ background: c }} />)}</span>
              <span><b>{t.name}</b><small>{t.desc}</small></span>
              <kbd>{i + 1}</kbd>
            </button>
          ))}
        </div>
      )}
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
    initSidebar();
    init().catch(e => toast(`Start-up failed: ${errText(e)}`));
    const kd = (e: KeyboardEvent) => onKeyDown(e);
    const click = (e: MouseEvent) => {
      const t = e.target as HTMLElement;
      if (!t.closest(".ctx")) set({ menu: null });
      if (!t.closest(".theme-pop") && !t.closest(".theme-btn")) set({ themePop: false });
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

