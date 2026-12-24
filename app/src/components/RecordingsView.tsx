import { useEffect, useState } from "react";
import type { UnlistenFn } from "@tauri-apps/api/event";
import { api, on, type RecordingItem } from "../api";
import { chooseRecordingsFolder, playRecording, safely, toast } from "../actions";
import { useStore } from "../store";
import { cx, errText, fmt, fmtDay, hms, latest } from "../util";
import { Icon, Logo } from "./Icon";

type Filter = "all" | "recording" | "coming" | "saved" | "other";

const FILTERS: [Filter, string][] = [
  ["all", "All"],
  ["recording", "Recording"],
  ["coming", "Coming up"],
  ["saved", "Saved"],
  ["other", "Cancelled & failed"],
];

const LABEL: Record<RecordingItem["status"], string> = {
  recording: "Recording",
  paused: "Paused",
  scheduled: "Scheduled",
  queued: "Waiting for connection",
  done: "Saved",
  cancelled: "Cancelled",
  failed: "Failed",
};

const groupOf = (r: RecordingItem): Filter =>
  r.status === "recording" || r.status === "paused" ? "recording" : r.status === "scheduled" || r.status === "queued" ? "coming" : r.status === "done" ? "saved" : "other";

function bytes(n: number | null | undefined) {
  if (!n) return "";
  if (n >= 1e9) return `${(n / 1e9).toFixed(2)} GB`;
  if (n >= 1e6) return `${Math.round(n / 1e6)} MB`;
  return `${Math.max(1, Math.round(n / 1e3))} kB`;
}

function until(t: number, now: number) {
  if (t <= now) return "starting";
  const s = t - now;
  if (s < 90) return `in ${s} s`;
  if (s < 5400) return `in ${Math.round(s / 60)} min`;
  return `in ${Math.round(s / 3600)} h ${Math.round((s % 3600) / 60)} min`;
}

function listening(registered: Promise<UnlistenFn>, what: string, ready?: () => void) {
  let gone = false;
  let stop: UnlistenFn | null = null;
  registered.then(
    f => {
      if (gone) return f();
      stop = f;
      ready?.();
    },
    e => {
      toast(`Couldn't follow ${what}: ${errText(e)}`);
      if (!gone) ready?.();
    },
  );
  return () => {
    gone = true;
    stop?.();
  };
}

function Card({ r, now }: { r: RecordingItem; now: number }) {
  const g = groupOf(r);
  const recorded = r.status === "recording" ? Math.max(0, now - r.start) : null;
  const length = r.status === "done" && r.ended ? Math.max(0, Math.min(r.ended, r.stop) - r.start) : null;
  const act = (p: Promise<unknown>) => p.catch(e => toast(errText(e)));
  const pct = r.status === "recording" && r.stop > r.start ? Math.min(100, ((now - r.start) / (r.stop - r.start)) * 100) : 0;
  return (
    <article className={cx("rcard", `s-${r.status}`)}>
      <div className="rcard-logo">
        <Logo c={{ ini: r.channel.slice(0, 2).toUpperCase(), logo: null }} />
      </div>
      <div className="rcard-main">
        <div className="rcard-top">
          <span className={cx("rpill", `p-${g}`, r.status === "paused" && "paused-pill")}>
            {r.status === "recording" && <span className="rec-dot-sm" />}
            {LABEL[r.status]}
            {r.status === "scheduled" && <> · {until(r.start, now)}</>}
          </span>
          {r.catchup && <span className="badge catch"><Icon id="catchup" sm /> Catchup</span>}
        </div>
        <h3>{r.title}</h3>
        <div className="rcard-meta">
          <span>{r.channel}</span>
          <span>{fmtDay(r.start)} · {fmt(r.start)}–{fmt(r.status === "done" && r.ended ? Math.min(r.ended, r.stop) : r.stop)}</span>
          {length != null && <span>{hms(length)} recorded</span>}
          {recorded != null && <span>{hms(recorded)} so far</span>}
          {bytes(r.size) && <span>{bytes(r.size)}</span>}
        </div>
        {r.status === "recording" && (
          <div className="rprog"><i style={{ width: `${pct.toFixed(1)}%` }} /></div>
        )}
        {r.error && <div className="rcard-err">{r.error}</div>}
      </div>
      <div className="rcard-actions">
        {(r.status === "recording" || r.status === "paused") && (
          <>
            <button className="btn sm" onClick={() => act(r.status === "paused" ? api.resumeRecording() : api.pauseRecording())}>
              <Icon id={r.status === "paused" ? "play" : "pause"} sm /> {r.status === "paused" ? "Resume" : "Pause"}
            </button>
            <button className="btn sm" onClick={() => act(api.stopRecording())}><Icon id="stop" sm /> Stop</button>
          </>
        )}
        {(r.status === "scheduled" || r.status === "queued") && (
          <button className="btn sm" onClick={() => act(api.cancelRecording(r.id))}><Icon id="x" sm /> Cancel</button>
        )}
        {r.status === "done" && r.file && (
          <>
            <button className="btn sm pri" onClick={() => safely(playRecording, r)}><Icon id="play" sm fill /> Play</button>
            <button className="btn sm" onClick={() => act(api.showRecordingInFolder(r.id))}><Icon id="folder" sm /> Show in folder</button>
          </>
        )}
        {r.status !== "recording" && r.status !== "scheduled" && r.status !== "queued" && (
          <button className="btn sm ghost" onClick={() => act(api.deleteRecording(r.id, false))}>Remove from list</button>
        )}
        {r.status === "done" && r.file && (
          <button className="btn sm ghost danger" onClick={() => act(api.deleteRecording(r.id, true))}><Icon id="trash" sm /> Delete file</button>
        )}
      </div>
    </article>
  );
}

