import { memo, useEffect, useLayoutEffect, useRef, useState } from "react";
import { api, type PlayerStats, type Track } from "../api";
import { cancelWaiting, closePlayer, openLive, safely, showOf, patchPlayer, setVolume, toast, toggleMute, togglePip, toggleRecord, togglePauseRecording, volumeStep, zapTo } from "../actions";
import { remember as rememberTrack } from "../tracks";
import { BusyWait } from "./BusyWait";
import { playNext } from "../vod";
import { ensureEpg, nextAfter, progAt } from "../epg";
import { pokePlayerUI } from "../keys";
import { useStore, type PlayerUI } from "../store";
import { codecName, cssPx, cx, errText, fmt, hms, IS_MAC } from "../util";
import { Icon, Img, Logo } from "./Icon";

const LANG: Record<string, string> = { fra: "Français", fre: "Français", fr: "Français", eng: "English", en: "English", ger: "Deutsch", deu: "Deutsch", spa: "Español", ita: "Italiano", ara: "العربية" };
const chTxt = (n?: number) => (n ? ({ 1: "1.0", 2: "2.0", 6: "5.1", 8: "7.1" } as Record<number, string>)[n] ?? `${n} ch` : "");
const num = (v: unknown) => (v == null || v === "" ? NaN : Number(v));
const trackLabel = (t: Track) =>
  [t.title || (t.lang ? LANG[t.lang] ?? t.lang : `Track ${t.id}`), codecName(t.codec), t.type === "audio" ? chTxt(t["demux-channel-count"]) : ""]
    .filter(Boolean)
    .join(" · ");

function resText(w: number, h: number) {
  if (!w || !h) return "";
  if (w / h >= 3) return `3D SBS ${w}×${h}`;
  return w >= 3200 || h >= 2000 ? "2160p" : w >= 1800 || h >= 1000 ? "1080p" : w >= 1200 || h >= 700 ? "720p" : `${h}p`;
}

function badges(st: PlayerStats | null) {
  if (!st) return [];
  const p = st.props;
  const w = num(p.width), h = num(p.height), fps = num(p["container-fps"]) || num(p["estimated-vf-fps"]);
  const pix = String(p["video-params/pixelformat"] ?? "");
  const gamma = String(p["video-params/gamma"] ?? "");
  const hdr = gamma === "pq" ? "HDR10" : gamma === "hlg" ? "HLG" : "";
  const vbr = num(p["video-bitrate"]);
  const tracks = p["track-list"] ?? [];
  const a = tracks.find(t => t.type === "audio" && t.selected);
  return [
    resText(w, h),
    fps ? `${Math.abs(fps - Math.round(fps)) < 0.01 ? Math.round(fps) : fps.toFixed(3)} fps` : "",
    codecName(tracks.find(t => t.type === "video" && t.selected)?.codec),
    /10/.test(pix) ? "10-bit" : "",
    hdr,
    a ? `${codecName(a.codec)} ${chTxt(a["demux-channel-count"])}` : "",
    vbr ? `${(vbr / 1e6).toFixed(1)} Mb/s` : "",
  ].filter(Boolean);
}

function spark(vals: number[], w: number, h: number, max: number, pad = 2) {
  if (!vals.length) return "";
  const n = Math.max(vals.length - 1, 1);
  return vals
    .map((v, i) => `${i ? "L" : "M"}${((i / n) * w).toFixed(1)},${(h - pad - Math.max(0, Math.min(1, v / max)) * (h - 2 * pad)).toFixed(1)}`)
    .join(" ");
}

function Line({ label, now, unit, vals, dashed, max, color }: { label: string; now: string; unit: string; vals: number[]; dashed?: number[]; max: number; color: string }) {
  const W = 300, H = 46;
  const top = Math.max(max, 1);
  const d = spark(vals, W, H, top);
  const area = d ? `${d} L${W},${H} L0,${H} Z` : "";
  return (
    <div className="nline">
      <div className="nhead"><span>{label}</span><b>{now}</b><small>{unit} · scale 0–{top.toFixed(top < 10 ? 1 : 0)}</small></div>
      <svg viewBox={`0 0 ${W} ${H}`} preserveAspectRatio="none" role="img" aria-label={`${label} over time`}>
        <line x1="0" x2={W} y1={H - 1} y2={H - 1} className="nbase" />
        {dashed && <path d={spark(dashed, W, H, top)} className="nref" />}
        {area && <path d={area} fill={color} opacity=".16" />}
        {d && <path d={d} className="nline-path" stroke={color} />}
      </svg>
    </div>
  );
}

