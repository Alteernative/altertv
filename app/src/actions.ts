import { api, on, type Channel, type GroupRef, type Prog } from "./api";
import { clearEpg, ensureEpg, progAt, progsOf } from "./epg";
import { get, sameGroup, set, type MenuItem, type PlayerUI, type View } from "./store";
import { applyLook, THEMES, type Density, type ThemeId } from "./themes";
import { errText, fmt, nowS, setClockOffset } from "./util";
import { afterVodClose, beforeVodClose, onVodEnded, onVodStats, openVodView } from "./vod";

export const NO_PROG = -1;
const END_EOF = 0;
const END_ERROR = 4;

let toastTimer = 0;
export function toast(text: string) {
  clearTimeout(toastTimer);
  set({ toast: { text, id: Date.now() } });
  toastTimer = window.setTimeout(() => set({ toast: null }), 2600);
}

export function windowRange() {
  const { range, now } = get();
  const from = Math.floor(Math.max(range.from || now - 12 * 3600, now - 7 * 86400) / 1800) * 1800;
  const to = Math.max(range.to || now + 24 * 3600, now + 3600);
  return { W0: from, W1: to };
}

export function rowProgs(c: Channel): Prog[] {
  const { W0, W1 } = windowRange();
  const ps = progsOf(c).filter(p => p[2] > W0 && p[1] < W1);
  return ps.length ? ps : [[NO_PROG, W0, W1, "No programme information"]];
}

export function selected(): { c: Channel | undefined; p: Prog | undefined } {
  const s = get();
  const c = s.channels[s.row];
  if (!c) return { c, p: undefined };
  const ps = rowProgs(c);
  const p = (s.progId != null && ps.find(x => x[0] === s.progId)) || ps.find(x => x[1] <= s.ft && s.ft < x[2]) || ps.find(x => x[1] >= s.ft) || ps[ps.length - 1];
  return { c, p };
}

export async function loadGroups() {
  const groups = await api.groups(nowS());
  set({ groups });
  return groups;
}

export async function loadChannels(group: GroupRef, opts: { keepRow?: boolean; ft?: number } = {}) {
  const channels = await api.channels(group);
  const s = get();
  const same = sameGroup(s.group, group);
  let ft = opts.ft ?? (same && opts.keepRow ? s.ft : s.now);
  if (group.kind === "reminders" && !opts.ft && channels.length) {
    const r = s.reminders.find(x => x.key === channels[0].key && x.sourceId === channels[0].sourceId);
    if (r) ft = r.start + 1;
  }
  set({
    group,
    channels,
    row: opts.keepRow && same ? Math.min(s.row, Math.max(0, channels.length - 1)) : 0,
    ft,
    progId: opts.keepRow && same ? s.progId : null,
  });
}

export async function selectGroup(group: GroupRef) {
  set({ zone: "grid" });
  await loadChannels(group);
}

export async function refreshLibrary() {
  const s = get();
  const [groups, reminders] = await Promise.all([api.groups(s.now), api.reminders(s.now)]);
  set({ groups, reminders });
  if (s.group.kind !== "group") await loadChannels(s.group, { keepRow: true });
}

export async function reloadCatalogue() {
  clearEpg();
  const [range, groups, reminders, sources] = await Promise.all([api.epgRange(), api.groups(nowS()), api.reminders(nowS()), api.listSources()]);
  set({ range, groups, reminders, sources });
  const g = get().group;
  const valid = g.kind !== "group" || groups.groups.some(x => x.id === g.id);
  const country = (await api.getSetting("preferred_country")) ?? "FR";
  const home = groups.groups.find(x => x.cc === country && x.count > 0) ?? groups.groups[0];
  const start: GroupRef = valid && (g.kind === "group" || groups.library.favourites > 0)
    ? g
    : groups.library.favourites > 0
      ? { kind: "favourites" }
      : home
        ? { kind: "group", id: home.id }
        : { kind: "favourites" };
  await loadChannels(start, { keepRow: valid });
}

export function setView(view: View) {
  if (view === "movies" || view === "series") {
    openVodView(view === "movies" ? "movie" : "series");
    return;
  }
  set({ view, zone: "grid", detail: null });
}

export function setLook(theme: ThemeId, density: Density) {
  applyLook(theme, density);
  set({ theme, density });
}

export function setTheme(theme: ThemeId) {
  setLook(theme, get().density);
  toast(`Theme: ${THEMES.find(t => t.id === theme)?.name}`);
}

export function cycleTheme() {
  const i = THEMES.findIndex(t => t.id === get().theme);
  setTheme(THEMES[(i + 1) % THEMES.length].id);
}

