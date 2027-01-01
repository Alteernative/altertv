import { useCallback, useEffect, useRef, useState } from "react";
import { api, type Connections, type NewSource, type SourceInfo } from "../api";
import { checkForUpdate, chooseRecordingsFolder, guideRanOut, installUpdate, jobAmount, jobFraction, loadSources, openSettingsAt, refreshJob, reloadCatalogue, resetGroups, safely, setLook, setPreferredCountry, setSearchCountries, toast, togglePauseRefresh, updateNow } from "../actions";
import { CountryPicker } from "./CountryPicker";
import { GroupTree } from "./GroupTree";
import { get, set, updatePercent, useStore } from "../store";
import { THEMES, type Density } from "../themes";
import { cx, errText, fmt, fmtDay, latest } from "../util";
import { Icon } from "./Icon";

const n = (v: number) => v.toLocaleString();

function expiry(info: Record<string, unknown> | null) {
  const exp = Number(info?.exp_date);
  if (!exp) return "";
  const left = exp - Date.now() / 1000;
  if (left <= 0) return "expired";
  return left > 86400 * 2 ? `expires ${fmtDay(exp)}` : `expires in ${Math.round(left / 3600)} h`;
}

function SourceCard({ s }: { s: SourceInfo }) {
  const progress = useStore(st => st.importing[s.id]);
  const now = useStore(st => st.now);
  const busy = s.importing || !!progress;
  const job = busy ? refreshJob({ sources: [s], importing: progress ? { [s.id]: progress } : {} }) : null;
  const ranOut = guideRanOut(s, now);
  const [editing, setEditing] = useState(false);
  const [cons, setCons] = useState<Connections | null | "error">(null);
  const [consReq] = useState(latest);
  const xtream = s.kind === "xtream";
  const checkCons = useCallback(
    (fresh: boolean) => {
      if (!xtream) return;
      const current = consReq.begin();
      api.accountConnections(s.id, fresh).then(
        c => {
          if (current()) setCons(c);
        },
        e => {
          if (!current()) return;
          setCons("error");
          if (fresh) toast(`Couldn't check the connections: ${errText(e)}`);
          else console.error("the connections in use could not be checked", e);
        },
      );
    },
    [s.id, xtream, consReq],
  );
  useEffect(() => checkCons(false), [checkCons]);
  if (editing) return <AddSource kind={s.kind} editId={s.id} onDone={() => setEditing(false)} />;
  const refresh = (epg: boolean) => {
    api.refreshSource(s.id, epg).catch(e => toast(errText(e)));
  };
  const remove = async () => {
    if (!confirm(`Remove "${s.name}" and its channels, favourites and guide? Its scheduled recordings are cancelled; finished recordings are kept.`)) return;
    try {
      await api.deleteSource(s.id);
      await reloadCatalogue();
    } catch (e) {
      toast(errText(e));
    }
  };
  const info = s.info;
  return (
    <div className="card pcard">
      <div className="pi"><Icon id="tv" /></div>
      <div>
        <b>{s.name}</b> <span className="badge q">{s.kind === "xtream" ? "Xtream Codes" : "M3U"}</span>{" "}
        {String(info?.is_trial ?? "") === "1" && <span className="badge soon">Trial</span>}
        <small>
          {s.host}
          {info?.status ? ` · ${String(info.status)}` : ""}
          {expiry(info) ? ` · ${expiry(info)}` : ""}
          {info?.max_connections ? ` · max ${String(info.max_connections)} connection${String(info.max_connections) === "1" ? "" : "s"}` : ""}
        </small>
      </div>
      <div style={{ display: "flex", gap: 8 }}>
        <button className="btn sm" disabled={busy} onClick={() => refresh(false)} title="Channels only">Refresh channels</button>
        <button className="btn sm" disabled={busy} onClick={() => refresh(true)} title="Channels, guide, and the full movie and series catalogue">Refresh all</button>
        <button className="btn sm" disabled={busy} onClick={() => setEditing(true)} title="Change the address, username, password or guide URL">Edit</button>
        <button className="btn sm" disabled={busy} onClick={remove} aria-label="Remove"><Icon id="trash" sm /></button>
      </div>
      <div className="stats-row">
        <div><b>{n(s.channels)}</b>Live channels</div>
        <div><b>{n(s.groups)}</b>Groups</div>
        <div><b>{n(s.programmes)}</b>EPG programmes</div>
        <div><b>{n(s.catchup)}</b>Catchup channels</div>
        <div><b>{s.lastRefresh ? `${fmtDay(s.lastRefresh)} ${fmt(s.lastRefresh)}` : "never"}</b>Channels updated</div>
        <div><b>{s.lastEpg ? `${fmtDay(s.lastEpg)} ${fmt(s.lastEpg)}` : "never"}</b>Guide updated</div>
        {s.guideUntil !== null && <div className={cx(ranOut !== null && "warn")}><b>{fmtDay(s.guideUntil)}</b>Guide shows until</div>}
        {s.kind === "xtream" && <div><b>{s.lastVod ? `${fmtDay(s.lastVod)} ${fmt(s.lastVod)}` : "never"}</b>Movies &amp; series updated</div>}
        {xtream && cons && cons !== "error" && (
          <button
            className={cx("cons", cons.max > 0 && cons.active >= cons.max && !cons.thisDevice && !cons.recentOwn && "full")}
            title="According to your provider; it can take a minute to update. Click to check again."
            onClick={() => checkCons(true)}
          >
            <b>{cons.active} / {cons.max}</b>
            {cons.thisDevice
              ? "Connections in use (this device)"
              : cons.max > 0 && cons.active >= cons.max
                ? cons.recentOwn
                  ? "Connections in use (maybe your last stream)"
                  : "Connections in use (another device)"
                : "Connections in use"}
          </button>
        )}
      </div>
      {job && <JobRow job={job} />}
      {!job && s.auto.error && s.auto.retryAt && (
        <div className="job bad">
          <div>
            Automatic update failed: {s.auto.error}
            <small>Next try at {fmt(s.auto.retryAt)}, then after 1 h and 3 h if it keeps failing.</small>
          </div>
          <button className="btn sm" onClick={() => safely(updateNow, s.id)}>Try again</button>
        </div>
      )}
    </div>
  );
}

