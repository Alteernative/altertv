import { useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { api, type Group, type GroupRef } from "../api";
import { BusyWait } from "./BusyWait";
import { groupMenu, guideRanOut, hasReminder, isPlayingCatchup, jobAmount, jobFraction, loadChannels, moveGroupTo, NO_PROG, openMenu, openPreviewFull, ranOutText, refreshJob, reminderMenu, renameGroup, safely, selected, showOf, sourceOf, stopPlayback, togglePauseRecording, toggleRecord, tune, userMoved } from "../actions";
import { startRowDrag } from "../drag";
import { nextAfter, progAt } from "../epg";
import { groupItems, statusOf } from "../keys";
import { sameGroup, set, upcomingReminders, useStore } from "../store";
import { cx, errText, fmt, fmtDay } from "../util";
import { EpgGrid } from "./EpgGrid";
import { Volume } from "./Player";
import { Icon, Logo } from "./Icon";

const descCache = new Map<number, string>();

function useDescription(id: number | undefined) {
  const [loaded, setLoaded] = useState<{ id: number; text: string } | null>(null);
  useEffect(() => {
    if (id == null || id === NO_PROG || descCache.has(id)) return;
    let live = true;
    const t = window.setTimeout(() => {
      api.programme(id).then(
        d => {
          descCache.set(id, d?.descr ?? "");
          if (live) setLoaded({ id, text: d?.descr ?? "" });
        },
        e => {
          if (live) setLoaded({ id, text: `Couldn't load the description: ${errText(e)}` });
        },
      );
    }, 90);
    return () => {
      live = false;
      clearTimeout(t);
    };
  }, [id]);
  if (id == null || id === NO_PROG) return null;
  return descCache.get(id) ?? (loaded?.id === id ? loaded.text : null);
}

function Preview() {
  const playing = useStore(s => s.playing);
  const playState = useStore(s => s.playState);
  const playError = useStore(s => s.playError);
  const now = useStore(s => s.now);
  const stats = useStore(s => s.stats);
  useStore(s => s.epgVersion);
  const catchup = useStore(s => (s.playingCatchup ? s.catchupShow : null));
  const title = playing ? (catchup ? catchup.title : progAt(playing, now)?.[3]) : undefined;
  const paused = stats?.props.pause === "yes";
  const pos = Number(stats?.props["time-pos"]) || 0;
  const dur = Number(stats?.props.duration) || (catchup ? catchup.stop - catchup.start : 0);
  const pct = catchup && dur > 0 ? Math.min(100, (pos / dur) * 100) : 0;
  return (
    <div className="preview-wrap">
      <div className="preview-mask" />
      <div
        id="video-hole"
        className={cx("preview", !playing && "empty")}
        title="Double-click for full screen"
        onDoubleClick={() => safely(openPreviewFull)}
      >
        {!playing ? (
          <div>
            <Icon id="tv" />
            <br />
            <br />
            Select a channel and press <kbd>Enter</kbd>
            <br />
            to start the preview
          </div>
        ) : (
          <>
            {playState === "opening" && <div className="state">Opening stream…</div>}
            {playState === "reconnecting" && <div className="state">{playError}</div>}
            {playState === "waiting" && <BusyWait onCancel={stopPlayback} />}
            {playState === "error" && <div className="state">{playError ?? "Playback failed"}</div>}
            <div className="pbar" onDoubleClick={e => e.stopPropagation()}>
              <div className="pbtns">
                <button className="icon-btn" tabIndex={-1} onClick={() => safely(api.command, "cycle", "pause")} aria-label={paused ? "Play" : "Pause"} title={paused ? "Play" : "Pause"}>
                  <Icon id={paused ? "play" : "pause"} sm />
                </button>
                <Volume compact />
              </div>
              <div className="pbtns">
                <button className="icon-btn" tabIndex={-1} onClick={() => safely(openPreviewFull)} aria-label="Full screen (Enter)" title="Full screen (Enter)">
                  <Icon id="max" sm />
                </button>
                <button className="icon-btn" tabIndex={-1} onClick={() => safely(stopPlayback)} aria-label="Stop (Esc)" title="Stop (Esc)">
                  <Icon id="x" sm />
                </button>
              </div>
            </div>
            {catchup && <div className="cu-prog" aria-hidden="true"><i style={{ width: `${pct}%` }} /></div>}
            <div className="ov">
              {catchup ? <span className="badge cu">↺ Catch-up</span> : playState === "waiting" ? <span className="badge wait">Waiting</span> : playState !== "error" && <span className="badge live">Live</span>}
              <b>
                {playing.num} {playing.dn}
              </b>
              <span className="muted">{title ?? ""}</span>
              {catchup && (
                <button className="golive-pv" tabIndex={-1} onClick={() => safely(tune, playing)} onDoubleClick={e => e.stopPropagation()} aria-label="Back to live (L)" title="Back to live (L)">
                  Live
                </button>
              )}
            </div>
          </>
        )}
      </div>
    </div>
  );
}

function Info() {
  const activeRec = useStore(s => s.activeRec);
  const recPaused = useStore(s => s.recPaused);
  useStore(s => s.row);
  useStore(s => s.progId);
  useStore(s => s.ft);
  useStore(s => s.epgVersion);
  useStore(s => s.reminders);
  const now = useStore(s => s.now);
  const playing = useStore(s => s.playing);
  const groups = useStore(s => s.groups);
  const { c, p } = selected();
  const desc = useDescription(p?.[0]);
  if (!c) return <div className="info" />;
  const st = statusOf(c, p, now);
  const nx = p && p[0] !== NO_PROG ? nextAfter(c, p[2]) : undefined;
  const group = groups?.groups.find(g => g.id === c.group);
  const ranOut = guideRanOut(sourceOf(c), now);
  const action = {
    live: playing?.id === c.id ? "Full screen" : "Watch",
    catch: p && isPlayingCatchup(c, showOf(p)) ? "Full screen" : "Watch from start",
    soon: p && hasReminder(c, p) ? "Remove reminder" : "Set reminder",
    past: "Watch live",
    none: "Watch",
  }[st.k];
  return (
    <div className="info">
      <div className="row1">
        <Logo c={c} className="logo chlogo" />
        <span>
          <b style={{ color: "var(--tx)" }}>
            {c.num} · {c.dn}
          </b>{" "}
          {c.q && <span className="badge q">{c.q}</span>}
        </span>
        <span style={{ color: "var(--tx3)" }}>{group?.name ?? ""}</span>
        <span className="clock">{fmt(now)}</span>
      </div>
      <h1>{p ? p[3] || c.dn : ""}</h1>
      <div className="meta">
        {st.k === "live" && <span className="badge live">Live</span>}
        {st.k === "catch" && (
          <span className="badge catch">
            <Icon id="catchup" sm /> Catchup
          </span>
        )}
        {st.k === "soon" && (
          <span className="badge soon">
            In {st.in >= 60 ? `${Math.floor(st.in / 60)}h ` : ""}
            {st.in % 60} min
          </span>
        )}
        {st.k === "past" && <span className="badge q">Aired</span>}
        {p && p[0] !== NO_PROG && (
          <>
            <span>
              {fmtDay(p[1])} · {fmt(p[1])} – {fmt(p[2])}
            </span>
            <span>· {Math.round((p[2] - p[1]) / 60)} min</span>
          </>
        )}
        {st.k === "live" && <span>· {st.left} min left</span>}
      </div>
      {st.k === "live" && (
        <div className="prog">
          <i style={{ width: `${(st.pct * 100).toFixed(1)}%` }} />
        </div>
      )}
      <div className="desc"><p>
        {p && p[0] === NO_PROG
          ? ranOut !== null
            ? `No programmes: the guide ran out on ${fmtDay(ranOut)}.`
            : c.epg
            ? "No guide data for this channel in the current window."
            : "This channel has no EPG id, so there is no guide for it."
          : desc === null
            ? "\u00a0"
            : desc || "No description."}
      </p></div>
      <div className="next">
        {nx && (
          <span className="nxt">
            Next <b>{nx[3]}</b> · {fmt(nx[1])}
          </span>
        )}
        {activeRec != null && (
          <span className="recctl">
            <span className={cx("badge rec", recPaused && "paused")}>{recPaused ? "Paused" : "REC"}</span>
            <button className="recbtn-ctl" onClick={() => safely(togglePauseRecording)} title={recPaused ? "Resume recording. The feed keeps playing" : "Pause the recording only. The feed keeps playing"}>
              <Icon id={recPaused ? "play" : "pause"} sm />
              <span>{recPaused ? "Resume rec" : "Pause rec"}</span>
            </button>
            <button className="recbtn-ctl" onClick={() => safely(toggleRecord)} title="Stop the recording only. The feed keeps playing">
              <Icon id="stop" sm />
              <span>Stop rec</span>
            </button>
          </span>
        )}
        <span className="act">
          <kbd>Enter</kbd> {action} <kbd>F</kbd> {c.fav ? "Unfavourite" : "Favourite"}
        </span>
      </div>
    </div>
  );
}

function GroupsList() {
  const groups = useStore(s => s.groups);
  const group = useStore(s => s.group);
  const zone = useStore(s => s.zone);
  const gfocus = useStore(s => s.gfocus);
  const renaming = useStore(s => s.renaming);
  const reorder = useStore(s => s.reorder);
  const reminders = useStore(s => upcomingReminders(s).length);
  const ref = useRef<HTMLElement>(null);
  const [drag, setDrag] = useState<{ from: number; to: number; top: number; rowH: number } | null>(null);
  useEffect(() => {
    if (zone === "groups") ref.current?.querySelector(".grp.kfocus")?.scrollIntoView({ block: "nearest" });
  }, [zone, gfocus]);
  if (!groups) return <aside className="groups" />;
  const items = groupItems();
  const lib = [
    { dn: "Favourites", ic: "star", count: groups.library.favourites },
    { dn: "Recently watched", ic: "history", count: groups.library.recent },
    { dn: "Reminders", ic: "bell", count: reminders },
  ];
  const shown = groups.groups.filter(g => !g.hidden);
  const grab = (e: ReactPointerEvent, from: number) => {
    const el = ref.current;
    const rows = el?.querySelectorAll<HTMLElement>(".grp[data-gi]");
    if (!reorder || !el || !rows?.length || renaming !== null) return;
    const base = el.getBoundingClientRect().top - el.scrollTop;
    const r0 = rows[0].getBoundingClientRect();
    const top = r0.top - base;
    const rowH = rows.length > 1 ? rows[1].getBoundingClientRect().top - r0.top : r0.height;
    startRowDrag(e, {
      el,
      from,
      count: shown.length,
      rowH,
      top,
      edge: 0,
      onTarget: to => setDrag(d => (to === null ? null : d && d.to === to ? d : { from, to, top, rowH })),
      onDrop: (f, t) => {
        const g = shown[f];
        const mine = shown.filter(x => x.sourceId === g.sourceId);
        const first = shown.indexOf(mine[0]);
        const at = (t > f ? t - 1 : t) - first;
        safely(moveGroupTo, g, Math.max(0, Math.min(mine.length - 1, at)));
      },
    });
  };
  const button = (ref: GroupRef, i: number, label: React.ReactNode, name: string, count: number, g?: Group, j?: number) =>
    g && renaming === g.id ? (
      <div key={i} className="grp on renaming">
        {label}
        <input
          className="grp-rename"
          defaultValue={g.dn}
          autoFocus
          onFocus={e => e.currentTarget.select()}
          aria-label={`Rename ${g.original}`}
          onKeyDown={e => {
            e.stopPropagation();
            if (e.key === "Enter") safely(renameGroup, g, e.currentTarget.value);
            else if (e.key === "Escape") set({ renaming: null });
          }}
          onBlur={e => renaming === g.id && safely(renameGroup, g, e.currentTarget.value)}
        />
        <span className="n">{count}</span>
      </div>
    ) : (
    <button
      key={i}
      className={cx("grp", sameGroup(ref, group) && "on", zone === "groups" && gfocus === i && "kfocus", j !== undefined && drag?.from === j && "dragging")}
      data-gi={j}
      onPointerDown={j !== undefined ? e => grab(e, j) : undefined}
      onDragStart={e => e.preventDefault()}
      onClick={() => {
        set({ gfocus: i, zone: "grid" });
        userMoved();
        safely(loadChannels, ref);
      }}
      onContextMenu={ref.kind === "reminders" ? e => openMenu(e, reminderMenu()) : g ? e => openMenu(e, groupMenu(g)) : undefined}
      title={g && g.dn !== g.original ? `${g.dn} (${g.original})` : undefined}
    >
      {label}
      <span className="nm">{name}</span>
      <span className="n">{count}</span>
    </button>
  );
  return (
    <aside className={cx("groups", reorder && "reorder")} aria-label="Groups" ref={ref}>
      <h3><Icon id="folder" sm /> Library</h3>
      {lib.map((l, i) => button(items[i], i, <Icon id={l.ic} sm />, l.dn, l.count))}
      <h3>
        <Icon id="layers" sm /> Groups
        {groups.groups.length > 0 && (
          <button
            className={cx("reorder-btn", reorder && "on")}
            aria-pressed={reorder}
            title={reorder ? "Stop reordering (Esc)" : "Drag groups and channels into your own order"}
            onClick={() => set({ reorder: !reorder })}
          >
            <Icon id={reorder ? "check" : "grip"} sm /> {reorder ? "Done" : "Reorder"}
          </button>
        )}
      </h3>
      {reorder && <div className="reorder-hint">Drag groups here, and channels in the guide, into your own order.</div>}
      {groups.groups.length === 0 && <div style={{ padding: "8px 12px", color: "var(--tx3)" }}>No playlist yet. Add one in Settings.</div>}
      {groups.groups.length > 0 && shown.length === 0 && <div style={{ padding: "8px 12px", color: "var(--tx3)" }}>All groups are hidden. Show them again in Settings › Groups.</div>}
      {shown.map((g, j) => button(items[j + 3], j + 3, <>{reorder && <Icon id="grip" sm className="grip" />}<span className="flag">{g.cc || "··"}</span></>, g.dn, g.count, g, j))}
      {drag && <div className="grp-drop" style={{ top: drag.top + drag.to * drag.rowH - 3 }} />}
    </aside>
  );
}

function GuideNote() {
  const sources = useStore(s => s.sources);
  const importing = useStore(s => s.importing);
  const now = useStore(s => s.now);
  const channels = useStore(s => s.channels);
  const row = useStore(s => s.row);
  const src = sourceOf(channels[row] ?? channels[0]);
  const until = guideRanOut(src, now);
  if (!src || until === null) return null;
  const job = refreshJob({ sources: sources.filter(x => x.id === src.id), importing });
  if (job) {
    const frac = jobFraction(job.p);
    const amount = jobAmount(job.p);
    const step = `${job.paused ? "Paused · " : ""}${job.p?.message ?? "Starting the update"}${amount ? ` · ${amount}` : ""}`;
    return (
      <div className={cx("guide-note", job.paused && "paused")} role="status">
        <b>Updating the guide…</b>
        {step}. Programmes appear when it finishes.
        {frac !== null && <span className="job-bar"><i style={{ width: `${(frac * 100).toFixed(1)}%` }} /></span>}
      </div>
    );
  }
  if (src.auto.error && src.auto.retryAt) {
    return (
      <div className="guide-note bad" role="status">
        <b>The guide could not be updated</b>
        {src.auto.error}. AlterTV tries again at {fmt(src.auto.retryAt)}.
      </div>
    );
  }
  const next = src.auto.nextGuide;
  const why =
    next === null
      ? "Automatic updates are off. Turn them on in Settings, or use Refresh all there."
      : next > now && src.lastEpg !== null && now - src.lastEpg < 3600
        ? `Your provider's guide also ends there. AlterTV checks again at ${fmt(next)}.`
        : "AlterTV updates it in a moment.";
  return (
    <div className="guide-note" role="status">
      <b>{ranOutText(until)}</b>
      {why}
    </div>
  );
}

export function LiveView() {
  return (
    <section className="view on live-view">
      <div className="top">
        <Preview />
        <Info />
      </div>
      <div className="bottom">
        <GroupsList />
        <div className="epg-wrap">
          <EpgGrid />
          <GuideNote />
        </div>
      </div>
    </section>
  );
}