export async function tune(c: Channel) {
  const s = get();
  if (s.playing?.id === c.id && !s.playingCatchup && s.playState !== "error") return;
  set({ playingCatchup: false, prevPlaying: s.playing && s.playing.id !== c.id ? s.playing : s.prevPlaying, playing: c, playState: "opening", playError: null, stats: null });
  try {
    await api.playChannel(c.id);
    refreshLibrary();
  } catch (e) {
    set({ playState: "error", playError: errText(e) });
    toast(errText(e));
  }
}

export async function stopPlayback() {
  await api.stop().catch(() => undefined);
  set({ playing: null, playingCatchup: false, playState: "idle", stats: null });
}

const freshPlayer = (mode: PlayerUI["mode"], channel: Channel, prog: Prog | null): PlayerUI => ({
  mode, channel, vod: null, ended: false, prog, list: false, lf: 0, menu: false, stats: false, zap: "", ui: true,
});

export async function openLive(c: Channel) {
  set({ player: freshPlayer("live", c, null) });
  document.body.classList.add("player-open");
  await api.setFullscreen(true).catch(() => undefined);
  await tune(c);
}

export async function openCatchup(c: Channel, p: Prog) {
  set({ player: freshPlayer("catchup", c, p), playingCatchup: true, prevPlaying: get().playing ?? get().prevPlaying, playing: c, playState: "opening", playError: null, stats: null });
  document.body.classList.add("player-open");
  await api.setFullscreen(true).catch(() => undefined);
  try {
    await api.playCatchup(c.id, p[1], p[2]);
  } catch (e) {
    set({ playState: "error", playError: errText(e) });
    toast(errText(e));
  }
}

export async function closePlayer() {
  const p = get().player;
  if (p?.vod) await beforeVodClose();
  set({ player: null, volFlash: 0 });
  document.body.classList.remove("player-open");
  await api.setFullscreen(false).catch(() => undefined);
  if (p) await stopPlayback();
  if (p?.vod) await afterVodClose();
}

export function patchPlayer(patch: Partial<PlayerUI>) {
  const p = get().player;
  if (p) set({ player: { ...p, ...patch } });
}

export async function toggleFavourite(c: Channel) {
  const fav = await api.toggleFavourite(c.sourceId, c.key);
  set(s => ({
    channels: s.channels.map(x => (x.sourceId === c.sourceId && x.key === c.key ? { ...x, fav } : x)),
    playing: s.playing && s.playing.key === c.key ? { ...s.playing, fav } : s.playing,
  }));
  toast(`${fav ? "Added to" : "Removed from"} favourites: ${c.dn}`);
  await refreshLibrary();
}

export async function toggleReminder(c: Channel, p: Prog) {
  const r = { sourceId: c.sourceId, key: c.key, start: p[1], stop: p[2], title: p[3] };
  const added = await api.toggleReminder(r);
  toast(`${added ? "Reminder set" : "Reminder removed"}: ${p[3]} · ${fmt(p[1])}`);
  await refreshLibrary();
}

export async function clearReminders(c?: Channel) {
  const n = await api.clearReminders(c ? { sourceId: c.sourceId, key: c.key } : undefined);
  toast(n ? `Cleared ${n} reminder${n === 1 ? "" : "s"}${c ? ` on ${c.dn}` : ""}` : "No reminders to clear");
  await refreshLibrary();
}

const VOL_STEP = 5;
let volTimer = 0;

function persistAudio() {
  clearTimeout(volTimer);
  volTimer = window.setTimeout(() => {
    const s = get();
    api.setSetting("volume", String(s.volume)).catch(() => undefined);
    api.setSetting("muted", s.muted ? "1" : "0").catch(() => undefined);
  }, 400);
}

function announceAudio() {
  const s = get();
  set({ volFlash: Date.now() });
  if (!s.player) toast(s.muted ? "Muted" : `Volume ${s.volume}%`);
}

export function setVolume(v: number, announce = true) {
  const volume = Math.max(0, Math.min(100, Math.round(v)));
  const wasMuted = get().muted;
  set({ volume, muted: false });
  api.set("volume", String(volume)).catch(() => undefined);
  if (wasMuted) api.set("mute", "no").catch(() => undefined);
  persistAudio();
  if (announce) announceAudio();
}

export const volumeStep = (dir: 1 | -1) => setVolume(get().volume + dir * VOL_STEP);

export function toggleMute() {
  const muted = !get().muted;
  set({ muted });
  api.set("mute", muted ? "yes" : "no").catch(() => undefined);
  persistAudio();
  announceAudio();
}