function JobRow({ job }: { job: NonNullable<ReturnType<typeof refreshJob>> }) {
  const frac = jobFraction(job.p);
  const amount = jobAmount(job.p);
  const text = job.p?.message ?? "Starting the update";
  return (
    <div className={cx("job", job.paused && "paused")} role="status">
      <div>
        {job.paused ? `Paused · ${text}` : text}
        {amount && <small>{amount}</small>}
        {frac !== null && <span className="job-bar"><i style={{ width: `${(frac * 100).toFixed(1)}%` }} /></span>}
      </div>
      {(job.paused || job.p?.download) && (
        <button className="rs-btn" onClick={() => safely(togglePauseRefresh, job)} aria-label={job.paused ? "Resume the download" : "Pause the download"} title={job.paused ? "Resume the download" : "Pause the download"}>
          <Icon id={job.paused ? "play" : "pause"} sm />
        </button>
      )}
    </div>
  );
}

function AutoRefresh({ sources }: { sources: SourceInfo[] }) {
  const [on, setOn] = useSetting("auto_refresh", "1");
  const pick = (v: string) => {
    setOn(v);
    window.setTimeout(() => safely(loadSources), 300);
  };
  const next = (t: number | null) => (t === null ? null : t <= get().now ? "now" : `${fmtDay(t)} ${fmt(t)}`);
  const first = sources[0]?.auto;
  const when = first && on !== "0" ? [first.nextGuide !== null && `guide ${next(first.nextGuide)}`, first.nextChannels !== null && `channels ${next(first.nextChannels)}`].filter(Boolean).join(", ") : "";
  return (
    <div className="card">
      <div className="opt">
        <div>
          Update automatically
          <small>The guide every 12 h and the channel list every day, in the background. It does not use your stream connection, waits while a recording runs and goes slower while something plays.{when ? ` Next: ${when}.` : ""}</small>
        </div>
        <Seg value={on === "0" ? "0" : "1"} options={[["1", "On"], ["0", "Off"]]} onPick={pick} />
      </div>
    </div>
  );
}

