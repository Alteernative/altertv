import { useCallback, useEffect, useRef, useState, type PointerEvent as ReactPointerEvent } from "react";
import { api, type Connections, type Group, type NewSource, type SourceInfo } from "../api";
import { checkForUpdate, chooseRecordingsFolder, hideGroups, installUpdate, moveGroupTo, reloadCatalogue, resetGroups, setLook, toast } from "../actions";
import { startRowDrag } from "../drag";
import { setSidebarMode, useSidebarMode, type SidebarMode } from "../sidebar";
import { set, useStore } from "../store";
import { THEMES, type Density } from "../themes";
import { cx, errText, fmt, fmtDay } from "../util";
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
  const busy = s.importing || !!progress;
  const [editing, setEditing] = useState(false);
  const [cons, setCons] = useState<Connections | null | "error">(null);
  const devData = useStore(st => !!st.info?.devData);
  const xtream = s.kind === "xtream" && !devData;
  const checkCons = useCallback(
    (fresh: boolean) => {
      if (xtream) api.accountConnections(s.id, fresh).then(setCons, () => setCons("error"));
    },
    [s.id, xtream],
  );
  useEffect(() => checkCons(false), [checkCons]);
  if (editing) return <AddSource kind={s.kind} editId={s.id} onDone={() => setEditing(false)} />;
  const refresh = (epg: boolean) =>
    api.refreshSource(s.id, epg).then(() => set(st => ({ sources: st.sources.map(x => (x.id === s.id ? { ...x, importing: true } : x)) })), e => toast(errText(e)));
  const remove = async () => {
    if (!confirm(`Remove "${s.name}" and its channels, favourites and guide?`)) return;
    await api.deleteSource(s.id).catch(e => toast(errText(e)));
    await reloadCatalogue();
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
        {s.kind === "xtream" && <div><b>{s.lastVod ? `${fmtDay(s.lastVod)} ${fmt(s.lastVod)}` : "never"}</b>Movies &amp; series updated</div>}
        {xtream && cons && cons !== "error" && (
          <div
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
          </div>
        )}
      </div>
      {busy && (
        <div style={{ gridColumn: "1 / -1" }}>
          <small>{progress?.message ?? "Starting…"}</small>
          <div className="progress-line"><i /></div>
        </div>
      )}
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
      set({ sources: await api.listSources() });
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

function useSetting(key: string, def: string): [string, (v: string) => void] {
  const [v, setV] = useState(def);
  useEffect(() => {
    api.getSetting(key).then(x => x != null && setV(x));
  }, [key]);
  return [v, (x: string) => { setV(x); api.setSetting(key, x).catch(e => toast(errText(e))); }];
}

function RecordingsFolder() {
  const [dir, setDir] = useState<string | null>(null);
  useEffect(() => {
    api.getSetting("recordings_dir").then(setDir, () => undefined);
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

function GroupOrder({ list }: { list: Group[] }) {
  const ref = useRef<HTMLDivElement>(null);
  const [drag, setDrag] = useState<{ from: number; to: number; rowH: number } | null>(null);
  const grab = (e: ReactPointerEvent, from: number) => {
    const el = ref.current;
    if (!el || (e.target as HTMLElement).closest("button")) return;
    const rowH = el.querySelector<HTMLElement>(".gm-row")?.offsetHeight ?? 36;
    startRowDrag(e, {
      el,
      from,
      count: list.length,
      rowH,
      top: 0,
      onTarget: to => setDrag(d => (to === null ? null : d && d.to === to ? d : { from, to, rowH })),
      onDrop: (f, t) => moveGroupTo(list[f], t > f ? t - 1 : t),
    });
  };
  return (
    <div className="gm-order" ref={ref}>
      {list.map((g, i) => (
        <div key={g.id} className={cx("gm-row", drag?.from === i && "dragging")} onPointerDown={e => grab(e, i)}>
          <Icon id="grip" sm className="grip" />
          <span className="flag">{g.cc || "··"}</span>
          <span className="nm">{g.dn}</span>
          <small>{g.count}</small>
          <button className="gm-mv" title="Move up" aria-label={`Move ${g.dn} up`} disabled={i === 0} onClick={() => moveGroupTo(g, i - 1)}>
            <Icon id="up" sm />
          </button>
          <button className="gm-mv" title="Move down" aria-label={`Move ${g.dn} down`} disabled={i === list.length - 1} onClick={() => moveGroupTo(g, i + 1)}>
            <Icon id="down" sm />
          </button>
        </div>
      ))}
      {drag && <div className="gm-drop" style={{ top: drag.to * drag.rowH - 2 }} />}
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
        const byCc = new Map<string, typeof gs>();
        for (const g of gs) byCc.set(g.cc, [...(byCc.get(g.cc) ?? []), g]);
        const hidden = gs.filter(g => g.hidden);
        return (
          <div className="card groups-mgr" key={src.id}>
            <div className="opt">
              <div>
                {src.name}
                <small>{gs.length - hidden.length} of {gs.length} groups shown · right-click a group in the guide to rename or hide it</small>
              </div>
              <button className="btn sm" disabled={confirming === src.id} onClick={() => setConfirming(src.id)}>
                <Icon id="refresh" sm /> Reset groups and channel order
              </button>
            </div>
            {confirming === src.id && (
              <div className="gm-confirm" role="alertdialog" aria-label="Confirm reset">
                <div>
                  <b>Reset everything for {src.name}?</b>
                  <small>Group order, renamed groups, hidden groups and the channel order in every group go back to the provider's defaults. This can't be undone.</small>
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
                    resetGroups(src.id);
                  }}
                >
                  Reset
                </button>
              </div>
            )}
            <div className="gm-sec">Order <small>drag a group, or use the arrows · hidden groups stay at the end</small></div>
            <GroupOrder list={gs.filter(g => !g.hidden)} />
            <div className="gm-sec">Countries <small>click to hide or show every group of a country</small></div>
            <div className="gm-chips">
              {[...byCc.entries()].map(([cc, list]) => {
                const vis = list.filter(g => !g.hidden).length;
                return (
                  <button key={cc || "-"} className={cx("chip", vis > 0 && "on", vis > 0 && vis < list.length && "part")} onClick={() => hideGroups(list, vis > 0)}>
                    {cc || "··"} <small>{vis}/{list.length}</small>
                  </button>
                );
              })}
            </div>
            {hidden.length > 0 && (
              <>
                <div className="gm-sec">
                  Hidden groups <small>{hidden.length}</small>
                  <button className="btn sm" onClick={() => hideGroups(hidden, false)}>Show all</button>
                </div>
                <div className="gm-chips">
                  {hidden.map(g => (
                    <button key={g.id} className="chip" title="Show this group again" onClick={() => hideGroups([g], false)}>
                      <span className="flag">{g.cc || "··"}</span> {g.dn} <Icon id="plus" sm />
                    </button>
                  ))}
                </div>
              </>
            )}
          </div>
        );
      })}
    </>
  );
}

