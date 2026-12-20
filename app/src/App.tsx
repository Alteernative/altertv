import { useEffect } from "react";
import { init, setTheme, setView, toast } from "./actions";
import { Icon } from "./components/Icon";
import { LiveView } from "./components/LiveView";
import { Player } from "./components/Player";
import { Search } from "./components/Search";
import { Settings } from "./components/Settings";
import { Detail, VodView } from "./components/VodView";
import { onKeyDown } from "./keys";
import { set, useStore, type View } from "./store";
import { THEMES } from "./themes";
import { cx, errText } from "./util";
import { useVideoPlacement } from "./video";

const NAV: { view: View; icon: string; label: string; key: string }[] = [
  { view: "live", icon: "tv", label: "Live TV", key: "L" },
  { view: "guide", icon: "guide", label: "TV Guide", key: "G" },
  { view: "movies", icon: "film", label: "Movies", key: "M" },
  { view: "series", icon: "layers", label: "Series", key: "S" },
];

function Rail() {
  const view = useStore(s => s.view);
  return (
    <nav className="rail" aria-label="Main">
      <div className="brand" aria-hidden="true"><span className="brand-dot" /></div>
      {NAV.map(n => (
        <button key={n.view} className={cx("nav", view === n.view && "on")} onClick={() => setView(n.view)}>
          <Icon id={n.icon} /><span>{n.label}</span><kbd>{n.key}</kbd>
        </button>
      ))}
      <button className="nav" onClick={() => set({ search: true })}><Icon id="search" /><span>Search</span><kbd>/</kbd></button>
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
  const h: Record<View, React.ReactNode> = {
    live: <><span><kbd>↑↓←→</kbd>navigate</span><span><kbd>Enter</kbd>watch / catchup / remind</span><span><kbd>F</kbd>favourite</span><span><kbd>/</kbd>search</span><span><kbd>PgUp</kbd><kbd>PgDn</kbd>page</span><span><kbd>L G ,</kbd>views</span></>,
    guide: <><span><kbd>↑↓←→</kbd>navigate</span><span><kbd>Enter</kbd>watch full screen</span><span><kbd>F</kbd>favourite</span><span><kbd>/</kbd>search</span></>,
    movies: <><span><kbd>↑↓←→</kbd>browse</span><span><kbd>Enter</kbd>open</span><span><kbd>Esc</kbd>back</span><span><kbd>/</kbd>search</span><span><kbd>L G M S</kbd>views</span></>,
    series: <><span><kbd>↑↓←→</kbd>browse</span><span><kbd>Enter</kbd>open</span><span><kbd>Esc</kbd>back</span><span><kbd>/</kbd>search</span><span><kbd>L G M S</kbd>views</span></>,
    settings: <span>Theme and density apply immediately</span>,
  };
  return (
    <>
      <div className="hints">
        {h[view]}
        <span className="r"><kbd>T</kbd>theme</span>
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
          {view === "settings" ? <Settings /> : view === "movies" || view === "series" ? <VodView /> : <LiveView guide={view === "guide"} />}
        </main>
      </div>
      <Detail />
      <Player />
      <Search />
      <ContextMenu />
      <Toast />
      <Hints />
    </>
  );
}