function NetChart() {
  const net = useStore(s => s.net);
  const last = net[net.length - 1];
  const down = net.map(x => x.down);
  const buf = net.map(x => x.buf);
  const bit = net.map(x => x.bitrate);
  const peakBuf = Math.max(0, ...buf);
  const bitMax = Math.max(0, ...bit);
  const downMax = Math.max(bitMax * 2, 1);
  return (
    <div className="nchart">
      <Line label="Download" now={last ? `${last.down.toFixed(1)} Mb/s` : "—"} unit={`stream needs ${last && last.bitrate ? last.bitrate.toFixed(1) : "—"} Mb/s · dashed = bitrate · start-up burst clipped`} vals={down} dashed={bit} max={downMax} color="var(--ac)" />
      <Line label="Buffer ahead" now={last ? `${last.buf.toFixed(0)} MB` : "—"} unit={`cap ${Math.max(1, Math.round(peakBuf))} MB peak`} vals={buf} max={Math.max(peakBuf, 1)} color="#7BC47F" />
    </div>
  );
}

function Stats({ st }: { st: PlayerStats | null }) {
  const start = useStore(s => s.playStart);
  const statsAt = useStore(s => s.statsAt);
  const detail = useStore(s => s.playDetail);
  const p = st?.props ?? {};
  const tracks = st?.props["track-list"] ?? [];
  const v = tracks.find(t => t.type === "video" && t.selected);
  const a = tracks.find(t => t.type === "audio" && t.selected);
  const s = tracks.find(t => t.type === "sub" && t.selected);
  const cache = st?.props["demuxer-cache-state"];
  const row = (k: string, val: string, cls = "") => (
    <>
      <div className="k">{k}</div>
      <div className={cx("v", cls)}>{val || "—"}</div>
    </>
  );
  const sec = (t: string, rows: React.ReactNode) => (
    <div className="sg">
      <div className="sec">{t}</div>
      <div className="kv">{rows}</div>
    </div>
  );
  const fps = num(p["container-fps"]);
  const vfps = num(p["estimated-vf-fps"]);
  const ab = num(p["audio-bitrate"]);
  const vb = num(p["video-bitrate"]);
  const speed = num(p["cache-speed"]);
  return (
    <div className="stats">
      <header>
        <b>Stream info</b>
        <span className="conf measured" title="Read live from the player">
          Measured
        </span>
        <button className="x" onClick={() => patchPlayer({ stats: false })} aria-label="Close stream info">
          <Icon id="x" sm />
        </button>
      </header>
      <div className="grid">
        {sec("Video", <>
          {row("Resolution", p.width ? `${p.width}×${p.height}` : "")}
          {row("Frame rate", fps ? `${fps.toFixed(3)} fps${vfps ? ` (shown ${vfps.toFixed(2)})` : ""}` : "")}
          {row("Codec", codecName(v?.codec))}
          {row("Colour", [p["video-params/pixelformat"], p["video-params/gamma"], p["video-params/primaries"]].filter(Boolean).join(" · "))}
        </>)}
        {sec("Audio", <>
          {row("Track", a ? `${a.id} / ${tracks.filter(t => t.type === "audio").length} · ${trackLabel(a)}` : "")}
          {row("Format", [codecName(String(p["audio-codec-name"] ?? "")), chTxt(num(p["audio-params/channel-count"])), p["audio-params/samplerate"] ? `${Math.round(num(p["audio-params/samplerate"]) / 1000)} kHz` : ""].filter(Boolean).join(" · "))}
        </>)}
        {sec("Subtitles", row("Track", s ? trackLabel(s) : `Off · ${tracks.filter(t => t.type === "sub").length} available`))}
        <div className="sg netgraph" style={{ gridColumn: "1 / -1" }}>
          <div className="sec">Network · last 2.5 min</div>
          <NetChart />
        </div>
        {sec("Network", <>
          {row("Bitrate", vb ? `${(vb / 1e6).toFixed(2)} Mb/s video${ab ? ` + ${Math.round(ab / 1000)} kb/s audio` : ""}` : "", "live")}
          {row("Download", speed ? `${((speed * 8) / 1e6).toFixed(1)} Mb/s` : "idle", "live")}
          {row("Buffer", cache ? `${(cache["cache-duration"] ?? 0).toFixed(1)} s · ${((cache["fw-bytes"] ?? 0) / 1048576).toFixed(1)} MB ahead` : "", "live")}
        </>)}
        {sec("Playback", <>
          {row("Decoder", p["hwdec-current"] && p["hwdec-current"] !== "no" ? `${p["hwdec-current"]} · hardware` : "software")}
          {row("Output", String(p["current-vo"] ?? ""))}
          {row("Dropped", `${p["frame-drop-count"] ?? 0} output · ${p["decoder-frame-drop-count"] ?? 0} decoder`, "live")}
          {row("A/V sync", p.avsync != null ? `${num(p.avsync) >= 0 ? "+" : ""}${num(p.avsync).toFixed(3)} s` : "", "live")}
          {row("Display", p["display-width"] ? `${p["display-width"]}×${p["display-height"]} @ ${Math.round(num(p["display-fps"]))} Hz` : "")}
        </>)}
        {sec("Source", <>
          {row("Container", String(p["file-format"] ?? ""))}
          {row("Uptime", start == null || statsAt == null ? "" : hms((statsAt - start) / 1000))}
          {row("Last error", detail ?? "", "live")}
        </>)}
      </div>
    </div>
  );
}