function AddSource({ kind, editId, onDone }: { kind: "xtream" | "m3u"; editId?: number; onDone: () => void }) {
  const [f, setF] = useState<NewSource>({ kind, name: "", url: "", username: "", password: "", epgUrl: "" });
  const [err, setErr] = useState<string | null>(null);
  const [loaded, setLoaded] = useState(editId == null);
  useEffect(() => {
    if (editId == null) return;
    api.getSourceForEdit(editId).then(
      s => {
        setF({ ...s, epgUrl: s.epgUrl ?? "" });
        setLoaded(true);
      },
      e => {
        setErr(errText(e));
        setLoaded(true);
      },
    );
  }, [editId]);
  const field = (k: keyof NewSource, label: string, type = "text", placeholder?: string) => (
    <>
      <label htmlFor={`f-${k}`}>{label}</label>
      <input id={`f-${k}`} type={type} value={f[k] ?? ""} placeholder={placeholder} onChange={e => setF({ ...f, [k]: e.target.value })} autoComplete="off" spellCheck={false} />
    </>
  );
  const save = async () => {
    setErr(null);
    try {
      if (editId != null) {
        await api.updateSource(editId, f);
        toast("Playlist saved · refreshing");
      } else {
        await api.addSource({ ...f, name: f.name || (kind === "xtream" ? "Xtream" : "Playlist") });
        toast("Playlist added · importing");
      }
      await loadSources();
      onDone();
    } catch (e) {
      setErr(errText(e));
    }
  };
  if (!loaded) return <div className="card">Loading…</div>;
  const title = editId != null ? "Edit playlist" : kind === "xtream" ? "Add Xtream Codes account" : "Add M3U playlist";
  return (
    <div className="card">
      <b>{title}</b>
      <div className="form">
        {field("name", "Name")}
        {field("url", kind === "xtream" ? "Server URL" : "Playlist URL")}
        {kind === "xtream" && field("username", "Username")}
        {kind === "xtream" && field("password", "Password", "password", editId != null ? "Leave empty to keep the saved password" : undefined)}
        {field("epgUrl", kind === "xtream" ? "EPG URL (optional)" : "XMLTV EPG URL")}
        <div className="actions">
          <button className="btn sm pri" onClick={save}>{editId != null ? "Save and refresh" : "Add and import"}</button>
          <button className="btn sm" onClick={onDone}>Cancel</button>
        </div>
      </div>
      {err && <div className="err">{err}</div>}
    </div>
  );
}

function Seg<T extends string>({ value, options, onPick }: { value: T; options: [T, string][]; onPick: (v: T) => void }) {
  return (
    <div className="seg">
      {options.map(([v, l]) => (
        <button key={v} className={cx(value === v && "on")} onClick={() => onPick(v)}>{l}</button>
      ))}
    </div>
  );
}

function SearchCard() {
  const picked = useStore(s => s.searchCc);
  const pref = useStore(s => s.prefCc);
  return (
    <div className="card">
      <div className="cc-head">
        Countries in Search<small>The buttons above the Search results, in this order · {picked.length === 1 ? "1 country" : `${picked.length} countries`}</small>
      </div>
      <CountryPicker picked={picked} onChange={setSearchCountries} />
      <div className="opt cc-pref">
        <div>Preferred country<small>Channels from this country rank first</small></div>
        {picked.length ? <Seg value={pref} options={picked.map(c => [c, c] as [string, string])} onPick={setPreferredCountry} /> : <small>Add a country first</small>}
      </div>
    </div>
  );
}

function useSetting(key: string, def: string): [string, (v: string) => void] {
  const [v, setV] = useState(def);
  useEffect(() => {
    api.getSetting(key).then(
      x => {
        if (x != null) setV(x);
      },
      e => toast(`Couldn't read a setting: ${errText(e)}`),
    );
  }, [key]);
  return [v, (x: string) => { setV(x); api.setSetting(key, x).catch(e => toast(errText(e))); }];
}

function RecordingsFolder() {
  const [dir, setDir] = useState<string | null>(null);
  useEffect(() => {
    api.getSetting("recordings_dir").then(setDir, e => toast(`Couldn't read the recordings folder: ${errText(e)}`));
  }, []);
  const change = async () => {
    try {
      const d = await chooseRecordingsFolder();
      if (d) setDir(d);
    } catch (e) {
      toast(errText(e));
    }
  };
  return (
    <div className="card">
      <div className="opt">
        <div>
          Save folder
          <small>{dir ?? "Not chosen yet. You will be asked the first time you record a show."} Past and scheduled recordings are in the Recordings view (D).</small>
        </div>
        <button className="btn sm" onClick={change}>{dir ? "Change folder" : "Choose folder"}</button>
      </div>
    </div>
  );
}