async function restoreAudio() {
  const [v, m] = await Promise.all([api.getSetting("volume"), api.getSetting("muted")]);
  const volume = v != null && Number.isFinite(Number(v)) ? Math.max(0, Math.min(100, Number(v))) : 100;
  const muted = m === "1";
  set({ volume, muted });
  await api.set("volume", String(volume)).catch(() => undefined);
  await api.set("mute", muted ? "yes" : "no").catch(() => undefined);
}

export function openMenu(e: { clientX: number; clientY: number; preventDefault: () => void; stopPropagation: () => void }, items: MenuItem[]) {
  e.preventDefault();
  e.stopPropagation();
  set({ menu: { x: e.clientX, y: e.clientY, items } });
}

export function reminderMenu(c?: Channel, p?: Prog): MenuItem[] {
  const s = get();
  const total = s.reminders.length;
  const onChannel = c ? s.reminders.filter(r => r.sourceId === c.sourceId && r.key === c.key).length : 0;
  const items: MenuItem[] = [];
  if (c && p && hasReminder(c, p)) items.push({ label: "Remove this reminder", run: () => toggleReminder(c, p) });
  if (c) items.push({ label: `Clear reminders on ${c.dn} (${onChannel})`, run: () => clearReminders(c), disabled: !onChannel });
  items.push({ label: `Clear all reminders (${total})`, run: () => clearReminders(), danger: true, disabled: !total });
  return items;
}

export const hasReminder = (c: Channel, p: Prog) =>
  get().reminders.some(r => r.sourceId === c.sourceId && r.key === c.key && r.start === p[1]);

const ZAP_SETTLE_MS = 500;
let zapTimer = 0;

export function zapSoon(c: Channel) {
  const s = get();
  const r = s.channels.findIndex(x => x.id === c.id);
  if (r >= 0) set({ row: r, progId: null, ft: s.now });
  if (s.player) set({ player: { ...s.player, mode: "live", channel: c, prog: null, vod: null, ended: false } });
  clearTimeout(zapTimer);
  zapTimer = window.setTimeout(() => tune(c), ZAP_SETTLE_MS);
}

export async function zapTo(c: Channel) {
  clearTimeout(zapTimer);
  const s = get();
  const r = s.channels.findIndex(x => x.id === c.id);
  if (r >= 0) set({ row: r, progId: null, ft: s.now });
  if (s.player) set({ player: { ...s.player, mode: "live", channel: c, prog: null, vod: null, ended: false } });
  await tune(c);
}

const notified = new Set<string>();
function checkReminders() {
  const s = get();
  for (const r of s.reminders) {
    const k = `${r.sourceId}|${r.key}|${r.start}`;
    if (r.start - s.now <= 60 && r.start - s.now > -120 && !notified.has(k)) {
      notified.add(k);
      toast(`Starting ${r.start > s.now ? "in 1 min" : "now"}: ${r.title} · ${fmt(r.start)}`);
    }
  }
}

let started = false;
export async function init() {
  if (started) return;
  started = true;
  const info = await api.appInfo();
  setClockOffset(info.clockOffset);
  set({ info, now: nowS(), ft: nowS() });
  if (info.playerReady) restoreAudio().catch(() => undefined);
  on.importProgress(p => set(s => ({ importing: { ...s.importing, [p.sourceId]: p } })));
  on.importDone(async d => {
    set(s => {
      const im = { ...s.importing };
      delete im[d.sourceId];
      return { importing: im };
    });
    toast(d.ok ? `Playlist updated · ${d.summary?.channels} channels, ${d.summary?.programmes} programmes` : `Refresh failed: ${d.error}`);
    await reloadCatalogue();
  });
  on.playerEvent(name => {
    if (name === "playback-restart" || name === "file-loaded") set({ playState: "playing" });
  });
  on.playerEnded(e => {
    const s = get();
    if (s.player?.vod) {
      if (e.reason === END_EOF) onVodEnded();
      else if (e.reason === END_ERROR) set({ playState: "error", playError: "This title could not be opened" });
      return;
    }
    if (e.reason === END_ERROR && s.playState !== "idle") {
      set({ playState: "error", playError: "Stream could not be opened" });
    } else if (e.reason === END_EOF && s.playing) {
      set({ playState: "error", playError: "Stream ended" });
    }
  });
  on.playerStats(st => {
    set({ stats: st });
    onVodStats(st);
  });
  window.setInterval(() => {
    set({ now: nowS() });
    checkReminders();
  }, 15000);
  await reloadCatalogue();
  const sources = get().sources;
  for (const src of sources) {
    if (!src.lastRefresh && !src.importing) api.refreshSource(src.id, true).catch(e => toast(errText(e)));
  }
  const first = get().channels.find(c => progAt(c, get().now)) ?? get().channels[0];
  if (first) set({ row: get().channels.indexOf(first) });
}

export { ensureEpg };