function Menu({ st }: { st: PlayerStats | null }) {
  const tracks = st?.props["track-list"] ?? [];
  const audio = tracks.filter(t => t.type === "audio");
  const subs = tracks.filter(t => t.type === "sub");
  const pick = (prop: "aid" | "sid", id: number | "no") =>
    api.set(prop, String(id)).then(
      () => rememberTrack(prop, id === "no" ? null : tracks.find(t => t.id === id && t.type === (prop === "aid" ? "audio" : "sub")) ?? null),
      e => toast(errText(e)),
    );
  return (
    <div className="menu" onClick={e => e.stopPropagation()}>
      <h4>Audio</h4>
      {audio.length === 0 && <button disabled>No audio tracks yet</button>}
      {audio.map(t => (
        <button key={t.id} className={cx(t.selected && "on")} onClick={() => pick("aid", t.id)}>
          <Icon id="volume" sm /> {trackLabel(t)}
          <span className="ck">
            <Icon id="check" sm />
          </span>
        </button>
      ))}
      <h4>Subtitles</h4>
      <button className={cx(!subs.some(t => t.selected) && "on")} onClick={() => pick("sid", "no")}>
        Off
        <span className="ck">
          <Icon id="check" sm />
        </span>
      </button>
      {subs.map(t => (
        <button key={t.id} className={cx(t.selected && "on")} onClick={() => pick("sid", t.id)}>
          <Icon id="cc" sm /> {trackLabel(t)}
          <span className="ck">
            <Icon id="check" sm />
          </span>
        </button>
      ))}
      <h4>Video</h4>
      <button onClick={() => patchPlayer({ stats: true, menu: false })}>
        Stream info <kbd style={{ marginLeft: "auto" }}>I</kbd>
      </button>
    </div>
  );
}

