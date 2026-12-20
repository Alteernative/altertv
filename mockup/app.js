/* IPTV mockup — vanilla JS, real cached provider data (window.DATA). No network calls except logos/posters. */
(() => {
const D = window.DATA;
const $ = (s, el = document) => el.querySelector(s);
const $$ = (s, el = document) => [...el.querySelectorAll(s)];
const esc = s => String(s ?? "").replace(/[&<>"]/g, c => ({ "&": "&amp;", "<": "&lt;", ">": "&gt;", '"': "&quot;" }[c]));
const T0 = Date.now();
const now = () => D.now + Math.floor((Date.now() - T0) / 1000);
const fmt = t => new Date(t * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });
const fmtDay = t => new Date(t * 1000).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" });
const mins = s => Math.round(s / 60);
const icon = (id, cls = "") => `<svg class="i ${cls}"><use href="#i-${id}"/></svg>`;

/* ───────────── Data prep ───────────── */
D.channels.forEach((c, k) => {
  c.k = k;
  const m = c.name.match(/^([A-Z]{2,4})\s*[★✪◉❖]\s*/);
  c.cc = m ? m[1] : "";
  let n = c.name.replace(/^([A-Z]{2,4})\s*[★✪◉❖]\s*/, "").replace(/[◉]/g, "").trim();
  const q = n.match(/\b(4K|UHD|FHD|HEVC|HD|SD)\b/i);
  c.q = q ? q[1].toUpperCase() : "";
  c.dn = n.replace(/\b(4K|UHD|FHD|HEVC|HD|SD)\b/gi, "").replace(/\s{2,}/g, " ").replace(/[\s:|-]+$/, "").trim() || n;
  c.ini = c.dn.replace(/[^A-Za-z0-9+ ]/g, "").split(" ").filter(Boolean).slice(0, 2).map(w => w[0]).join("").toUpperCase() || "TV";
});
const groupById = Object.fromEntries(D.groups.map(g => [g.id, g]));
D.groups.forEach(g => {
  const m = g.name.match(/^([A-Z]{2,4})\s*❖\s*(.*)$/);
  g.cc = m ? m[1] : ""; g.dn = m ? m[2] : g.name;
});
const progs = c => D.epg[c.epg] || [];
const progAt = (c, t) => progs(c).find(p => p[0] <= t && t < p[1]);
const nextAfter = (c, t) => progs(c).find(p => p[0] >= t);
const hasCatchup = (c, p) => c.archive && p[1] <= now() && p[0] >= now() - c.archiveDays * 86400;
const logo = (c, cls = "logo") => `<span class="${cls}" data-i="${esc(c.ini)}">${c.logo ? `<img loading="lazy" src="${esc(c.logo)}" alt="" onerror="this.remove()">` : ""}</span>`;
const isM6 = c => /^M6\b/.test(c.dn);
const norm = s => (s || "").normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLowerCase()
  .replace(/[^\w\s+]/g, " ").replace(/\b(fhd|uhd|hd|sd|4k|hevc|vip)\b/g, " ").replace(/\s+/g, " ").trim();
D.channels.forEach(c => c.nn = norm(c.dn));

/* ───────────── State ───────────── */
const S = {
  view: "live", group: "8730", row: 0, pi: 0, ft: now(), zone: "grid", gfocus: 0, rfocus: 0,
  playing: null, prevPlaying: null,
  fav: new Set(), recent: [], reminders: new Map(), watched: new Set(["1099536", "1099537"]),
  vodTab: "movies", season: "1",
};
// sensible defaults: favourites
["TF1", "France 2", "M6", "Canal+", "BeIN Sports 1", "RMC Sport 1", "Arte", "France 24", "BFM TV"].forEach(n => {
  const c = D.channels.find(c => c.dn.toLowerCase() === n.toLowerCase());
  if (c) S.fav.add(c.k);
});

/* ───────────── EPG window ───────────── */
const PPM = 6.4;                                    // px per minute → 30 min = 192px
const WIN0 = Math.floor((D.now - 5 * 3600) / 1800) * 1800;
const WIN1 = WIN0 + 16 * 3600;
const X = t => (Math.max(WIN0, Math.min(WIN1, t)) - WIN0) / 60 * PPM;

function rowsFor(gid) {
  if (gid === "fav") return D.channels.filter(c => S.fav.has(c.k));
  if (gid === "recent") return S.recent.map(k => D.channels[k]);
  if (gid === "reminders") {                  // channels with upcoming reminders, soonest first
    const first = new Map();
    for (const r of activeReminders()) if (!first.has(r.k)) first.set(r.k, r.start);
    return [...first.keys()].map(k => D.channels[k]);
  }
  return D.channels.filter(c => c.group === gid);
}
let ROWS = [], RP = [];                              // channels + visible programmes per row

function rowProgs(c) {
  const ps = progs(c).filter(p => p[1] > WIN0 && p[0] < WIN1);
  return ps.length ? ps : [[WIN0, WIN1, "No programme information", "", true]];
}

/* ───────────── Reminders ─────────────
   Keyed per exact channel variant + start; value keeps enough to list it. */
const remKey = (c, p) => `${c.k}|${p[0]}`;
function activeReminders() {                   // drops expired ones, sorted by start
  const t = now();
  for (const [key, r] of S.reminders) if (r.start <= t) S.reminders.delete(key);
  return [...S.reminders.values()].sort((a, b) => a.start - b.start);
}
const LIBRARY_N = 3;                           // Favourites, Recently watched, Reminders

/* ───────────── Groups ───────────── */
function groupList() {
  const items = [
    { id: "fav", dn: "Favourites", ic: "star", count: S.fav.size },
    { id: "recent", dn: "Recently watched", ic: "history", count: S.recent.length },
    { id: "reminders", dn: "Reminders", ic: "bell", count: activeReminders().length },
    ...D.groups.map(g => ({ id: g.id, dn: g.dn, cc: g.cc, count: g.count })),
  ];
  return items;
}
function renderGroups() {
  const items = groupList();
  const el = $("#groups");
  el.innerHTML = items.map((g, i) => (i === LIBRARY_N ? `<h3>Groups</h3>` : "") +
    `<button class="grp ${g.id === S.group ? "on" : ""} ${S.zone === "groups" && S.gfocus === i ? "kfocus" : ""}" data-g="${g.id}" data-gi="${i}">
      ${g.ic ? icon(g.ic, "sm") : `<span class="flag">${esc(g.cc || "··")}</span>`}
      <span class="nm">${esc(g.dn)}</span><span class="n">${g.count}</span></button>`).join("");
  el.insertAdjacentHTML("afterbegin", `<h3>Library</h3>`);
}

/* ───────────── EPG grid ───────────── */
function renderGrid(keepScroll = false) {
  const epg = $("#epg");
  const sl = epg.scrollLeft, st = epg.scrollTop;
  ROWS = rowsFor(S.group);
  RP = ROWS.map(rowProgs);
  const W = (WIN1 - WIN0) / 60 * PPM;
  const t = now();
  let h = `<div class="epg-inner" style="width:calc(var(--chan) + ${W}px)">`;
  h += `<div class="tl"><div class="corner">${fmtDay(t)}</div>`;
  for (let s = WIN0; s < WIN1; s += 1800) h += `<div class="slot" style="left:calc(var(--chan) + ${X(s)}px);width:${30 * PPM}px">${fmt(s)}</div>`;
  h += `</div>`;
  if (!ROWS.length) h += `<div style="position:sticky;left:0;width:min(560px,60vw);padding:40px 24px;color:var(--tx3)">${S.group === "recent" ? "Channels you watch will appear here." : S.group === "reminders" ? "No reminders yet — press Enter on an upcoming programme to set one." : "No channels — press F on a channel to add it to favourites."}</div>`;
  ROWS.forEach((c, r) => {
    h += `<div class="erow" data-r="${r}"><div class="ch" data-r="${r}"><span class="num">${c.num}</span>${logo(c)}
      <span class="cn"><b>${esc(c.dn)}</b><span>${c.q ? `<span class="q">${c.q}</span>` : ""}${c.archive ? `<span class="q" title="Catchup ${c.archiveDays}d">${icon("catchup", "sm")}</span>` : ""}
      ${S.fav.has(c.k) ? `<span class="star">${icon("star", "sm fill")}</span>` : ""}${S.playing === c.k ? `<span class="eq"><i></i><i></i><i></i></span>` : ""}</span></span></div>
      <div class="pl" style="width:${W}px">`;
    RP[r].forEach((p, i) => {
      const none = p[4];
      const cls = none ? "none" : p[1] <= t ? "past" : p[0] <= t ? "now" : "fut";
      const pct = cls === "now" ? Math.round((t - p[0]) / (p[1] - p[0]) * 100) : 0;
      const w = Math.max(0, X(p[1]) - X(p[0]) - 3);
      if (w < 46) { h += `<div class="pg ${cls} tiny ${!none && S.reminders.has(remKey(c, p)) ? "remind" : ""}" data-r="${r}" data-p="${i}" title="${esc(p[2])} · ${fmt(p[0])}" style="left:${X(p[0])}px;width:${w}px;--pct:${pct}%"></div>`; return; }
      h += `<div class="pg ${cls}" data-r="${r}" data-p="${i}" style="left:${X(p[0])}px;width:${w}px;--pct:${pct}%">
        <div class="t">${!none && hasCatchup(c, p) ? icon("catchup", "sm") : ""}${!none && S.reminders.has(remKey(c, p)) ? `<span class="rem">${icon("bell", "sm")}</span>` : ""}<span style="overflow:hidden;text-overflow:ellipsis">${esc(p[2])}</span></div>
        ${none ? "" : `<div class="h">${fmt(p[0])} – ${fmt(p[1])}</div>`}</div>`;
    });
    h += `</div></div>`;
  });
  h += `<div class="nowline" id="nowline"></div><div class="nowpill" id="nowpill"></div></div>`;
  epg.innerHTML = h;
  positionNow();
  if (!keepScroll && S.group === "reminders" && ROWS.length) {   // land on the first reminded programme, not "now"
    const r0 = activeReminders().find(r => r.k === ROWS[Math.min(S.row, ROWS.length - 1)].k);
    if (r0) S.ft = r0.start + 1;
  }
  if (keepScroll && S.gridInit) { epg.scrollLeft = sl; epg.scrollTop = st; }
  else { epg.scrollLeft = Math.max(0, X(t) - 2.2 * 30 * PPM); epg.scrollTop = 0; S.gridInit = epg.clientWidth > 0; }
  S.row = Math.min(S.row, Math.max(0, ROWS.length - 1));
  if (ROWS.length) pickAt(S.row, S.ft, S.group === "reminders" && !keepScroll); else renderInfo();
}
function positionNow() {
  const x = `calc(var(--chan) + ${X(now())}px)`;
  const l = $("#nowline"), p = $("#nowpill");
  if (!l) return;
  l.style.left = x; p.style.left = x; p.textContent = fmt(now());
}
function pickAt(r, t, scroll = true) {
  const ps = RP[r] || [];
  let i = ps.findIndex(p => p[0] <= t && t < p[1]);
  if (i < 0) i = t < (ps[0] || [0])[0] ? 0 : ps.length - 1;
  select(r, i, scroll);
}
function select(r, i, scroll = true) {
  $$(".pg.sel, .erow.sel").forEach(e => e.classList.remove("sel"));
  S.row = r; S.pi = i;
  const row = $(`.erow[data-r="${r}"]`);
  const el = row && $(`.pg[data-p="${i}"]`, row);
  if (row) row.classList.add("sel");
  if (el) {
    el.classList.add("sel");
    if (scroll) el.scrollIntoView({ block: "nearest", inline: "nearest" });
  }
  renderInfo();
}
const curChan = () => ROWS[S.row];
const curProg = () => (RP[S.row] || [])[S.pi];

/* ───────────── Info panel + preview ───────────── */
function statusOf(c, p) {
  const t = now();
  if (!p || p[4]) return { k: "none" };
  if (p[0] <= t && t < p[1]) return { k: "live", pct: (t - p[0]) / (p[1] - p[0]), left: mins(p[1] - t) };
  if (p[1] <= t) return { k: hasCatchup(c, p) ? "catch" : "past" };
  return { k: "soon", in: mins(p[0] - t) };
}
function renderInfo() {
  const c = curChan(), p = curProg();
  const el = $("#info");
  if (!c) { el.innerHTML = ""; renderPreview(); return; }
  const st = statusOf(c, p);
  const nx = p && !p[4] ? nextAfter(c, p[1]) : null;
  const badge = { live: `<span class="badge live">Live</span>`, catch: `<span class="badge catch">${icon("catchup", "sm")} Catchup</span>`, soon: `<span class="badge soon">In ${st.in >= 60 ? Math.floor(st.in / 60) + "h " : ""}${st.in % 60} min</span>`, past: `<span class="badge q">Aired</span>`, none: "" }[st.k];
  const action = { live: S.playing === c.k ? "Full screen" : "Watch", catch: "Watch from start", soon: S.reminders.has(remKey(c, p)) ? "Remove reminder" : "Set reminder", past: "Watch live", none: "Watch" }[st.k];
  el.innerHTML = `
    <div class="row1">${logo(c, "logo chlogo")}<span><b style="color:var(--tx)">${c.num} · ${esc(c.dn)}</b> ${c.q ? `<span class="badge q">${c.q}</span>` : ""}</span>
      <span style="color:var(--tx3)">${esc(groupById[c.group]?.name || "")}</span><span class="clock" id="clock">${fmt(now())}</span></div>
    <h1>${esc(p ? p[2] : "")}</h1>
    <div class="meta">${badge}${p && !p[4] ? `<span>${fmtDay(p[0])} · ${fmt(p[0])} – ${fmt(p[1])}</span><span>· ${mins(p[1] - p[0])} min</span>` : ""}
      ${st.k === "live" ? `<span>· ${st.left} min left</span>` : ""}</div>
    ${st.k === "live" ? `<div class="prog"><i style="width:${(st.pct * 100).toFixed(1)}%"></i></div>` : ""}
    <p>${esc(p && p[3] ? p[3] : p && p[4] ? "This channel has no EPG data. You can match it manually to an EPG source in channel options." : "No description.")}</p>
    <div class="next">${nx ? `<span>Next <b>${esc(nx[2])}</b> · ${fmt(nx[0])}</span>` : ""}
      <span class="act"><kbd>Enter</kbd> ${action}  <kbd>F</kbd> ${S.fav.has(c.k) ? "Unfavourite" : "Favourite"}</span></div>`;
  renderPreview();
}
function renderPreview() {
  const el = $("#preview");
  if (S.playing == null) {
    el.className = "preview empty";
    el.innerHTML = `<div>${icon("tv")}<br><br>Select a channel and press <kbd>Enter</kbd><br>to start the preview</div>`;
    return;
  }
  const c = D.channels[S.playing], p = progAt(c, now());
  el.className = "preview";
  el.innerHTML = (isM6(c) ? `<img class="frame" src="preview-m6.jpg" alt="">`
    : `<div class="ph">${c.logo ? `<img class="big" src="${esc(c.logo)}" alt="" onerror="this.outerHTML='<div class=big-i>${esc(c.ini)}</div>'">` : `<div class="big-i">${esc(c.ini)}</div>`}<small>LIVE VIDEO (mpv)</small></div>`) +
    `<div class="max">${icon("max", "sm")}</div>
     <div class="ov"><span class="badge live">Live</span><b>${c.num} ${esc(c.dn)}</b><span class="muted">${esc(p ? p[2] : "")}</span></div>`;
}

/* ───────────── Playback ───────────── */
function tune(k) {
  if (S.playing === k) return;
  S.prevPlaying = S.playing;
  S.playing = k;
  S.recent = [k, ...S.recent.filter(x => x !== k)].slice(0, 30);
  renderGroups();
  if (S.view === "live" || S.view === "guide") renderGrid(true);
  toast(`${icon("play", "sm fill")} Tuned to ${D.channels[k].dn}  ·  1/1 connection`);
}
function activate() {
  const c = curChan(), p = curProg();
  if (!c) return;
  const st = statusOf(c, p);
  if (st.k === "catch") return openPlayer({ k: c.k, mode: "catchup", prog: p });
  if (st.k === "soon") {
    const key = remKey(c, p);
    S.reminders.has(key) ? S.reminders.delete(key) : S.reminders.set(key, { k: c.k, start: p[0], stop: p[1], title: p[2] });
    toast(`${icon("bell", "sm")} ${S.reminders.has(key) ? "Reminder set" : "Reminder removed"}: ${p[2]} · ${fmt(p[0])}`);
    renderGroups(); renderGrid(true); return;
  }
  if (S.playing === c.k || S.view === "guide") { tune(c.k); return openPlayer({ k: c.k, mode: "live" }); }
  tune(c.k);
}

/* ───────────── Stream info ─────────────
   Three confidence levels, always shown:
   measured  = our own ffprobe tests (research/NOTES.md)
   provider  = ffprobe summary shipped in get_vod_info / get_series_info
   estimated = guessed from the channel name — never probed (names lie: "4K" movie was 3D SBS)
   In the real app every value comes live from mpv properties. */
const CODEC = { h264: "H.264", hevc: "HEVC", aac: "AAC", ac3: "AC3", eac3: "E-AC3", truehd: "TrueHD", hdmv_pgs_subtitle: "PGS", ass: "ASS", subrip: "SRT" };
const LANG = { fra: "Français", fre: "Français", eng: "English" };
const chTxt = n => ({ 1: "1.0", 2: "2.0", 6: "5.1", 8: "7.1" }[n] || n + " ch");
const fpsNum = f => { if (!f) return null; const [a, b] = String(f).split("/").map(Number); return b ? a / b : a; };
const fpsTxt = n => !n ? "—" : Math.abs(n - Math.round(n)) < .01 ? String(Math.round(n)) : n.toFixed(3);
const isSbs = v => v.sbs || (v.w && v.h && v.w / v.h >= 3);            // side-by-side 3D (e.g. 3840×1080)
const resTxt = v => isSbs(v) ? `3D SBS ${v.w}×${v.h}`                   // grade by either dimension: scope 4K is 3840×1744
  : v.w >= 3200 || v.h >= 2000 ? "2160p" : v.w >= 1800 || v.h >= 1000 ? "1080p" : v.w >= 1200 || v.h >= 700 ? "720p" : v.h + (v.scan === "Interlaced" ? "i" : "p");
const LIVE_M6 = {
  video: { codec: "h264", profile: "High", w: 1920, h: 1080, fps: 25, bit: 8, hdr: "SDR", primaries: "BT.709", scan: "Progressive" },
  audio: [{ codec: "aac", profile: "LC", ch: 2, rate: 48000, lang: "fra", title: "Français" }], subs: [], container: "MPEG-TS",
};
const MEASURED = {
  "live:2632": { ...LIVE_M6, kbps: 9190, transport: "HTTP 302 → edge edge.example", firstByte: "0.53 s", note: "ffprobe of an 8 s sample" },
  "catchup:2632": { ...LIVE_M6, kbps: 8558, transport: "HTTP 302 → timeshift.php · edge 185.89.249.x", firstByte: "0.68 s", note: "ffprobe of a catchup sample" },
  "movie:1386014": {
    video: { codec: "h264", profile: "High", w: 3840, h: 1080, fps: 24000 / 1001, bit: 8, hdr: "SDR", primaries: "BT.709", scan: "Progressive", sbs: true },
    audio: [{ codec: "eac3", ch: 6, rate: 48000, lang: "fre", title: "VFQ" }, { codec: "ac3", ch: 6, rate: 48000, lang: "fre", title: "VFF" }, { codec: "truehd", ch: 8, rate: 48000, lang: "eng", title: "ENG" }],
    subs: [{ codec: "hdmv_pgs_subtitle", lang: "fre", title: "VFQ Forced" }, { codec: "hdmv_pgs_subtitle", lang: "fre", title: "VFF Forced" }, { codec: "hdmv_pgs_subtitle", lang: "fre", title: "FR Full" }, { codec: "hdmv_pgs_subtitle", lang: "eng", title: "ENG SDH" }],
    container: "Matroska (MKV)", size: "28.0 GB", kbps: 35044, transport: "HTTP 206 range → edge 185.89.249.x", firstByte: "0.46 s", note: "ffprobe of the first 3 MB" },
  "episode:1099536": {
    video: { codec: "hevc", profile: "Main 10", w: 3840, h: 2160, fps: 24000 / 1001, bit: 10, hdr: "HDR10", primaries: "BT.2020 · PQ (SMPTE 2084)", scan: "Progressive" },
    audio: [{ codec: "eac3", ch: 6, rate: 48000, lang: "fre", title: "French" }],
    subs: [{ codec: "ass", lang: "fre", title: "French Forced" }, { codec: "ass", lang: "fre", title: "French Full" }],
    container: "Matroska (MKV)", size: "1.76 GB", kbps: 4401, transport: "HTTP 206 range → edge edge.example", firstByte: "0.53 s", note: "ffprobe of the first 4 MB" },
};
function fromProvider(p) {                     // get_vod_info / get_series_info → info.video/audio/bitrate
  if (!p || !p.vcodec) return null;
  const hdr = p.transfer === "smpte2084" ? "HDR10" : p.transfer === "arib-std-b67" ? "HLG" : "SDR";
  return { conf: "provider", note: "provider metadata (get_*_info)",
    video: { codec: p.vcodec, profile: p.profile, w: p.w, h: p.h, fps: fpsNum(p.fps), bit: /10/.test(p.pix || "") ? 10 : 8, hdr, primaries: p.primaries === "bt2020" ? "BT.2020" : "BT.709", scan: "Progressive" },
    audio: [{ codec: p.acodec, ch: p.ach, rate: +p.arate || 48000, lang: p.alang }], subs: null, container: "Matroska (MKV)", kbps: p.kbps,
    transport: "HTTP 206 range → edge" };
}
function estimate(q, mode) {                   // from the name tag only
  const t = { "4K": ["hevc", "Main", 3840, 2160, 50, 16000], UHD: ["hevc", "Main", 3840, 2160, 50, 16000], HEVC: ["hevc", "Main", 1920, 1080, 25, 4500],
    FHD: ["h264", "High", 1920, 1080, 25, 8000], HD: ["h264", "High", 1280, 720, 50, 5000], SD: ["h264", "Main", 720, 576, 25, 2200] }[q] || ["h264", "High", 1920, 1080, 25, 7000];
  return { conf: "estimated", note: "guessed from the name — not probed",
    video: { codec: t[0], profile: t[1], w: t[2], h: t[3], fps: t[4], bit: 8, hdr: "SDR", primaries: "BT.709", scan: q === "SD" ? "Interlaced" : "Progressive" },
    audio: [{ codec: "aac", profile: "LC", ch: 2, rate: 48000, lang: null }], subs: [], container: mode === "movie" || mode === "episode" ? "Matroska (MKV)" : "MPEG-TS",
    kbps: t[5], transport: mode === "live" ? "HTTP 302 → edge" : mode === "catchup" ? "HTTP 302 → timeshift.php" : "HTTP 206 range → edge" };
}
function streamInfo() {
  if (!P) return null;
  if (P.mode === "live" || P.mode === "catchup") {
    const c = D.channels[P.k];
    const m = MEASURED[P.mode + ":" + c.id];
    return m ? { conf: "measured", ...m } : estimate(c.q, P.mode);
  }
  const m = MEASURED[P.mode + ":" + P.item.id];
  return m ? { conf: "measured", ...m } : fromProvider(P.item.probe) || estimate("", P.mode);
}
function infoBadges(si) {
  if (!si) return [];
  const v = si.video, a = si.audio[0];
  return [resTxt(v), fpsTxt(v.fps) + " fps", CODEC[v.codec] || v.codec, v.bit === 10 ? "10-bit" : "", v.hdr !== "SDR" ? v.hdr : "",
    a ? `${CODEC[a.codec] || a.codec} ${chTxt(a.ch)}` : "", si.kbps ? (si.kbps / 1000).toFixed(1) + " Mb/s" : ""].filter(Boolean);
}
const CONF_LABEL = { measured: "Measured", provider: "Provider info", estimated: "Estimated" };
const jit = (x, p) => x * (1 + (Math.random() * 2 - 1) * p);
function renderStats() {
  const el = document.getElementById("pstats");
  if (!el || !P) return;
  const si = streamInfo(), v = si.video, live = P.mode === "live";
  const L = P.live || (P.live = { dropped: 0, t0: Date.now(), reconnects: 0 });
  if (Math.random() < .04) L.dropped++;
  const up = Math.round((Date.now() - L.t0) / 1000);
  const br = jit(si.kbps, live ? .07 : .12) / 1000;
  const dl = live ? br * jit(1.04, .03) : (Math.random() < .35 ? jit(48, .3) : 0);        // VOD/catchup: capped read-ahead → bursts
  const buf = live ? jit(8, .1).toFixed(1) + " s" : `${jit(30.5, .05).toFixed(1)} / 32 MB · ${Math.round(jit(32 * 8 / (si.kbps / 1000), .05))} s`;
  const aIdx = 0, a = si.audio[aIdx];
  const row = (k, val, cls = "") => `<div class="k">${k}</div><div class="v ${cls}">${val}</div>`;
  const sec = (t, rows) => `<div class="sg"><div class="sec">${t}</div><div class="kv">${rows}</div></div>`;
  const hdrOut = v.hdr === "SDR" ? "SDR" : `${v.hdr} passthrough · tone-map on SDR screens`;
  el.innerHTML = `
    <header><b>Stream info</b><span class="conf ${si.conf}" title="${esc(si.note || "")}">${CONF_LABEL[si.conf]}</span><button class="x" data-pa="stats" aria-label="Close stream info">${icon("x", "sm")}</button></header>
    <div class="grid">
    ${sec("Video", row("Resolution", `${v.w}×${v.h}${isSbs(v) ? " <em>3D side-by-side</em>" : ""}`) + row("Frame rate", `${fpsTxt(v.fps)} fps · ${v.scan}`) +
      row("Codec", `${CODEC[v.codec] || v.codec} ${esc(v.profile || "")}`) + row("Colour", `${v.bit}-bit · ${v.hdr} · ${v.primaries}`))}
    ${sec("Audio", row("Track", `${aIdx + 1} / ${si.audio.length} · ${esc(a.title || LANG[a.lang] || "Unknown language")}`) +
      row("Format", `${CODEC[a.codec] || a.codec}${a.profile ? "-" + a.profile : ""} · ${chTxt(a.ch)} · ${(a.rate / 1000).toFixed(0)} kHz`))}
    ${sec("Subtitles", row("Track", si.subs == null ? "Unknown until playback" : si.subs.length ? `Off · ${si.subs.length} available (${[...new Set(si.subs.map(s => CODEC[s.codec] || s.codec))].join(", ")})` : "None"))}
    ${sec("Network", row("Bitrate", `${br.toFixed(1)} Mb/s`, "live") + row("Download", live ? `${dl.toFixed(1)} Mb/s` : dl ? `${dl.toFixed(0)} Mb/s (burst)` : "idle · buffer full", "live") +
      row("Buffer", buf, "live") + row("Reconnects", String(L.reconnects)))}
    ${sec("Playback", row("Decoder", `${v.codec === "hevc" && v.bit === 10 ? "d3d11va (HEVC Main10)" : "d3d11va"} · hardware`) + row("Output", `gpu-next · ${hdrOut}`) +
      row("Dropped", `${L.dropped} frames`, "live") + row("A/V sync", (av => `${av >= 0 ? "+" : ""}${av.toFixed(3)} s`)(Math.random() * .03 - .015), "live") +
      row("Display", `${screen.width * devicePixelRatio}×${screen.height * devicePixelRatio}`))}
    ${sec("Source", row("Type", { live: "Live", catchup: "Catchup (timeshift)", movie: "Movie (VOD)", episode: "Series episode" }[P.mode]) +
      row("Container", esc(si.container) + (si.size ? ` · ${si.size}` : "")) + row("Transport", esc(si.transport)) +
      (si.firstByte ? row("First byte", si.firstByte) : "") + row("Uptime", hms(up)))}
    </div>
    <footer>${si.conf === "estimated" ? "Not probed yet — values are guessed from the channel name. " : si.conf === "provider" ? "From the provider's metadata. " : "From our test probe. "}Counters are simulated in the mockup; the app reads everything live from mpv.</footer>`;
}
let statsTimer = null;
function syncStatsTimer() {
  const on = P && P.stats;
  if (on && !statsTimer) statsTimer = setInterval(renderStats, 1000);
  if (!on && statsTimer) { clearInterval(statsTimer); statsTimer = null; }
}

/* ───────────── Player ───────────── */
let P = null, uiTimer = null, zapBuf = "", zapTimer = null;
function openPlayer(o) {
  P = { ...o, list: false, menu: false, stats: false, lf: 0, pos: o.mode === "live" ? 0 : 0.18 };
  if (o.mode === "live") tune(o.k);
  $("#player").hidden = false;
  renderPlayer(); pokeUI();
}
function closePlayer() {
  P = null; syncStatsTimer(); $("#player").hidden = true; $("#player").innerHTML = "";
  if (S.view === "live" || S.view === "guide") { renderGrid(true); }
}
function pokeUI() {
  const el = $("#player"); el.classList.add("ui");
  clearTimeout(uiTimer);
  uiTimer = setTimeout(() => { if (P && !P.list && !P.menu) el.classList.remove("ui"); }, 4000);
}
function playerList() { return ROWS.length && P.mode !== "movie" && P.mode !== "episode" ? ROWS : []; }
function renderPlayer() {
  if (!P) return;
  const el = $("#player");
  const t = now();
  let bg, logoH, chn, title, sub, pct, l, r, nx = "", badges;
  if (P.mode === "movie" || P.mode === "episode") {
    const it = P.item;
    bg = it.backdrop ? `<img class="vid" src="${esc(it.backdrop)}" alt="" style="object-fit:cover;opacity:.55">` : `<div class="ph"></div>`;
    logoH = `<span class="logo" style="width:46px;height:69px"><img src="${esc(it.poster)}" alt="" style="object-fit:cover;padding:0"></span>`;
    chn = `<span>${P.mode === "movie" ? "Movie" : "Series"}</span>`;
    title = it.title; sub = it.sub || "";
    const dur = it.durS || 6817; pct = P.pos;
    l = hms(dur * pct); r = "-" + hms(dur * (1 - pct));
    badges = infoBadges(streamInfo());
  } else {
    const c = D.channels[P.k];
    const p = P.mode === "catchup" ? P.prog : progAt(c, t);
    bg = isM6(c) ? `<img class="vid" src="${P.mode === "catchup" ? "preview-catchup.jpg" : "preview-m6.jpg"}" alt="">`
      : `<div class="ph">${c.logo ? `<img src="${esc(c.logo)}" alt="" onerror="this.remove()">` : ""}<div class="lbl">${P.mode === "catchup" ? "Catchup stream" : "Live stream"} — mpv render surface</div></div>`;
    logoH = logo(c);
    chn = `<span class="num">${c.num}</span><span>${esc(c.dn)}</span>${P.mode === "catchup" ? `<span class="badge catch">${icon("catchup", "sm")} Catchup</span>` : `<span class="badge live">Live</span>`}`;
    title = p ? p[2] : "No programme information";
    if (p) {
      if (P.mode === "catchup") { pct = P.pos; l = fmt(p[0] + (p[1] - p[0]) * pct); r = fmt(p[1]); }
      else { pct = (t - p[0]) / (p[1] - p[0]); l = fmt(p[0]); r = fmt(p[1]); }
      const n = nextAfter(c, p[1]); if (n) nx = `Next <b>${esc(n[2])}</b> · ${fmt(n[0])}`;
    }
    badges = infoBadges(streamInfo());
  }
  const list = playerList();
  el.classList.toggle("list-open", !!P.list);
  el.innerHTML = `${bg}
    <div class="ui-layer">
      <div class="topbar">${(() => { const si = streamInfo(); return (si.conf === "estimated" ? `<span class="badge q est" title="Not probed — guessed from the name">Est.</span>` : "") +
        badges.map(b => `<span class="badge q ${si.conf === "estimated" ? "est" : ""} ${/HDR|HLG/.test(b) ? "hdr" : ""}">${esc(b)}</span>`).join("") +
        `<button class="badge q info-btn" data-pa="stats" title="Stream info (I)">i</button>`; })()}</div>
      <div class="bar">
        ${logoH}
        <div style="min-width:0">
          <div class="chn">${chn}</div>
          <h2>${esc(title)}</h2>
          ${sub ? `<div class="nx" style="margin:0 0 8px">${esc(sub)}</div>` : ""}
          <div class="tm"><span>${l || ""}</span><div class="track">${P.mode !== "live" ? `<i class="buf" style="width:${Math.min(100, (pct + .06) * 100)}%"></i>` : ""}<i style="width:${((pct || 0) * 100).toFixed(1)}%"></i>${P.mode !== "live" ? `<span class="knob" style="left:${(pct * 100).toFixed(1)}%"></span>` : ""}</div><span>${r || ""}</span></div>
          ${nx ? `<div class="nx">${nx}</div>` : ""}
        </div>
        <div class="ctrls">
          ${P.mode !== "live" ? `<button class="icon-btn" data-pa="pause" aria-label="Pause">${icon("pause")}</button>` : `<button class="icon-btn" data-pa="restart" aria-label="Start over">${icon("catchup")}</button>`}
          ${list.length ? `<button class="icon-btn" data-pa="list" aria-label="Channels">${icon("list")}</button>` : ""}
          <button class="icon-btn" data-pa="menu" aria-label="Audio & subtitles">${icon("cc")}</button>
          <button class="icon-btn" data-pa="close" aria-label="Exit full screen">${icon("x")}</button>
        </div>
      </div>
    </div>
    ${P.zap ? `<div class="zap">${P.zap}</div>` : ""}
    ${list.length ? `<div class="clist ${P.list ? "open" : ""}"><header>${icon("list")} ${esc(groupList().find(g => g.id === S.group)?.dn || "")}<small>${list.length} channels</small></header>
      <div class="items">${list.map((c, i) => {
        const p = progAt(c, t);
        return `<button class="ci ${c.k === P.k ? "on" : ""} ${P.list && i === P.lf ? "kf" : ""}" data-ci="${i}"><span class="num">${c.num}</span>${logo(c)}
          <span style="min-width:0"><b>${esc(c.dn)}</b><small>${esc(p ? p[2] : "No information")}</small>${p ? `<div class="pb"><i style="width:${((t - p[0]) / (p[1] - p[0]) * 100).toFixed(0)}%"></i></div>` : ""}</span></button>`;
      }).join("")}</div></div>` : ""}
    ${P.menu ? `<div class="menu"><h4>Audio</h4>
        ${streamInfo().audio.map(a => `${a.title || LANG[a.lang] || "Unknown"} · ${CODEC[a.codec] || a.codec} ${chTxt(a.ch)}`).map((a, i) => `<button>${icon("volume", "sm")} ${esc(a)} ${i === 0 ? `<span class="ck">${icon("check", "sm")}</span>` : ""}</button>`).join("")}
        <h4>Subtitles</h4>
        <button>Off <span class="ck">${icon("check", "sm")}</span></button>
        ${(streamInfo().subs || []).map(s => `<button>${icon("cc", "sm")} ${esc(s.title || LANG[s.lang] || "Unknown")} <span style="margin-left:auto;color:var(--tx3);font-size:11px">${CODEC[s.codec] || s.codec}</span></button>`).join("")}
        <h4>Video</h4><button>Aspect ratio · Auto</button><button data-pa="stats">Stream info <kbd style="margin-left:auto">I</kbd></button></div>` : ""}
    ${P.stats ? `<div class="stats" id="pstats"></div>` : ""}`;
  renderStats(); syncStatsTimer();
  if (P.list) $(".ci.kf", el)?.scrollIntoView({ block: "nearest" });
}
const hms = s => { s = Math.round(s); const h = Math.floor(s / 3600), m = Math.floor(s % 3600 / 60), x = s % 60; return (h ? h + ":" : "") + String(m).padStart(h ? 2 : 1, "0") + ":" + String(x).padStart(2, "0"); };
function zapTo(c) {
  if (!c) return;
  const r = ROWS.indexOf(c);
  if (r >= 0) { S.row = r; }
  tune(c.k); P.k = c.k; P.mode = "live"; P.live = null; renderPlayer(); pokeUI();
}
function playerKey(e) {
  pokeUI();
  const list = playerList();
  const cur = list.findIndex(c => c.k === P.k);
  if (P.list) {
    if (e.key === "ArrowDown") P.lf = Math.min(list.length - 1, P.lf + 1);
    else if (e.key === "ArrowUp") P.lf = Math.max(0, P.lf - 1);
    else if (e.key === "Enter") { P.list = false; zapTo(list[P.lf]); return; }
    else if (e.key === "Escape" || e.key === "ArrowRight" || e.key === "ArrowLeft") P.list = false;
    renderPlayer(); return;
  }
  if (/^\d$/.test(e.key) && P.mode === "live") {
    zapBuf += e.key; P.zap = zapBuf; renderPlayer();
    clearTimeout(zapTimer);
    zapTimer = setTimeout(() => { const c = D.channels.find(c => String(c.num) === zapBuf); zapBuf = ""; P.zap = ""; c ? zapTo(c) : (toast("No channel " + P.zap), renderPlayer()); }, 1200);
    return;
  }
  switch (e.key) {
    case "Escape": if (P.menu || P.stats) { P.menu = P.stats = false; renderPlayer(); } else closePlayer(); break;
    case "ArrowUp": if (list.length && P.mode === "live") zapTo(list[(cur - 1 + list.length) % list.length]); break;
    case "ArrowDown": if (list.length && P.mode === "live") zapTo(list[(cur + 1) % list.length]); break;
    case "ArrowLeft": if (P.mode === "live" && list.length) { P.list = true; P.lf = Math.max(0, cur); renderPlayer(); } else { P.pos = Math.max(0, P.pos - .02); renderPlayer(); } break;
    case "ArrowRight": if (P.mode !== "live") { P.pos = Math.min(1, P.pos + .02); renderPlayer(); } break;
    case "Backspace": if (S.prevPlaying != null && P.mode === "live") zapTo(D.channels[S.prevPlaying]); break;
    case "m": case "M": case "ContextMenu": P.menu = !P.menu; renderPlayer(); break;
    case "i": case "I": P.stats = !P.stats; renderPlayer(); break;
    case "Enter": if (P.mode === "live" && list.length) { P.list = true; P.lf = Math.max(0, cur); renderPlayer(); } break;
  }
}
$("#player").addEventListener("mousemove", pokeUI);
$("#player").addEventListener("contextmenu", e => { e.preventDefault(); P.menu = !P.menu; renderPlayer(); pokeUI(); });
$("#player").addEventListener("click", e => {
  const b = e.target.closest("[data-pa]"), ci = e.target.closest("[data-ci]");
  if (ci) { P.list = false; zapTo(playerList()[+ci.dataset.ci]); return; }
  if (!b) { if (P.list || P.menu) { P.list = P.menu = false; renderPlayer(); } return; }
  const a = b.dataset.pa;
  if (a === "close") closePlayer();
  else if (a === "list") { P.list = !P.list; P.lf = Math.max(0, playerList().findIndex(c => c.k === P.k)); renderPlayer(); }
  else if (a === "menu") { P.menu = !P.menu; renderPlayer(); }
  else if (a === "stats") { P.stats = !P.stats; P.menu = false; renderPlayer(); }
  else if (a === "restart") { const c = D.channels[P.k]; const p = progAt(c, now()); if (c.archive && p) { P.mode = "catchup"; P.prog = p; P.pos = 0; P.live = null; renderPlayer(); toast(`${icon("catchup", "sm")} Started from beginning`); } else toast("Catchup not available on this channel"); }
  else if (a === "pause") toast("Paused (mockup)");
  pokeUI();
});

/* ───────────── VOD (Movies / Series) ───────────── */
const epInfo = e => !e ? null : MEASURED["episode:" + e.id] ? { conf: "measured", ...MEASURED["episode:" + e.id] } : fromProvider(e.probe);
function detailBadges(si, ext) {
  if (!si) return `<span class="badge q">${esc((ext || "mkv").toUpperCase())}</span><span class="badge q est">Tech info after opening</span>`;
  const v = si.video, langs = [...new Set(si.audio.map(a => a.title || LANG[a.lang]).filter(Boolean))];
  return [resTxt(v), v.hdr !== "SDR" ? v.hdr : "", `${CODEC[v.codec] || v.codec}${v.bit === 10 ? " 10-bit" : ""}`,
    ...si.audio.map(a => `${CODEC[a.codec] || a.codec} ${chTxt(a.ch)}`).filter((x, i, arr) => arr.indexOf(x) === i),
    langs.length > 1 ? langs.join(" · ") : "", si.subs && si.subs.length ? `${si.subs.length} subtitles` : "", (si.kbps / 1000).toFixed(1) + " Mb/s"]
    .filter(Boolean).map(b => `<span class="badge q ${/HDR/.test(b) ? "hdr" : ""}">${esc(b)}</span>`).join("") +
    `<span class="conf ${si.conf}" title="${esc(si.note || "")}">${CONF_LABEL[si.conf]}</span>`;
}
function renderVod() {
  const isM = S.view === "movies";
  const items = isM ? D.movies : D.series;
  const cleanN = n => n.replace(/^[A-Z]{2}\s*★\s*/, "").replace(/\s*\[4K\]\s*/, "");
  const yr = n => (n.match(/- (\d{4})/) || [])[1] || "";
  const cw = isM ? [] : D.series.slice(0, 3);
  $("#view-vod").innerHTML = `
    <div class="vod-head"><h2>${isM ? "Movies" : "Series"}</h2>
      <button class="chip on">${isM ? "FR ✪ FILMS [4K]" : "FR ◉ SERIES [4K]"}</button>
      ${(isM ? ["NOUVEAUTÉS 2026", "ACTION", "COMÉDIE", "DRAME", "THRILLER"] : ["NETFLIX", "HBO MAX", "DISNEY+", "PRIME VIDEO", "APPLE TV"]).map(n => `<button class="chip" data-nc>${n}</button>`).join("")}
      <span style="margin-left:auto;color:var(--tx3);font-size:12px">${items.length} of ${isM ? 865 : 141} · loaded per category</span></div>
    <div class="vod-grid">
      ${isM ? `<h3>Continue watching</h3><div class="cw">${D.movieInfo ? `<button class="cwc" data-v="${D.movieInfo.id}"><img src="${esc((D.movieInfo.backdrop_path || [])[0] || "")}" alt=""><div class="o"><b>${esc(cleanN(D.movieInfo.name).replace(/ - \d{4}$/, ""))}</b><small>1h 21m left</small><div class="bar"><i style="width:28%"></i></div></div></button>` : ""}
        ${cw.length ? "" : ""}</div>` : `<h3>Continue watching</h3><div class="cw">${D.seriesInfo ? `<button class="cwc" data-v="33150"><img src="${esc(D.series.find(s => s.id === 33150)?.backdrop || "")}" alt=""><div class="o"><b>Sweet Tooth</b><small>S01E03 · 38 min left</small><div class="bar"><i style="width:30%"></i></div></div></button>` : ""}</div>`}
      <h3>All ${isM ? "movies" : "series"}</h3>
      <div class="posters">${items.map(m => `<button class="poster" data-v="${m.id}">
        <div class="img">${m.rating && +m.rating ? `<span class="rt">${icon("star", "sm fill")}${(+m.rating).toFixed(1)}</span>` : ""}<img loading="lazy" src="${esc(m.poster)}" alt="" onerror="this.remove()"></div>
        <div class="nm">${esc(cleanN(m.name).replace(/ - \d{4}$/, ""))}</div><div class="sub">${isM ? yr(m.name) || "Movie" : esc((m.year || "") + (m.genre ? " · " + m.genre.split(",")[0] : ""))}</div></button>`).join("")}</div>
    </div>`;
}
function openDetail(id) {
  const isM = S.view === "movies";
  const el = $("#detail");
  if (isM) {
    const m = D.movies.find(x => x.id === +id) || {};
    const I = D.movieInfo && D.movieInfo.id === +id ? D.movieInfo : null;
    const name = (I?.name || m.name || "").replace(/^[A-Z]{2}\s*★\s*/, "").replace(/\s*\[4K\]/, "").replace(/ - \d{4}$/, "");
    const bd = I ? (I.backdrop_path || [])[0] : "";
    el.innerHTML = `<button class="close" data-d="close" aria-label="Close">${icon("x")}</button>
      <div class="bd" style="background-image:url('${esc(bd || m.poster)}')${bd ? "" : ";filter:blur(30px) brightness(.5)"}"></div>
      <div class="wrap"><img src="${esc(I?.cover_big || m.poster)}" alt="">
        <div><div class="meta"><span class="badge q">Movie</span>${m.rating ? `<span style="color:var(--rating);display:flex;gap:4px;align-items:center">${icon("star", "sm fill")} ${(+m.rating).toFixed(1)}</span>` : ""}
          ${I ? `<span>${esc((I.releasedate || "").slice(0, 4))}</span><span>· ${esc(I.duration)}</span><span>· ${esc(I.genre)}</span>` : ""}</div>
          <h1>${esc(name)}</h1>
          <div class="meta">${detailBadges(MEASURED["movie:" + id] ? { conf: "measured", ...MEASURED["movie:" + id] } : fromProvider(I?.probe), m.ext)}</div>
          <div class="btns"><button class="btn pri" data-d="play">${icon("play", "sm fill")} ${I ? "Resume 32:10" : "Play"}</button>${I ? `<button class="btn" data-d="play0">${icon("catchup", "sm")} From start</button>` : ""}
            <button class="btn">${icon("yt", "sm")} Trailer</button><button class="btn">${icon("plus", "sm")} Favourite</button></div>
          <p>${esc(I?.plot || "Full details (plot, cast, tracks) are fetched with get_vod_info when this page opens — only cached for one title in the mockup.")}</p>
          ${I ? `<div class="kv"><b>Director</b><span>${esc(I.director)}</span><b>Cast</b><span>${esc(I.cast)}</span></div>` : ""}
        </div></div>`;
    el.dataset.id = id; el.dataset.kind = "movie";
  } else {
    const s = D.series.find(x => x.id === +id) || {};
    const SI = D.seriesInfo && D.seriesInfo.id === +id ? D.seriesInfo : null;
    const name = (s.name || "").replace(/^[A-Z]{2}\s*★\s*/, "").replace(/\s*\[4K\]/, "");
    const eps = SI ? SI.episodes[S.season] || [] : [];
    el.innerHTML = `<button class="close" data-d="close" aria-label="Close">${icon("x")}</button>
      <div class="bd" style="background-image:url('${esc(s.backdrop || s.poster)}')"></div>
      <div class="wrap"><img src="${esc(s.poster)}" alt="">
        <div><div class="meta"><span class="badge q">Series</span>${s.rating ? `<span style="color:var(--rating);display:flex;gap:4px;align-items:center">${icon("star", "sm fill")} ${esc(s.rating)}</span>` : ""}<span>${esc(s.year)}</span><span>· ${esc(s.genre)}</span></div>
          <h1>${esc(name)}</h1>
          ${SI ? `<div class="meta">${detailBadges(epInfo(SI.episodes["1"][0]))}<span class="badge q">${SI.seasons.length} seasons</span></div>` : ""}
          <div class="btns"><button class="btn pri" data-d="ep" data-e="${SI ? SI.episodes["1"][2].id : ""}">${icon("play", "sm fill")} ${SI ? "Resume S01E03" : "Play S01E01"}</button><button class="btn">${icon("yt", "sm")} Trailer</button><button class="btn">${icon("plus", "sm")} Favourite</button></div>
          <p>${esc(s.plot)}</p>
          ${SI ? `<div class="seasons">${SI.seasons.map(x => `<button class="chip ${String(x.season_number) === S.season ? "on" : ""}" data-season="${x.season_number}">Season ${x.season_number}</button>`).join("")}</div>
          <div class="eps">${eps.map(e => `<button class="ep ${S.watched.has(e.id) ? "watched" : ""}" data-d="ep" data-e="${e.id}"><span class="no">${e.n}</span>${e.img ? `<img loading="lazy" src="${esc(e.img)}" alt="">` : `<span class="noimg"></span>`}
            <span><span class="d">${esc(e.dur || "")}${(() => { const si = epInfo(e); return si ? ` · ${resTxt(si.video)} ${si.video.hdr !== "SDR" ? si.video.hdr : ""} · ${(si.kbps / 1000).toFixed(1)} Mb/s` : ""; })()}</span><b>${esc(e.title.replace(/^.*S\d+E\d+ - /, "").replace(/\s*\[4K\]/, ""))}</b><small>${esc(e.plot)}</small></span></button>`).join("")}</div>`
          : `<p style="color:var(--tx3)">Seasons & episodes are fetched with get_series_info when this page opens — cached for one series (Sweet Tooth) in the mockup.</p>`}
        </div></div>`;
    el.dataset.id = id; el.dataset.kind = "series";
  }
  el.hidden = false;
  $(".btn.pri", el)?.focus();
}
$("#detail").addEventListener("click", e => {
  const b = e.target.closest("[data-d],[data-season]"); if (!b) return;
  const el = $("#detail");
  if (b.dataset.season) { S.season = b.dataset.season; openDetail(el.dataset.id); return; }
  const a = b.dataset.d;
  if (a === "close") { el.hidden = true; return; }
  if (a === "play" || a === "play0") {
    const I = D.movieInfo, m = D.movies.find(x => x.id === +el.dataset.id) || {};
    const own = I && I.id === +el.dataset.id;
    openPlayer({ mode: "movie", pos: 0, item: { id: +el.dataset.id, probe: own ? I.probe : null, title: (own ? I.name : m.name).replace(/^[A-Z]{2}\s*★\s*/, "").replace(/\s*\[4K\]/, "").replace(/ - \d{4}$/, ""), poster: own ? I.cover_big : m.poster, backdrop: own ? (I.backdrop_path || [])[0] : "", durS: 6817, badges: own ? ["3D SBS", "H.264", "TrueHD 7.1"] : ["MKV"], audio: own ? ["VFQ · E-AC3 5.1", "VFF · AC3 5.1", "English · TrueHD 7.1"] : undefined, subs: own ? ["VFQ Forced", "VFF Forced", "FR Full", "ENG SDH"] : [], vinfo: "H.264 3840×1080 (3D SBS)" } });
    if (a === "play") P.pos = .28; renderPlayer(); return;
  }
  if (a === "ep") {
    const SI = D.seriesInfo, s = D.series.find(x => x.id === +el.dataset.id) || {};
    const all = SI ? Object.values(SI.episodes).flat() : [];
    const ep = all.find(x => x.id === b.dataset.e) || { title: "S01E01", dur: "" };
    S.watched.add(ep.id);
    openPlayer({ mode: "episode", item: { id: +ep.id, probe: ep.probe, title: ep.title.replace(/^.*? - (S\d+E\d+) - /, "$1 · ").replace(/\s*\[4K\]/, ""), sub: s.name.replace(/^[A-Z]{2}\s*★\s*/, "").replace(/\s*\[4K\]/, ""), poster: s.poster, backdrop: ep.img || s.backdrop, durS: 3202, badges: ["4K", "HDR10", "HEVC", "EAC3 5.1"], audio: ["Français · E-AC3 5.1"], subs: ["French Forced", "French Full"], vinfo: "HEVC Main10 3840×2160 HDR10" } });
  }
});

/* ───────────── Search ───────────── */
let SR = { q: "", items: [], kf: 0, cc: "" };
function openSearch() {
  const el = $("#search"); el.hidden = false;
  el.innerHTML = `<div class="sbox" role="dialog" aria-label="Search">
    <div class="sin">${icon("search")}<input id="sq" placeholder="Search channels, groups, programmes…" autocomplete="off" spellcheck="false"><kbd>Esc</kbd></div>
    <div class="sfil">${["", "FR", "UK", "BE", "DE"].map(c => `<button class="chip ${SR.cc === c ? "on" : ""}" data-cc="${c}">${c || "All countries"}</button>`).join("")}</div>
    <div class="sres" id="sres"></div>
    <div class="sfoot"><span><kbd>↑</kbd><kbd>↓</kbd> navigate</span><span><kbd>Enter</kbd> open</span><span><kbd>Tab</kbd> next section</span><span class="tm" id="stime"></span></div></div>`;
  const inp = $("#sq"); inp.value = SR.q; inp.focus(); inp.select();
  inp.addEventListener("input", () => { SR.q = inp.value; SR.kf = 0; runSearch(); });
  runSearch();
}
function closeSearch() { $("#search").hidden = true; }
function hl(text, q) {
  if (!q) return esc(text);
  const n = text.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLowerCase();
  const i = n.indexOf(q.toLowerCase());
  return i < 0 ? esc(text) : esc(text.slice(0, i)) + "<mark>" + esc(text.slice(i, i + q.length)) + "</mark>" + esc(text.slice(i + q.length));
}
function runSearch() {
  const t0 = performance.now();
  const q = norm(SR.q), raw = SR.q.trim();
  const out = $("#sres");
  const t = now();
  const ccOk = c => !SR.cc || c.cc === SR.cc || (groupById[c.group]?.cc === SR.cc);
  let sections = [];
  if (!q) {
    const rec = S.recent.slice(0, 5).map(k => D.channels[k]);
    const favs = [...S.fav].slice(0, 6).map(k => D.channels[k]);
    sections.push(["Recent", rec.map(c => ({ type: "ch", c }))]);
    sections.push(["Favourites", favs.map(c => ({ type: "ch", c }))]);
  } else {
    const short = q.length < 3;
    const words = q.split(" ");
    const match = s => short ? (" " + s + " ").includes(" " + q + " ") || s.startsWith(q) : words.every(w => s.includes(w));
    let chans = D.channels.filter(c => ccOk(c) && match(c.nn));
    const score = c => (c.nn === q ? 0 : c.nn.startsWith(q) ? 1 : 2) - (S.fav.has(c.k) ? .5 : 0) + (c.cc === "FR" ? 0 : .2);
    chans.sort((a, b) => score(a) - score(b) || a.num - b.num);
    const grps = D.groups.filter(g => (!SR.cc || g.cc === SR.cc) && norm(g.name).includes(q));
    const onNow = [], upcoming = [], catchup = [];
    const seen = new Map();                                     // same EPG on HD/FHD/4K variants → one result
    for (const c of D.channels) {
      if (!ccOk(c)) continue;
      for (const p of progs(c)) {
        if (!words.every(w => norm(p[2]).includes(w))) continue;
        const key = c.epg + "|" + p[0];
        if (seen.has(key)) { seen.get(key).alts++; continue; }
        const it = { type: "pg", c, p, alts: 0 };
        seen.set(key, it);
        if (p[0] <= t && t < p[1]) onNow.push(it);
        else if (p[0] > t) upcoming.push(it);
        else if (hasCatchup(c, p)) catchup.push(it);
      }
    }
    upcoming.sort((a, b) => a.p[0] - b.p[0]);
    catchup.sort((a, b) => b.p[0] - a.p[0]);
    let fuzzy = false;
    if (!chans.length && !grps.length && !seen.size && q.length >= 4) {   // typo-tolerant fallback, only when nothing matched
      fuzzy = true;
      chans = D.channels.filter(ccOk).map(c => [c, lev(q, c.nn.slice(0, q.length + 1))]).filter(x => x[1] <= 2).sort((a, b) => a[1] - b[1]).map(x => x[0]);
    }
    sections = [
      [fuzzy ? "Channels · did you mean" : "Channels", chans.slice(0, 8).map(c => ({ type: "ch", c })), chans.length],
      ["Groups", grps.slice(0, 4).map(g => ({ type: "grp", g })), grps.length],
      ["On now", onNow.slice(0, 6), onNow.length],
      ["Upcoming", upcoming.slice(0, 6), upcoming.length],
      ["Catchup", catchup.slice(0, 4), catchup.length],
    ];
  }
  sections = sections.filter(s => s[1].length);
  SR.items = sections.flatMap(s => s[1]);
  SR.kf = Math.min(SR.kf, Math.max(0, SR.items.length - 1));
  let idx = 0;
  out.innerHTML = sections.length ? sections.map(([title, items, total]) => `<h5>${title}${total > items.length ? ` <span>· ${total} results</span>` : ""}</h5>` + items.map(it => {
    const i = idx++, kf = i === SR.kf ? "kf" : "";
    if (it.type === "ch") { const p = progAt(it.c, t); return `<button class="sr ${kf}" data-si="${i}">${logo(it.c)}<span style="min-width:0"><b>${hl(it.c.dn, raw)}</b><small>${esc(p ? "Now: " + p[2] : "No information")}</small></span><span class="r">${it.c.q ? `<span class="badge q">${it.c.q}</span>` : ""}<span class="flag">${esc(it.c.cc || groupById[it.c.group]?.cc)}</span>${it.c.num}</span></button>`; }
    if (it.type === "grp") return `<button class="sr ${kf}" data-si="${i}"><span class="gi">${icon("folder", "sm")}</span><span><b>${hl(it.g.dn, raw)}</b><small>${it.g.count} channels</small></span><span class="r"><span class="flag">${esc(it.g.cc)}</span></span></button>`;
    const st = it.p[0] <= t && t < it.p[1] ? `<span class="badge live">Live</span>` : it.p[0] > t ? `${fmtDay(it.p[0]) === fmtDay(t) ? "" : fmtDay(it.p[0]) + " "}${fmt(it.p[0])}` : `<span class="badge catch">${icon("catchup", "sm")} ${fmt(it.p[0])}</span>`;
    return `<button class="sr ${kf}" data-si="${i}">${logo(it.c)}<span style="min-width:0"><b>${hl(it.p[2], raw)}</b><small>${esc(it.c.dn)}${it.c.q ? " " + it.c.q : ""}${it.alts ? ` +${it.alts} more` : ""} · ${fmt(it.p[0])} – ${fmt(it.p[1])}</small></span><span class="r">${st}</span></button>`;
  }).join("")).join("") : `<div class="empty-s">No results for “${esc(SR.q)}”</div>`;
  $("#stime").textContent = q ? `${SR.items.length} shown · ${(performance.now() - t0).toFixed(1)} ms (JS, ${D.channels.length} ch / ${Object.values(D.epg).reduce((a, b) => a + b.length, 0)} prog snapshot)` : "Type to search";
  $(".sr.kf", out)?.scrollIntoView({ block: "nearest" });
}
function lev(a, b) {
  const m = a.length, n = b.length, d = Array.from({ length: m + 1 }, (_, i) => [i]);
  for (let j = 1; j <= n; j++) d[0][j] = j;
  for (let i = 1; i <= m; i++) for (let j = 1; j <= n; j++) d[i][j] = Math.min(d[i - 1][j] + 1, d[i][j - 1] + 1, d[i - 1][j - 1] + (a[i - 1] === b[j - 1] ? 0 : 1));
  return d[m][n];
}
function searchOpen(it) {
  closeSearch();
  if (it.type === "grp") { setView("live"); S.group = it.g.id; S.row = 0; S.ft = now(); renderGroups(); renderGrid(); return; }
  const c = it.c;
  if (S.view !== "live" && S.view !== "guide") setView("live");
  S.group = c.group; renderGroups(); S.ft = it.p ? it.p[0] + 1 : now(); renderGrid();
  const r = ROWS.findIndex(x => x.k === c.k);
  pickAt(r, S.ft);
  S.zone = "grid";
  if (it.type === "ch") tune(c.k);
}
$("#search").addEventListener("click", e => {
  if (e.target.id === "search") return closeSearch();
  const cc = e.target.closest("[data-cc]"); if (cc) { SR.cc = cc.dataset.cc; $$(".sfil .chip").forEach(x => x.classList.toggle("on", x === cc)); runSearch(); $("#sq").focus(); return; }
  const b = e.target.closest("[data-si]"); if (b) searchOpen(SR.items[+b.dataset.si]);
});
function searchKey(e) {
  if (e.key === "Escape") return closeSearch();
  if (e.key === "ArrowDown") { SR.kf = Math.min(SR.items.length - 1, SR.kf + 1); e.preventDefault(); }
  else if (e.key === "ArrowUp") { SR.kf = Math.max(0, SR.kf - 1); e.preventDefault(); }
  else if (e.key === "Tab") {                                     // jump to next section
    e.preventDefault();
    const heads = $$("#sres h5").map(h => +(h.nextElementSibling?.dataset.si ?? -1));
    SR.kf = heads.find(i => i > SR.kf) ?? heads[0] ?? 0;
  }
  else if (e.key === "Enter") { if (SR.items[SR.kf]) searchOpen(SR.items[SR.kf]); return; }
  else return;
  $$(".sr").forEach(b => b.classList.toggle("kf", +b.dataset.si === SR.kf));
  $(".sr.kf")?.scrollIntoView({ block: "nearest" });
}

/* ───────────── Settings ───────────── */
const ACCENTS = { Blue: "#3B82F6", Teal: "#14B8A6", Violet: "#8B5CF6", Amber: "#F59E0B", Rose: "#F43F5E" };
function renderSettings() {
  const dens = document.documentElement.dataset.density;
  const ac = getComputedStyle(document.documentElement).getPropertyValue("--ac").trim();
  $("#view-settings").innerHTML = `<div class="set"><h2>Settings</h2>
    <h3>Playlists</h3>
    <div class="card pcard"><div class="pi">${icon("tv")}</div>
      <div><b>Max IPTV</b> <span class="badge q">Xtream Codes</span> <span class="badge soon">Trial</span>
        <small>provider.example · <span class="dot" style="background:var(--ok)"></span> Active · expires in 23 h · 0 / 1 connections</small></div>
      <div style="display:flex;gap:8px"><button class="btn sm">Refresh</button><button class="btn sm">Edit</button></div>
      <div class="stats-row"><div><b>21,911</b>Live channels</div><div><b>461</b>Groups</div><div><b>128k</b>Movies</div><div><b>637k</b>Episodes</div><div><b>797k</b>EPG programmes</div><div><b>406</b>Catchup channels</div><div><b>Today 13:45</b>Last update</div></div></div>
    <div class="card" style="display:flex;gap:10px"><button class="btn sm">${icon("plus", "sm")} Xtream Codes</button><button class="btn sm">${icon("plus", "sm")} M3U playlist</button><button class="btn sm">${icon("plus", "sm")} XMLTV EPG</button></div>
    <h3>Appearance</h3>
    <div class="card">
      <div class="opt"><div>Theme<small>${esc(THEMES.find(t => t.id === curTheme()).desc)}</small></div>
        <div class="seg">${THEMES.map(t => `<button data-theme-id="${t.id}" class="${curTheme() === t.id ? "on" : ""}">${t.name.replace(" (v1)", "")}</button>`).join("")}</div></div>
      ${curTheme() !== "v1" ? "" : `<div class="opt"><div>Accent colour<small>Used for focus, selection and progress</small></div>
        <div class="sw">${Object.entries(ACCENTS).map(([n, c]) => `<button title="${n}" data-accent="${c}" style="background:${c};color:${c}" class="${ac.toLowerCase() === c.toLowerCase() ? "on" : ""}"></button>`).join("")}</div></div>`}
      <div class="opt"><div>Density<small>Row height in the guide — "TV" is a 10-foot layout</small></div>
        <div class="seg">${["compact", "comfortable", "tv"].map(d => `<button data-density="${d}" class="${dens === d ? "on" : ""}">${d === "tv" ? "TV" : d[0].toUpperCase() + d.slice(1)}</button>`).join("")}</div></div>
      <div class="opt"><div>Channel names<small>Strip provider prefixes (“FR ★”, “◉”) and show quality as a badge</small></div><div class="seg"><button class="on">Clean</button><button>Raw</button></div></div>
    </div>
    <h3>Player</h3>
    <div class="card">
      <div class="opt"><div>Live format<small>MPEG-TS is lowest latency; HLS allows a 60 s rewind window</small></div><div class="seg"><button class="on">MPEG-TS</button><button>HLS</button></div></div>
      <div class="opt"><div>VOD / catchup read-ahead<small>Caps download speed impact on the provider</small></div><div class="seg"><button>16 MB</button><button class="on">32 MB</button><button>128 MB</button></div></div>
      <div class="opt"><div>Single-connection mode<small>Stop the current stream before opening another (your account allows 1)</small></div><div class="seg"><button class="on">On</button><button>Off</button></div></div>
      <div class="opt"><div>Hardware decoding<small>d3d11va · HDR passthrough when the display supports it</small></div><div class="seg"><button class="on">Auto</button><button>Off</button></div></div>
    </div></div>`;
}
$("#view-settings").addEventListener("click", e => {
  const a = e.target.closest("[data-accent]"), d = e.target.closest("[data-density]");
  if (a) document.documentElement.style.setProperty("--ac", a.dataset.accent);
  if (d) document.documentElement.dataset.density = d.dataset.density;
  if (a || d) renderSettings();
});

/* ───────────── Views & global events ───────────── */
function setView(v) {
  S.view = v;
  $$(".nav[data-view]").forEach(b => b.classList.toggle("on", b.dataset.view === v));
  $$(".view").forEach(x => x.classList.remove("on"));
  $("#detail").hidden = true;
  if (v === "live" || v === "guide") {
    $("#view-live").classList.add("on");
    $("#view-live").classList.toggle("guide-mode", v === "guide");
    if (v === "guide") renderToolbar();
    renderGroups(); renderGrid(true);
  } else if (v === "movies" || v === "series") { $("#view-vod").classList.add("on"); renderVod(); }
  else { $("#view-settings").classList.add("on"); renderSettings(); }
  renderHints();
}
function renderToolbar() {
  const t = D.now;
  $("#epgToolbar").innerHTML = `<h2>TV Guide</h2>${[-3, -2, -1, 0, 1, 2, 3].map(d => `<button class="chip ${d === 0 ? "on" : ""}" ${d ? "data-day" : ""}>${d === 0 ? "Today" : d === -1 ? "Yesterday" : d === 1 ? "Tomorrow" : fmtDay(t + d * 86400)}</button>`).join("")}
    <span style="margin-left:auto;color:var(--tx3);font-size:12px">EPG: 6 days · ${fmt(WIN0)}–${fmt(WIN1)} in mockup</span>`;
}
$("#epgToolbar").addEventListener("click", e => { if (e.target.closest("[data-day]")) toast("Mockup only contains today's window — the app loads ±3 days from SQLite"); });
function renderHints() {
  const h = {
    live: `<span><kbd>↑↓←→</kbd>navigate</span><span><kbd>Enter</kbd>watch / catchup / remind</span><span><kbd>F</kbd>favourite</span><span><kbd>/</kbd>search</span><span><kbd>PgUp</kbd><kbd>PgDn</kbd>page</span><span><kbd>L G M S ,</kbd>views</span>`,
    guide: `<span><kbd>↑↓←→</kbd>navigate</span><span><kbd>Enter</kbd>watch full screen</span><span><kbd>F</kbd>favourite</span><span><kbd>/</kbd>search</span>`,
    movies: `<span><kbd>←→↑↓</kbd>browse</span><span><kbd>Enter</kbd>details</span><span><kbd>/</kbd>search</span>`,
    series: `<span><kbd>←→↑↓</kbd>browse</span><span><kbd>Enter</kbd>details</span><span><kbd>/</kbd>search</span>`,
    settings: `<span>Accent & density apply live</span>`,
  }[S.view];
  $("#hints").innerHTML = h + `<span class="r"><kbd>T</kbd>theme</span><button class="theme-btn" title="Switch theme (T)"><i></i>${(THEMES.find(t => t.id === curTheme()) || THEMES[0]).name}</button>`;
}
/* ───────────── Themes ───────────── */
const THEMES = [
  { id: "regie", name: "Régie", desc: "Broadcast control room. Graphite, tally amber, timecode mono, hard edges.", sw: ["#0E0E0C", "#FFB000", "#ECE7DC", "#FF3B1F"] },
  { id: "listings", name: "Listings", desc: "Printed TV magazine. Newsprint, serif titles, ruled grid, vermilion.", sw: ["#F3EFE6", "#C8341C", "#1B1A17", "#D8D0BF"] },
  { id: "cinema", name: "Cinema", desc: "Living-room 10-ft UI. Pure black, white focus, artwork brings the colour.", sw: ["#000000", "#F4F3EF", "#1E1E1E", "#E5484D"] },
  { id: "v1", name: "Original (v1)", desc: "The first draft, kept for comparison. Inter, Tailwind blue, glass.", sw: ["#0B0F14", "#3B82F6", "#E6EDF3", "#8B5CF6"] },
];
const curTheme = () => document.documentElement.dataset.theme;
function setTheme(id) {
  document.documentElement.dataset.theme = id;
  document.documentElement.style.removeProperty("--ac");           // drop any accent override from Settings
  localStorage.setItem("iptv-theme", id);
  renderHints();
  if (S.view === "settings") renderSettings();
  if (!$("#themePop")?.hidden) renderThemePop();
  toast(`Theme: ${THEMES.find(t => t.id === id).name}`);
}
function cycleTheme() { const i = THEMES.findIndex(t => t.id === curTheme()); setTheme(THEMES[(i + 1) % THEMES.length].id); }
function renderThemePop() {
  let el = $("#themePop");
  if (!el) { el = document.createElement("div"); el.id = "themePop"; el.className = "theme-pop"; el.hidden = true; document.body.appendChild(el); }
  el.innerHTML = THEMES.map((t, i) => `<button data-theme-id="${t.id}" class="${t.id === curTheme() ? "on" : ""}">
    <span class="sw4">${t.sw.map(c => `<i style="background:${c}"></i>`).join("")}</span>
    <span><b>${t.name}</b><small>${t.desc}</small></span><kbd>${i + 1}</kbd></button>`).join("");
}
function toggleThemePop(force) {
  renderThemePop();
  const el = $("#themePop"); el.hidden = force === undefined ? !el.hidden : !force;
}
document.addEventListener("click", e => {
  const t = e.target.closest("[data-theme-id]"); if (t) { setTheme(t.dataset.themeId); return; }
  if (e.target.closest(".theme-btn")) { toggleThemePop(); return; }
  if (!e.target.closest("#themePop")) $("#themePop") && ($("#themePop").hidden = true);
}, true);

let toastT;
function toast(html) { const t = $("#toast"); t.innerHTML = html; t.classList.add("on"); clearTimeout(toastT); toastT = setTimeout(() => t.classList.remove("on"), 2200); }

document.addEventListener("click", e => {
  const nav = e.target.closest(".nav");
  if (nav) { nav.dataset.view ? setView(nav.dataset.view) : openSearch(); return; }
  const g = e.target.closest(".grp");
  if (g) { S.group = g.dataset.g; S.row = 0; S.ft = now(); S.zone = "grid"; renderGroups(); renderGrid(); return; }
  const pg = e.target.closest(".pg");
  if (pg) { S.zone = "grid"; select(+pg.dataset.r, +pg.dataset.p, false); renderGroups(); const p = curProg(); if (p) S.ft = Math.max(p[0], now() - 1); return; }
  const ch = e.target.closest(".ch");
  if (ch) { pickAt(+ch.dataset.r, now(), false); tune(curChan().k); return; }
  if (e.target.closest("#preview") && S.playing != null && e.detail === 2) openPlayer({ k: S.playing, mode: "live" });
  if (e.target.closest(".max")) openPlayer({ k: S.playing, mode: "live" });
  const v = e.target.closest("[data-v]"); if (v) openDetail(v.dataset.v);
  if (e.target.closest("[data-nc]")) toast("Only one category is cached in the mockup");
});
document.addEventListener("dblclick", e => { const pg = e.target.closest(".pg"); if (pg) activate(); });

document.addEventListener("keydown", e => {
  if (!$("#search").hidden) return searchKey(e);
  if (P) { if (["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Backspace", " "].includes(e.key)) e.preventDefault(); return playerKey(e); }
  if (!$("#detail").hidden) { if (e.key === "Escape" || e.key === "Backspace") $("#detail").hidden = true; return; }
  if (e.target.tagName === "INPUT") return;
  const k = e.key;
  if (k === "/" || (k.toLowerCase() === "k" && e.ctrlKey)) { e.preventDefault(); return openSearch(); }
  if (!$("#themePop")?.hidden && /^[1-4]$/.test(k)) { setTheme(THEMES[+k - 1].id); return; }
  if (k === "Escape" && $("#themePop") && !$("#themePop").hidden) { toggleThemePop(false); return; }
  if ((k === "t" || k === "T") && !e.ctrlKey && !e.altKey) { cycleTheme(); return; }
  if (!e.ctrlKey && !e.altKey) {
    const map = { l: "live", g: "guide", m: "movies", s: "series", ",": "settings" };
    if (map[k.toLowerCase()] && !(S.zone === "grid" && /^\d$/.test(k))) { if (map[k.toLowerCase()] !== S.view) setView(map[k.toLowerCase()]); return; }
  }
  if (S.view === "movies" || S.view === "series") return vodKey(e);
  if (S.view !== "live" && S.view !== "guide") return;
  if (S.zone === "groups") {
    const items = groupList();
    if (k === "ArrowDown" || k === "ArrowUp") {
      e.preventDefault();
      S.gfocus = Math.max(0, Math.min(items.length - 1, S.gfocus + (k === "ArrowDown" ? 1 : -1)));
      S.group = items[S.gfocus].id; S.row = 0; S.ft = now();
      renderGroups(); renderGrid(); $(".grp.kfocus")?.scrollIntoView({ block: "nearest" });
    } else if (k === "ArrowRight" || k === "Enter") { e.preventDefault(); S.zone = "grid"; renderGroups(); }
    return;
  }
  if (!ROWS.length) { if (k === "ArrowLeft") { S.zone = "groups"; S.gfocus = groupList().findIndex(g => g.id === S.group); renderGroups(); } return; }
  const ps = RP[S.row];
  switch (k) {
    case "ArrowRight": e.preventDefault(); if (S.pi < ps.length - 1) { select(S.row, S.pi + 1); S.ft = ps[S.pi][0] + 1; } break;
    case "ArrowLeft": e.preventDefault();
      if (S.pi > 0 && ps[S.pi - 1][1] > WIN0 + 1) { select(S.row, S.pi - 1); S.ft = Math.max(ps[S.pi][0], WIN0) + 1; }
      else { S.zone = "groups"; S.gfocus = groupList().findIndex(g => g.id === S.group); renderGroups(); }
      break;
    case "ArrowDown": e.preventDefault(); if (S.row < ROWS.length - 1) pickAt(S.row + 1, S.ft); break;
    case "ArrowUp": e.preventDefault(); if (S.row > 0) pickAt(S.row - 1, S.ft); break;
    case "PageDown": e.preventDefault(); pickAt(Math.min(ROWS.length - 1, S.row + 8), S.ft); break;
    case "PageUp": e.preventDefault(); pickAt(Math.max(0, S.row - 8), S.ft); break;
    case "Home": e.preventDefault(); S.ft = now(); pickAt(S.row, S.ft); break;
    case "Enter": e.preventDefault(); activate(); break;
    case "f": case "F": {
      const c = curChan(); S.fav.has(c.k) ? S.fav.delete(c.k) : S.fav.add(c.k);
      toast(`${icon("star", "sm fill")} ${S.fav.has(c.k) ? "Added to" : "Removed from"} favourites: ${c.dn}`);
      renderGroups(); renderGrid(true); break;
    }
    case "Backspace": if (S.prevPlaying != null) tune(S.prevPlaying); break;
  }
});
function vodKey(e) {
  const items = $$(".poster, .cwc");
  const i = items.indexOf(document.activeElement);
  if (!["ArrowRight", "ArrowLeft", "ArrowDown", "ArrowUp"].includes(e.key)) return;
  e.preventDefault();
  if (i < 0) return items[0]?.focus();
  const grid = $$(".poster"); const gi = grid.indexOf(document.activeElement);
  const cols = Math.max(1, Math.round($(".posters").clientWidth / (grid[0].offsetWidth + 16)));
  let n = i;
  if (e.key === "ArrowRight") n = i + 1; if (e.key === "ArrowLeft") n = i - 1;
  if (e.key === "ArrowDown") n = gi < 0 ? items.indexOf(grid[0]) : items.indexOf(grid[Math.min(grid.length - 1, gi + cols)]);
  if (e.key === "ArrowUp") n = gi < 0 ? i : gi - cols < 0 ? 0 : items.indexOf(grid[gi - cols]);
  items[Math.max(0, Math.min(items.length - 1, n))]?.focus();
}

/* ───────────── Clock ───────────── */
setInterval(() => {
  positionNow();
  const c = $("#clock"); if (c) c.textContent = fmt(now());
  if (P && P.mode === "live") renderPlayer();
}, 15000);

/* ───────────── Boot ───────────── */
const m6 = D.channels.find(c => isM6(c) && c.group === "8730");
setView("live");
if (m6) { const r = ROWS.indexOf(m6); if (r >= 0) { pickAt(r, now()); tune(m6.k); renderGrid(true); pickAt(r, now()); } }
})();