function GroupsManager() {
  const groups = useStore(s => s.groups);
  const sources = useStore(s => s.sources);
  const [confirming, setConfirming] = useState<number | null>(null);
  if (!groups?.groups.length) return null;
  return (
    <>
      {sources.map(src => {
        const gs = groups.groups.filter(g => g.sourceId === src.id);
        if (!gs.length) return null;
        return (
          <div className="card groups-mgr" key={src.id}>
            <div className="opt">
              <div>
                {src.name}
                <small>Choose what shows in Live TV · right-click a group in the guide to rename it</small>
              </div>
              <button className="btn sm" disabled={confirming === src.id} onClick={() => setConfirming(src.id)}>
                <Icon id="refresh" sm /> Reset groups and channels
              </button>
            </div>
            {confirming === src.id && (
              <div className="gm-confirm" role="alertdialog" aria-label="Confirm reset">
                <div>
                  <b>Reset everything for {src.name}?</b>
                  <small>Group order, renamed groups, hidden groups and channels, and the channel order in every group go back to the provider's defaults. This can't be undone.</small>
                </div>
                <button
                  className="btn sm"
                  autoFocus
                  onClick={() => setConfirming(null)}
                  onKeyDown={e => {
                    if (e.key === "Escape") {
                      e.stopPropagation();
                      setConfirming(null);
                    }
                  }}
                >
                  Cancel
                </button>
                <button
                  className="btn sm danger"
                  onClick={() => {
                    setConfirming(null);
                    safely(resetGroups, src.id);
                  }}
                >
                  Reset
                </button>
              </div>
            )}
            <GroupTree sourceId={src.id} groups={gs} />
          </div>
        );
      })}
    </>
  );
}

function TrackMemory() {
  const [n, setN] = useState<number | null>(null);
  useEffect(() => {
    api.countTrackPrefs().then(setN, e => toast(`Couldn't count the remembered tracks: ${errText(e)}`));
  }, []);
  const forget = async () => {
    let removed: number;
    try {
      removed = await api.resetTrackPrefs();
    } catch (e) {
      toast(`Couldn't forget the remembered tracks: ${errText(e)}`);
      return;
    }
    setN(0);
    toast(removed ? `Forgot audio and subtitle choices for ${removed} ${removed === 1 ? "title" : "titles"}` : "Nothing to forget");
  };
  return (
    <div className="opt">
      <div>
        Remembered audio and subtitles
        <small>
          When you pick a track in the player, AlterTV uses the same language for the whole series or that movie next time
          {n ? ` · ${n} ${n === 1 ? "title" : "titles"} saved` : ""}
        </small>
      </div>
      <button className="btn sm" disabled={!n} onClick={forget}>Forget all</button>
    </div>
  );
}