export function Volume({ compact }: { compact?: boolean }) {
  const v = useStore(s => s.volume);
  const m = useStore(s => s.muted);
  return (
    <div
      className={cx("vol", compact && "compact", m && "muted")}
      onClick={e => e.stopPropagation()}
      onDoubleClick={e => e.stopPropagation()}
      onWheel={e => {
        e.stopPropagation();
        volumeStep(e.deltaY < 0 ? 1 : -1);
      }}
    >
      <button className="icon-btn" tabIndex={compact ? -1 : undefined} onClick={toggleMute} aria-label={m ? "Unmute (M)" : "Mute (M)"} title={m ? "Unmute (M)" : "Mute (M)"}>
        <Icon id={m || v === 0 ? "mute" : "volume"} sm={compact} />
      </button>
      <input
        type="range"
        min={0}
        max={100}
        step={1}
        value={v}
        tabIndex={-1}
        aria-label="Volume"
        style={{ "--p": `${v}%` } as React.CSSProperties}
        onChange={e => setVolume(Number(e.target.value), false)}
        onPointerUp={e => e.currentTarget.blur()}
      />
      {!compact && <span className="vn">{m ? "Muted" : v}</span>}
    </div>
  );
}

function VolumeOsd() {
  const flash = useStore(s => s.volFlash);
  const v = useStore(s => s.volume);
  const m = useStore(s => s.muted);
  if (!flash) return null;
  return (
    <div key={flash} className="vol-osd" aria-live="polite">
      <Icon id={m || v === 0 ? "mute" : "volume"} />
      <div className="vb"><i style={{ width: `${m ? 0 : v}%` }} /></div>
      <span>{m ? "Muted" : `${v}%`}</span>
    </div>
  );
}

function seekTo(e: React.MouseEvent<HTMLDivElement>, total: number) {
  e.stopPropagation();
  if (!total) return;
  const b = e.currentTarget.getBoundingClientRect();
  const f = Math.max(0, Math.min(1, (e.clientX - b.left) / b.width));
  safely(api.command, "seek", String(Math.floor(f * total)), "absolute");
}

function VodBar({ P, st }: { P: PlayerUI; st: PlayerStats | null }) {
  const v = P.vod!;
  const dur = num(st?.props.duration) || 0;
  const pos = P.ended ? dur : num(st?.props["time-pos"]) || 0;
  const pct = dur ? pos / dur : P.ended ? 1 : 0;
  const paused = st?.props.pause === "yes";
  return (
    <div className="bar vod-bar" onClick={e => e.stopPropagation()}>
      <Img className="thumb" src={v.poster} fallback={<span className="thumb" />} />
      <div className="lines">
        <div className="chn">
          <span className="badge q">{v.kind === "movie" ? "Movie" : "Episode"}</span>
          <span>{v.sub}</span>
        </div>
        <h2>{v.title}</h2>
        <div className="tm">
          <span>{hms(pos)}</span>
          <div className="track seekable" onClick={e => seekTo(e, dur)}>
            <i style={{ width: `${(Math.max(0, Math.min(1, pct)) * 100).toFixed(2)}%` }} />
            <span className="knob" style={{ left: `${(Math.max(0, Math.min(1, pct)) * 100).toFixed(2)}%` }} />
          </div>
          <span>{dur ? `-${hms(dur - pos)}` : ""}</span>
        </div>
        {v.next && (
          <div className="nx">
            Next <b>{`S${v.next.season} E${v.next.num} · ${v.next.title}`}</b>
          </div>
        )}
      </div>
      <div className="ctrls">
        <button className="icon-btn" onClick={() => safely(api.command, "seek", "-10")} aria-label="Back 10 seconds">
          <span className="skip">-10</span>
        </button>
        <button className="icon-btn" onClick={() => safely(api.command, "cycle", "pause")} aria-label={paused ? "Play" : "Pause"}>
          <Icon id={paused ? "play" : "pause"} />
        </button>
        <button className="icon-btn" onClick={() => safely(api.command, "seek", "30")} aria-label="Forward 30 seconds">
          <span className="skip">+30</span>
        </button>
        <Volume />
        {v.next && (
          <button className="icon-btn" onClick={() => safely(playNext)} aria-label="Next episode" title="Next episode (N)">
            <Icon id="next" />
          </button>
        )}
{IS_MAC && (
          <button className="icon-btn" onClick={() => togglePip()} aria-label="Picture in picture (W)" title="Picture in picture (W)">
            <Icon id="pip" />
          </button>
        )}
        <button className="icon-btn" onClick={() => patchPlayer({ menu: !P.menu })} aria-label="Audio and subtitles">
          <Icon id="cc" />
        </button>
        <button className="icon-btn" onClick={() => safely(closePlayer)} aria-label="Close player">
          <Icon id="x" />
        </button>
      </div>
    </div>
  );
}