function TrackMemory() {
  const [n, setN] = useState<number | null>(null);
  useEffect(() => {
    api.countTrackPrefs().then(setN, () => setN(null));
  }, []);
  const forget = async () => {
    const removed = await api.resetTrackPrefs().catch(() => 0);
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
  const pct = upd.total ? Math.min(100, Math.round((upd.got / upd.total) * 100)) : null;
  const status =
    upd.state === "checking" ? "Checking for updates…"
      : upd.state === "current" ? `Up to date · checked at ${fmt(upd.checkedAt ?? 0)}`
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

export function Settings() {
  const sources = useStore(s => s.sources);
  const theme = useStore(s => s.theme);
  const density = useStore(s => s.density);
  const info = useStore(s => s.info);
  const sidebar = useSidebarMode();
  const [adding, setAdding] = useState<"xtream" | "m3u" | null>(null);
  const [fmtLive, setFmtLive] = useSetting("live_format", "ts");
  const [readAhead, setReadAhead] = useSetting("read_ahead_mib", "32");
  const [audioOrder, setAudioOrder] = useSetting("audio_order", "french");
  const [closeMode, setCloseMode] = useSetting("close_to_tray", "1");
  const [country, setCountry] = useSetting("preferred_country", "FR");
  useEffect(() => {
    const t = window.setInterval(() => api.listSources().then(s => set({ sources: s })), 2000);
    api.listSources().then(s => set({ sources: s }));
    return () => clearInterval(t);
  }, []);
  return (
    <section className="view on">
      <div className="set">
        <h2>Settings</h2>
        <h3>Updates</h3>
        <UpdatesCard />
        <h3>Playlists</h3>
        {sources.map(s => <SourceCard key={s.id} s={s} />)}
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
        <h3>Groups</h3>
        <GroupsManager />
        <h3>Recordings</h3>
        <RecordingsFolder />
        <h3>Appearance</h3>
        <div className="card">
          <div className="opt">
            <div>Theme<small>{THEMES.find(t => t.id === theme)?.desc}</small></div>
            <Seg value={theme} options={THEMES.map(t => [t.id, t.name])} onPick={t => setLook(t, density)} />
          </div>
          <div className="opt">
            <div>Density<small>Row height in the guide. “TV” is a 10-foot layout</small></div>
            <Seg<Density> value={density} options={[["compact", "Compact"], ["comfortable", "Comfortable"], ["tv", "TV"]]} onPick={d => setLook(theme, d)} />
          </div>
          <div className="opt">
            <div>Sidebar<small>Overlay: opens over the page. Push: moves the page aside while it's open. Always open: labels always shown. Windows narrower than 1280 px use Overlay</small></div>
            <Seg<SidebarMode> value={sidebar} options={[["overlay", "Overlay"], ["push", "Push"], ["open", "Always open"]]} onPick={setSidebarMode} />
          </div>
        </div>
        <h3>Player</h3>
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
            <Seg value="on" options={[["on", "Always on"]]} onPick={() => undefined} />
          </div>
        </div>
        <h3>Search</h3>
        <div className="card">
          <div className="opt">
            <div>Preferred country<small>Channels from this country rank first</small></div>
            <Seg value={country} options={[["FR", "FR"], ["UK", "UK"], ["BE", "BE"], ["DE", "DE"], ["US", "US"]]} onPick={setCountry} />
          </div>
        </div>
      </div>
    </section>
  );
}