export function RecordingsView() {
  const [list, setList] = useState<RecordingItem[]>([]);
  const [dir, setDir] = useState<string | null>(null);
  const [filter, setFilter] = useState<Filter>("all");
  const [now, setNow] = useState(() => Math.floor(Date.now() / 1000));
  useEffect(() => {
    let live = true;
    const loads = latest();
    const load = () => {
      const current = loads.begin();
      api.listRecordings().then(
        l => {
          if (live && current()) setList(l);
        },
        e => {
          if (live && current()) toast(errText(e));
        },
      );
    };
    api.getSetting("recordings_dir").then(
      d => {
        if (live) setDir(d);
      },
      e => toast(`Couldn't read the recordings folder: ${errText(e)}`),
    );
    const t = window.setInterval(() => setNow(Math.floor(Date.now() / 1000)), 1000);
    const unChanged = listening(on.recordingChanged(load), "recording changes", load);
    const unSize = listening(on.recordingSize(p => setList(l => l.map(r => (r.id === p.id ? { ...r, size: p.size } : r)))), "recording sizes");
    return () => {
      live = false;
      clearInterval(t);
      unChanged();
      unSize();
    };
  }, []);
  const activeRec = useStore(s => s.activeRec);
  const shown = list.filter(r => filter === "all" || groupOf(r) === filter);
  const groups: Filter[] = ["recording", "coming", "saved", "other"];
  const counts = (f: Filter) => (f === "all" ? list.length : list.filter(r => groupOf(r) === f).length);
  const savedBytes = list.reduce((n, r) => n + (r.status === "done" && r.size ? r.size : 0), 0);
  const change = async () => {
    try {
      const d = await chooseRecordingsFolder();
      if (d) setDir(d);
    } catch (e) {
      toast(errText(e));
    }
  };
  return (
    <section className="view on rec-view">
      <div className="rec-head">
        <div>
          <h2>Recordings</h2>
          <small>
            {counts("saved")} saved{savedBytes ? ` · ${bytes(savedBytes)}` : ""}
            {counts("coming") ? ` · ${counts("coming")} coming up` : ""}
            {activeRec != null ? " · recording now" : ""}
          </small>
        </div>
        <div className="rec-folder">
          <span title={dir ?? ""}>{dir ?? "No folder yet"}</span>
          <button className="btn sm" onClick={change}>{dir ? "Change folder" : "Choose folder"}</button>
        </div>
      </div>
      <div className="rec-filters">
        {FILTERS.map(([f, label]) => (
          <button key={f} className={cx("chip", filter === f && "on")} onClick={() => setFilter(f)}>
            {label} <small>{counts(f)}</small>
          </button>
        ))}
      </div>
      <div className="rec-body">
        {list.length === 0 && (
          <div className="rec-empty">
            <Icon id="record" />
            <b>No recordings yet</b>
            <span>Right-click a programme in the Live TV guide and choose “Record this show…”, or press <kbd>R</kbd> while watching.</span>
          </div>
        )}
        {list.length > 0 && shown.length === 0 && <div className="rec-empty"><b>Nothing in this list</b></div>}
        {(filter === "all" ? groups : [filter]).map(g => {
          const items = shown.filter(r => groupOf(r) === g);
          if (!items.length) return null;
          return (
            <div key={g} className="rec-group">
              <h4>{FILTERS.find(f => f[0] === g)?.[1]}</h4>
              {items.map(r => (
                <Card key={r.id} r={r} now={now} />
              ))}
            </div>
          );
        })}
      </div>
    </section>
  );
}