function Ended({ P }: { P: PlayerUI }) {
  const v = P.vod!;
  return (
    <div className="ended" onClick={e => e.stopPropagation()}>
      {v.next ? (
        <>
          <small>Up next</small>
          <b>{`S${v.next.season} E${v.next.num} · ${v.next.title}`}</b>
          <div className="btns">
            <button className="btn pri" autoFocus onClick={() => safely(playNext)}>
              <Icon id="play" sm /> Play next <kbd>Enter</kbd>
            </button>
            <button className="btn" onClick={() => safely(closePlayer)}>
              Close <kbd>Esc</kbd>
            </button>
          </div>
        </>
      ) : (
        <>
          <small>Finished</small>
          <b>{v.title}</b>
          <div className="btns">
            <button className="btn" autoFocus onClick={() => safely(closePlayer)}>
              Close <kbd>Esc</kbd>
            </button>
          </div>
        </>
      )}
    </div>
  );
}

const OVERSCAN_ROWS = 6;
const EPG_BLOCK = 30;

const ChannelList = memo(function ChannelList() {
  const open = useStore(s => s.player?.list ?? false);
  const lf = useStore(s => s.player?.lf ?? 0);
  const current = useStore(s => s.player?.channel?.id);
  const channels = useStore(s => s.channels);
  const now = useStore(s => s.now);
  const density = useStore(s => s.density);
  useStore(s => s.epgVersion);
  const generation = useStore(s => s.epgGeneration);
  const ref = useRef<HTMLDivElement>(null);
  const [vp, setVp] = useState<{ top: number; h: number } | null>(null);
  const [rowH, setRowH] = useState(() => cssPx("--ci"));
  const [measuredFor, setMeasuredFor] = useState(density);
  if (measuredFor !== density) {
    setMeasuredFor(density);
    setRowH(cssPx("--ci"));
  }

  useEffect(() => {
    const el = ref.current;
    if (!el) return;
    const ro = new ResizeObserver(() => setVp({ top: el.scrollTop, h: el.clientHeight }));
    ro.observe(el);
    return () => ro.disconnect();
  }, []);

  useLayoutEffect(() => {
    const el = ref.current;
    if (!el || !open) return;
    const top = lf * rowH;
    if (top < el.scrollTop) el.scrollTop = top;
    else if (top + rowH > el.scrollTop + el.clientHeight) el.scrollTop = top + rowH - el.clientHeight;
    setVp({ top: el.scrollTop, h: el.clientHeight });
  }, [open, lf, rowH]);

  const r0 = vp ? Math.max(0, Math.floor(vp.top / rowH) - OVERSCAN_ROWS) : 0;
  const r1 = vp ? Math.min(channels.length, Math.ceil((vp.top + vp.h) / rowH) + OVERSCAN_ROWS) : 0;
  const rows = open ? channels.slice(r0, r1) : [];
  const hour = Math.floor(now / 3600) * 3600;
  const b0 = Math.floor(r0 / EPG_BLOCK) * EPG_BLOCK;
  const b1 = Math.ceil(r1 / EPG_BLOCK) * EPG_BLOCK;
  useEffect(() => {
    const vis = open ? channels.slice(b0, b1) : [];
    if (vis.length) ensureEpg(vis, hour, hour + 3600);
  }, [open, channels, b0, b1, hour, generation]);

  return (
    <div className={cx("clist", open && "open")} onClick={e => e.stopPropagation()}>
      <header>
        <Icon id="list" /> Channels<small>{channels.length} channels</small>
      </header>
      <div className="items" ref={ref} onScroll={e => setVp({ top: e.currentTarget.scrollTop, h: e.currentTarget.clientHeight })}>
        {open && (
          <>
            <div style={{ height: r0 * rowH }} />
            {rows.map((x, j) => {
              const i = r0 + j;
              const xp = progAt(x, now);
              return (
                <button key={x.id} className={cx("ci", x.id === current && "on", i === lf && "kf")} onClick={() => { patchPlayer({ list: false }); safely(zapTo, x); }}>
                  <span className="num">{x.num}</span>
                  <Logo c={x} />
                  <span style={{ minWidth: 0 }}>
                    <b>{x.dn}</b>
                    <small>{xp ? xp[3] : "No information"}</small>
                    {xp && (
                      <div className="pb">
                        <i style={{ width: `${(((now - xp[1]) / (xp[2] - xp[1])) * 100).toFixed(0)}%` }} />
                      </div>
                    )}
                  </span>
                </button>
              );
            })}
            <div style={{ height: (channels.length - r0 - rows.length) * rowH }} />
          </>
        )}
      </div>
    </div>
  );
});