function ReleaseNotes({ text }: { text: string }) {
  const items: { head: boolean; text: string }[] = [];
  for (const raw of text.replace(/`/g, "").split("\n")) {
    const line = raw.trim();
    const last = items[items.length - 1];
    if (!line) continue;
    if (line.startsWith("#")) items.push({ head: true, text: line.replace(/^#+\s*/, "") });
    else if (line.startsWith("- ")) items.push({ head: false, text: line.slice(2) });
    else if (last && !last.head) last.text += ` ${line}`;
    else items.push({ head: false, text: line });
  }
  return (
    <div className="upd-notes">
      {items.map((it, i) => (it.head ? <h5 key={i}>{it.text}</h5> : <p key={i}>{it.text}</p>))}
    </div>
  );
}

function UpdatesCard() {
  const info = useStore(s => s.info);
  const upd = useStore(s => s.upd);
  const activeRec = useStore(s => s.activeRec);
  if (!info) return null;
  const busy = upd.state === "checking" || upd.state === "downloading" || upd.state === "installing";
  const pct = updatePercent(upd);
  const status =
    upd.state === "checking" ? "Checking for updates…"
      : upd.state === "current" ? `Up to date · checked at ${fmt(upd.checkedAt ?? 0)}`
        : upd.state === "blocked" && upd.info ? `Version ${upd.info.version} is out but needs ${upd.info.needs} or newer`
        : upd.state === "available" && upd.info ? `Version ${upd.info.version} is available`
          : upd.state === "downloading" ? `Downloading ${upd.info?.version ?? "the update"}…${pct !== null ? ` ${pct}%` : ""}`
            : upd.state === "installing" ? "Installing… AlterTV will restart by itself"
              : upd.state === "error" ? (upd.info ? "The update didn't work" : "Couldn't check for updates")
                : info.devData ? "Developer launch: AlterTV doesn't check for updates by itself"
                  : "AlterTV checks for updates when it starts";
  const canInstall = !!upd.info && upd.state === "available";
  return (
    <div className="card upd">
      <div className="opt">
        <div>
          AlterTV {info.version}
          <small>{status}</small>
        </div>
        {canInstall ? (
          <button
            className="btn sm pri"
            disabled={!!info.devData || activeRec !== null}
            title={info.devData ? "Install updates from the release page when AlterTV runs from a developer launcher" : activeRec !== null ? "Finish the recording first" : undefined}
            onClick={installUpdate}
          >
            <Icon id="refresh" sm /> Install and restart
          </button>
        ) : (
          <button className="btn sm" disabled={busy} onClick={() => checkForUpdate(true)}>
            <Icon id="refresh" sm /> Check for updates
          </button>
        )}
      </div>
      {(upd.state === "downloading" || upd.state === "installing") && (
        <div className="upd-bar"><i style={{ width: `${upd.state === "installing" ? 100 : pct ?? 8}%` }} /></div>
      )}
      {canInstall && activeRec !== null && <div className="upd-note">A recording is in progress. Install the update after it ends.</div>}
      {canInstall && upd.info?.notes && <ReleaseNotes text={upd.info.notes} />}
      {upd.state === "error" && upd.error && (
        <div className="upd-note err">{upd.error} You can also download the latest version from github.com/Alteernative/altertv/releases.</div>
      )}
    </div>
  );
}

const SECTIONS: [string, string][] = [
  ["set-updates", "Updates"],
  ["set-playlists", "Playlists"],
  ["set-groups", "Groups & channels"],
  ["set-recordings", "Recordings"],
  ["set-appearance", "Appearance"],
  ["set-player", "Player"],
  ["set-search", "Search"],
  ["set-keys", "Keyboard shortcuts"],
];

const BY_HAND = ["wheel", "pointerdown", "keydown"];

export function Settings() {
  const sources = useStore(s => s.sources);
  const theme = useStore(s => s.theme);
  const density = useStore(s => s.density);
  const info = useStore(s => s.info);
  const [adding, setAdding] = useState<"xtream" | "m3u" | null>(null);
  const [fmtLive, setFmtLive] = useSetting("live_format", "ts");
  const [readAhead, setReadAhead] = useSetting("read_ahead_mib", "32");
  const [audioOrder, setAudioOrder] = useSetting("audio_order", "french");
  const [closeMode, setCloseMode] = useSetting("close_to_tray", "1");
  const [at, setAt] = useState<string>(SECTIONS[0][0]);
  const target = useStore(s => s.settingsAt);
  const shown = target?.id ?? at;
  const setRef = useRef<HTMLDivElement>(null);
  useEffect(() => {
    const el = setRef.current;
    if (!el) return;
    const jump = parseFloat(getComputedStyle(el).getPropertyValue("--set-jump"));
    const onScroll = () => {
      if (Math.ceil(el.scrollTop) + el.clientHeight >= el.scrollHeight) return setAt(SECTIONS[SECTIONS.length - 1][0]);
      const line = Math.round(el.getBoundingClientRect().top + jump);
      let cur = SECTIONS[0][0];
      for (const [id] of SECTIONS) {
        const h = document.getElementById(id);
        if (h && Math.round(h.getBoundingClientRect().top) <= line) cur = id;
      }
      setAt(cur);
    };
    const forget = () => {
      const opened = get().settingsAt;
      if (!opened) return;
      setAt(opened.id);
      set({ settingsAt: null });
    };
    el.addEventListener("scroll", onScroll, { passive: true });
    // Scrolling by hand forgets the section that was opened.
    for (const ev of BY_HAND) el.addEventListener(ev, forget, { passive: true });
    return () => {
      el.removeEventListener("scroll", onScroll);
      for (const ev of BY_HAND) el.removeEventListener(ev, forget);
    };
  }, []);
  useEffect(() => {
    if (!target) return;
    document.getElementById(target.id)?.scrollIntoView({ behavior: target.smooth ? "smooth" : "auto", block: "start" });
  }, [target]);
  useEffect(() => {
    loadSources().catch(e => toast(errText(e)));
  }, []);
  return (
    <section className="view on">
      <div className="set" ref={setRef}>
        <nav className="set-toc" aria-label="Settings sections">
          {SECTIONS.map(([id, label]) => (
            <button key={id} className={cx(shown === id && "on")} onClick={() => openSettingsAt(id, true)}>
              {label}
            </button>
          ))}
        </nav>
        <h3 id="set-updates">Updates</h3>
        <UpdatesCard />
        <h3 id="set-playlists">Playlists</h3>
        {sources.map(s => <SourceCard key={s.id} s={s} />)}
        {sources.length > 0 && <AutoRefresh sources={sources} />}
        {adding ? (
          <AddSource kind={adding} onDone={() => setAdding(null)} />
        ) : (
          <div className="card" style={{ display: "flex", gap: 10 }}>
            <button className="btn sm" onClick={() => setAdding("xtream")}><Icon id="plus" sm /> Xtream Codes</button>
            <button className="btn sm" onClick={() => setAdding("m3u")}><Icon id="plus" sm /> M3U playlist</button>
          </div>
        )}
        {info && (info.devData || info.streamOverride || !info.allowNetwork || info.clockOffset !== 0) && (
          <div className="devbar">
            dev build · {info.devData ? `data from ${info.devData}` : "no cached data"} · {info.streamOverride ? `all playback → ${info.streamOverride}` : "no stream override"} · network {info.allowNetwork ? "allowed" : "blocked"}{info.clockOffset ? ` · clock shifted ${Math.round(info.clockOffset / 3600)} h to match the saved guide` : ""}
            {info.playerError ? ` · player error: ${info.playerError}` : ""}
          </div>
        )}
        <h3 id="set-groups">Groups &amp; channels</h3>
        <GroupsManager />
        <h3 id="set-recordings">Recordings</h3>
        <RecordingsFolder />
        <h3 id="set-appearance">Appearance</h3>
        <div className="card">
          <div className="opt">
            <div>Theme<small>{THEMES.find(t => t.id === theme)?.desc}</small></div>
            <Seg value={theme} options={THEMES.map(t => [t.id, t.name])} onPick={t => setLook(t, density)} />
          </div>
          <div className="opt">
            <div>Density<small>Row height in the guide. “TV” is a 10-foot layout</small></div>
            <Seg<Density> value={density} options={[["compact", "Compact"], ["comfortable", "Comfortable"], ["tv", "TV"]]} onPick={d => setLook(theme, d)} />
          </div>
        </div>
        <h3 id="set-player">Player</h3>
        <div className="card">
          <div className="opt">
            <div>Live format<small>MPEG-TS is lowest latency; HLS allows a short rewind window</small></div>
            <Seg value={fmtLive} options={[["ts", "MPEG-TS"], ["m3u8", "HLS"]]} onPick={setFmtLive} />
          </div>
          <div className="opt">
            <div>Minimize to tray when closing<small>On: the X button hides AlterTV in the tray, and scheduled recordings keep running. Off: the X button quits. Playback stops while hidden</small></div>
            <Seg value={closeMode === "quit" || closeMode === "0" ? "0" : "1"} options={[["1", "On"], ["0", "Off"]]} onPick={setCloseMode} />
          </div>
          <div className="opt">
            <div>Audio order<small>Which language plays first when a title has several tracks. Applies to the next thing you start</small></div>
            <Seg value={audioOrder} options={[["original", "Original first"], ["english", "English first"], ["french", "French first"]]} onPick={setAudioOrder} />
          </div>
          <TrackMemory />
          <div className="opt">
            <div>Read-ahead<small>Caps how far ahead VOD and catchup download. Applies after restart</small></div>
            <Seg value={readAhead} options={[["16", "16 MB"], ["32", "32 MB"], ["128", "128 MB"]]} onPick={setReadAhead} />
          </div>
          <div className="opt">
            <div>Single connection<small>The current stream is always closed before another opens</small></div>
            <small>Always on</small>
          </div>
        </div>
        <h3 id="set-search">Search</h3>
        <SearchCard />
        <h3 id="set-keys">Keyboard shortcuts</h3>
        <div className="card">
          <div className="opt">
            <div>Keyboard shortcuts<small>Every view can be used with the keyboard alone</small></div>
            <button className="btn sm" onClick={() => set({ shortcuts: true })}>Show shortcuts</button>
          </div>
        </div>
      </div>
    </section>
  );
}