export function Player() {
  const P = useStore(s => s.player);
  const open = P != null;
  const st = useStore(s => s.stats);
  const now = useStore(s => s.now);
  const channels = useStore(s => s.channels);
  const playState = useStore(s => s.playState);
  const playError = useStore(s => s.playError);
  useStore(s => s.epgVersion);
  const activeRec = useStore(s => s.activeRec);
  const recPaused = useStore(s => s.recPaused);
  useEffect(() => {
    if (open) pokePlayerUI();
  }, [open]);
  if (!P) return null;
  const c = P.channel;
  const list = P.mode === "live" ? channels : [];
  const live = c && P.mode !== "catchup" ? progAt(c, now) : undefined;
  const p = P.mode === "catchup" ? P.show : live ? showOf(live) : null;
  const pos = num(st?.props["time-pos"]);
  const dur = num(st?.props.duration);
  let pct = 0, l = "", r = "", total = 0;
  if (P.mode === "catchup" && p) {
    total = dur || p.stop - p.start;
    pct = pos && total ? pos / total : 0;
    l = fmt(p.start + (pos || 0));
    r = fmt(p.stop);
  } else if (p) {
    pct = (now - p.start) / (p.stop - p.start);
    l = fmt(p.start);
    r = fmt(p.stop);
  }
  const nx = c && p ? nextAfter(c, p.stop) : undefined;
  const bs = badges(st);
  const paused = st?.props.pause === "yes";
  return (
    <div
      className={cx("player", (P.ui || P.ended) && "ui", P.list && "list-open")}
      onMouseMove={pokePlayerUI}
      onContextMenu={e => {
        e.preventDefault();
        patchPlayer({ menu: !P.menu });
      }}
      onClick={() => {
        if (P.list || P.menu) patchPlayer({ list: false, menu: false });
      }}
      onDoubleClick={() => safely(closePlayer)}
      onWheel={e => {
        if ((e.target as HTMLElement).closest(".clist, .menu, .stats")) return;
        volumeStep(e.deltaY < 0 ? 1 : -1);
      }}
    >
      <VolumeOsd />
      {playState === "opening" && <div className="state">{P.vod ? "Opening…" : "Opening stream…"}</div>}
      {playState === "reconnecting" && <div className="state">{playError}</div>}
      {playState === "waiting" && <BusyWait onCancel={cancelWaiting} />}
      {playState === "error" && <div className="state">{playError ?? "Playback failed"}</div>}
      {P.ended && P.vod && <Ended P={P} />}
      <div className="ui-layer">
        <div className="player-top">
          {bs.map(b => (
            <span key={b} className={cx("badge q", /HDR|HLG/.test(b) && "hdr")}>
              {b}
            </span>
          ))}
          <button className="badge q info-btn" onClick={e => { e.stopPropagation(); patchPlayer({ stats: !P.stats }); }} title="Stream info (I)">
            i
          </button>
        </div>
        {P.vod ? (
          <VodBar P={P} st={st} />
        ) : c ? (
          <div className="bar" onClick={e => e.stopPropagation()}>
            <Logo c={c} />
            <div className="lines">
              <div className="chn">
                <span className="num">{c.num}</span>
                <span>{c.dn}</span>
                {P.mode === "catchup" ? (
                  <span className="badge catch">
                    <Icon id="catchup" sm /> Catchup
                  </span>
                ) : playState === "waiting" ? (
                  <span className="badge wait">Waiting</span>
                ) : playState !== "error" && (
                  <span className="badge live">Live</span>
                )}
                {activeRec != null && <span className={cx("badge rec", recPaused && "paused")}>{recPaused ? "Paused" : "REC"}</span>}
                {activeRec != null && (
                  <span className="recctl">
                    <button className="recbtn-ctl" onClick={() => safely(togglePauseRecording)} aria-label={recPaused ? "Resume recording (P)" : "Pause recording (P)"} title={recPaused ? "Resume recording (P). The feed keeps playing either way" : "Pause the recording only. The feed keeps playing (P)"}>
                      <Icon id={recPaused ? "play" : "pause"} sm />
                      <span>{recPaused ? "Resume rec" : "Pause rec"}</span>
                    </button>
                    <button className="recbtn-ctl" onClick={() => safely(toggleRecord)} aria-label="Stop recording (R)" title="Stop the recording only. The feed keeps playing (R)">
                      <Icon id="stop" sm />
                      <span>Stop rec</span>
                    </button>
                  </span>
                )}
              </div>
              <h2>{p ? p.title : "No programme information"}</h2>
              <div className="tm">
                <span>{l}</span>
                <div className={cx("track", P.mode === "catchup" && "seekable")} onClick={P.mode === "catchup" ? e => seekTo(e, total) : undefined}>
                  <i style={{ width: `${Math.max(0, Math.min(100, pct * 100)).toFixed(1)}%` }} />
                  {P.mode !== "live" && <span className="knob" style={{ left: `${(pct * 100).toFixed(1)}%` }} />}
                </div>
                <span>{r}</span>
              </div>
              {nx && (
                <div className="nx">
                  Next <b>{nx[3]}</b> · {fmt(nx[1])}
                </div>
              )}
            </div>
            <div className="ctrls">
              {P.mode === "catchup" && c && (
                <button className="icon-btn golive" onClick={() => safely(openLive, c)} aria-label="Go to live (L)" title="Go to live (L)">
                  <span className="live-dot" />
                  <span className="lbl">Live</span>
                </button>
              )}
              {P.mode !== "live" && (
                <button className="icon-btn" onClick={() => safely(api.command, "cycle", "pause")} aria-label={paused ? "Play" : "Pause"}>
                  <Icon id={paused ? "play" : "pause"} />
                </button>
              )}
              {activeRec == null && <button className="icon-btn recbtn" onClick={() => safely(toggleRecord)} aria-label="Record (R)" title="Record (R)">
                <span className="recbtn-dot" />
              </button>}
              <Volume />
              {list.length > 0 && (
                <button className="icon-btn" onClick={() => patchPlayer({ list: !P.list, lf: Math.max(0, list.findIndex(x => x.id === c.id)) })} aria-label="Channels">
                  <Icon id="list" />
                </button>
              )}
              {IS_MAC && (
                <button className="icon-btn" onClick={() => togglePip()} aria-label="Picture in picture (W)" title="Picture in picture (W)">
                  <Icon id="pip" />
                </button>
              )}
              <button className="icon-btn" onClick={() => patchPlayer({ menu: !P.menu })} aria-label="Audio and subtitles">
                <Icon id="cc" />
              </button>
              <button className="icon-btn" onClick={() => safely(closePlayer)} aria-label="Stop and close (Esc)">
                <Icon id="x" />
              </button>
            </div>
          </div>
        ) : null}
      </div>
      {P.zap && <div className="zap">{P.zap}</div>}
      {list.length > 0 && c && <ChannelList />}
      {P.menu && <Menu st={st} />}
      {P.stats && <Stats st={st} />}
    </div>
  );
}
