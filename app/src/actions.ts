import { open as pickFolder } from "@tauri-apps/plugin-dialog";
import { api, on, type Channel, type Group, type GroupRef, type Groups, type ImportProgress, type PlayerStats, type Prog, type RecordingItem, type RecordingStarted, type SourceInfo } from "./api";
import { clearEpg, ensureEpg, progAt, progsOf } from "./epg";
import { isShown, newRequest, playback, showRequest, shownRequest, stopWith, untilStopped, type Shown } from "./playback";
import { get, sameGroup, set, subscribe, upcomingReminders, type MenuItem, type PlayerUI, type Show, type State, type View } from "./store";
import { DEFAULT_COUNTRIES } from "./countries";
import { applyLook, THEMES, type Density, type ThemeId } from "./themes";
import { errText, fmt, fmtDay, latest, nowS, setClockOffset } from "./util";
import { requestScrollToSelection, type ScrollRequest } from "./scroll";
import { forcePlace } from "./video";
import { afterVodClose, afterVodSync, beforeVodClose, onVodEnded, onVodStats, openVodView } from "./vod";

export const NO_PROG = -1;
const END_EOF = 0;
const END_ERROR = 4;
export const WAIT_S = 120;
const RETRY_MS = 3000;
let retryTimer = 0;

let toastTimer = 0;
export function toast(text: string) {
  clearTimeout(toastTimer);
  set({ toast: { text, id: Date.now() } });
  toastTimer = window.setTimeout(() => set({ toast: null }), 2600);
}

export function safely<A extends unknown[]>(run: (...args: A) => unknown, ...args: A) {
  new Promise(resolve => resolve(run(...args))).catch(e => toast(errText(e)));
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
  return ps.length ? ps : [[NO_PROG, W0, W1, guideRanOut(sourceOf(c), get().now) === null ? "No programme information" : ""]];
}

export function selected(): { c: Channel | undefined; p: Prog | undefined } {
  const s = get();
  const c = s.channels[s.row];
  if (!c) return { c, p: undefined };
  const ps = rowProgs(c);
  const p = (s.progId != null && ps.find(x => x[0] === s.progId)) || ps.find(x => x[1] <= s.ft && s.ft < x[2]) || ps.find(x => x[1] >= s.ft) || ps[ps.length - 1];
  return { c, p };
}

const sourcesReq = latest();
const groupsReq = latest();
const rangeReq = latest();
const recState = latest();
const recStarts = latest();
const navigation = latest();
const reloads = latest();
const userMoves = latest();

export function userMoved() {
  userMoves.begin();
}

export const OPENING: Pick<State, "playState" | "playError" | "playDetail" | "stats" | "playStart"> = {
  playState: "opening",
  playError: null,
  playDetail: null,
  stats: null,
  playStart: null,
};

export function guideRanOut(src: SourceInfo | undefined, now: number): number | null {
  return src?.guideUntil != null && src.guideUntil <= now ? src.guideUntil : null;
}

export function sourceOf(c: Channel | undefined): SourceInfo | undefined {
  return c && get().sources.find(x => x.id === c.sourceId);
}

export interface RefreshJob {
  src: SourceInfo;
  p: ImportProgress | undefined;
  paused: boolean;
}

export function refreshJob(s: Pick<State, "sources" | "importing">): RefreshJob | null {
  const src = s.sources.find(x => x.importing || s.importing[x.id]);
  return src ? { src, p: s.importing[src.id], paused: src.paused } : null;
}

export const MB = (b: number) => (b / (1 << 20)).toFixed(b < 10 << 20 ? 1 : 0);

export function jobAmount(p: ImportProgress | undefined): string {
  if (!p?.download || !p.done) return "";
  if (!p.total) return `${MB(p.done)} MB`;
  return `${MB(p.done)} of ${p.estimated ? "about " : ""}${MB(Math.max(p.total, p.done))} MB`;
}

export function jobFraction(p: ImportProgress | undefined): number | null {
  return p?.download && p.total ? Math.min(1, p.done / p.total) : null;
}

export async function togglePauseRefresh(j: RefreshJob) {
  await (j.paused ? api.resumeRefresh(j.src.id) : api.pauseRefresh(j.src.id));
  await loadSources();
}

export async function updateNow(id: number) {
  await api.updateNow(id);
}

export const ranOutText = (t: number) => `The guide ran out on ${fmtDay(t)}`;

export async function loadSources() {
  const current = sourcesReq.begin();
  const sources = await api.listSources();
  if (!current()) return;
  const busy = (id: string) => sources.some(x => x.id === Number(id) && x.importing);
  set(s => ({ sources, importing: Object.fromEntries(Object.entries(s.importing).filter(([id]) => busy(id))) }));
}

interface ChannelsOpts {
  keepRow?: boolean;
  ft?: number;
  select?: { sourceId: number; key: string };
  progId?: number | null;
  scroll?: ScrollRequest;
  still?: () => boolean;
}

export async function loadChannels(group: GroupRef, opts: ChannelsOpts = {}): Promise<boolean> {
  const reload = !!opts.keepRow && sameGroup(get().group, group);
  const nav = reload ? navigation.watch() : navigation.begin();
  const fresh = reload ? reloads.begin() : () => true;
  const channels = await api.channels(group);
  const s = get();
  if (!nav() || !fresh() || (opts.still && !opts.still()) || (reload && !sameGroup(s.group, group))) return false;
  const keep = !!opts.keepRow && sameGroup(s.group, group);
  const was = opts.select ?? (keep ? s.channels[s.row] : undefined);
  const at = was ? channels.findIndex(c => c.sourceId === was.sourceId && c.key === was.key) : -1;
  let ft = opts.ft ?? (keep ? s.ft : s.now);
  if (group.kind === "reminders" && !opts.ft && channels.length) {
    const r = upcomingReminders(s).find(x => x.key === channels[0].key && x.sourceId === channels[0].sourceId);
    if (r) ft = r.start + 1;
  }
  if (opts.scroll) requestScrollToSelection(opts.scroll);
  set({
    group,
    channels,
    row: at >= 0 ? at : keep ? Math.min(s.row, Math.max(0, channels.length - 1)) : 0,
    ft,
    progId: at < 0 ? null : opts.progId === undefined ? s.progId : opts.progId,
  });
  return true;
}

export const visibleGroups = (): Group[] => (get().groups?.groups ?? []).filter(g => !g.hidden);

type Reload = (g: GroupRef, groups: Groups) => boolean;

let wantStart = false;
let wantReload: Reload[] = [];

export async function loadLibrary(need: { start?: boolean; reload?: Reload } = {}): Promise<Groups | null> {
  if (need.start) wantStart = true;
  if (need.reload) wantReload.push(need.reload);
  const current = groupsReq.begin();
  const nav = navigation.watch();
  const [groups, reminders] = await Promise.all([api.groups(), api.reminders(nowS())]);
  if (!current()) return null;
  const start = wantStart;
  const reload = wantReload;
  wantStart = false;
  wantReload = [];
  set({ groups, reminders });
  const g = get().group;
  const shown = groups.groups.filter(x => !x.hidden);
  const valid = g.kind !== "group" || shown.some(x => x.id === g.id);
  if (start) {
    const country = await api.getSetting("preferred_country");
    const home = shown.find(x => x.cc === (country ?? "FR") && x.count > 0) ?? shown[0];
    const first: GroupRef = valid && (g.kind === "group" || groups.library.favourites > 0)
      ? g
      : groups.library.favourites > 0
        ? { kind: "favourites" }
        : home
          ? { kind: "group", id: home.id }
          : { kind: "favourites" };
    if (nav()) await loadChannels(first, { keepRow: valid });
  } else if (!valid) {
    if (nav()) await loadChannels(groups.library.favourites > 0 || !shown[0] ? { kind: "favourites" } : { kind: "group", id: shown[0].id });
  } else if (reload.some(f => f(g, groups))) {
    await loadChannels(g, { keepRow: true });
  }
  return groups;
}

export async function hideGroups(gs: Group[], hidden: boolean) {
  const bySource = new Map<number, string[]>();
  for (const g of gs) bySource.set(g.sourceId, [...(bySource.get(g.sourceId) ?? []), g.extId]);
  for (const [sid, ids] of bySource) await api.setGroupsHidden(sid, ids, hidden);
  await loadLibrary();
  toast(gs.length === 1 ? `${hidden ? "Hidden" : "Shown"}: ${gs[0].dn}` : `${hidden ? "Hidden" : "Shown"}: ${gs.length} groups`);
}

export async function treeChanged(groupIds: number[]) {
  await loadLibrary({ reload: g => g.kind === "group" && groupIds.includes(g.id) });
}

export async function showGroups(gs: Group[]) {
  for (const g of gs) if (g.count < g.total) await api.showGroupChannels(g.sourceId, g.extId);
  const hidden = gs.filter(g => g.hidden);
  if (hidden.length) await hideGroups(hidden, false);
  else await treeChanged(gs.map(g => g.id));
}

export async function setGroupOrderList(sourceId: number, ordered: Group[]) {
  await api.setGroupOrder(sourceId, ordered.map(g => g.extId));
  await loadLibrary();
}

export async function moveGroupTo(g: Group, target: number) {
  const all = (get().groups?.groups ?? []).filter(x => x.sourceId === g.sourceId);
  const vis = all.filter(x => !x.hidden);
  const vi = vis.findIndex(x => x.id === g.id);
  if (vi < 0 || target < 0 || target >= vis.length || target === vi) return false;
  const order = vis.filter(x => x.id !== g.id);
  order.splice(target, 0, g);
  const hidden = all.filter(x => x.hidden);
  await api.setGroupOrder(g.sourceId, [...order, ...hidden].map(x => x.extId));
  await loadLibrary();
  return true;
}

export async function moveGroup(g: Group, where: "top" | "up" | "down" | "bottom") {
  const vis = visibleGroups().filter(x => x.sourceId === g.sourceId);
  const vi = vis.findIndex(x => x.id === g.id);
  const target = where === "top" ? 0 : where === "bottom" ? vis.length - 1 : vi + (where === "up" ? -1 : 1);
  if (await moveGroupTo(g, target)) set({ gfocus: 3 + visibleGroups().findIndex(x => x.id === g.id) });
}

export async function renameGroup(g: Group, name: string) {
  set({ renaming: null });
  const clean = name.trim();
  if (clean === g.dn) return;
  await api.renameGroup(g.sourceId, g.extId, clean && clean !== g.original ? clean : null);
  await loadLibrary();
  toast(clean && clean !== g.original ? `Renamed to ${clean}` : `Name reset: ${g.original}`);
}

export async function resetGroups(sourceId: number) {
  await api.resetGroups(sourceId);
  await loadLibrary({ reload: (g, groups) => g.kind === "group" && groups.groups.some(x => x.id === g.id && x.sourceId === sourceId) });
  toast("Groups and channel order reset");
}

const currentGroup = (): Group | undefined => {
  const g = get().group;
  return g.kind === "group" ? get().groups?.groups.find(x => x.id === g.id) : undefined;
};

export async function moveChannel(from: number, to: number) {
  const s = get();
  const g = currentGroup();
  const at = to > from ? to - 1 : to;
  if (!g || from < 0 || from >= s.channels.length || at === from) return;
  const group = s.group;
  const list = [...s.channels];
  const [c] = list.splice(from, 1);
  list.splice(Math.max(0, Math.min(list.length, at)), 0, c);
  set({ channels: list, row: list.indexOf(c), progId: null });
  try {
    await api.setChannelOrder(g.sourceId, g.extId, list.map(x => x.key));
  } catch (e) {
    toast(`Couldn't save the channel order: ${errText(e)}`);
    if (sameGroup(get().group, group)) await loadChannels(group, { keepRow: true });
  }
}

async function resetChannelOrder(c: Channel) {
  const g = currentGroup();
  if (!g) return;
  const group = get().group;
  await api.resetChannelOrder(g.sourceId, g.extId);
  if (!(await loadChannels(group, { keepRow: true }))) return;
  const r = get().channels.findIndex(x => x.id === c.id);
  if (r >= 0) set({ row: r });
  toast(`Channel order reset: ${g.dn}`);
}

export function channelMenu(c: Channel): MenuItem[] {
  if (!currentGroup()) return reminderMenu(c);
  const n = get().channels.length;
  const i = get().channels.findIndex(x => x.id === c.id);
  return [
    { label: "Move to top", run: () => moveChannel(i, 0), disabled: i <= 0 },
    { label: "Move up", run: () => moveChannel(i, i - 1), disabled: i <= 0 },
    { label: "Move down", run: () => moveChannel(i, i + 2), disabled: i < 0 || i >= n - 1 },
    { label: "Move to bottom", run: () => moveChannel(i, n), disabled: i < 0 || i >= n - 1 },
    { label: "Reset channel order", run: () => resetChannelOrder(c) },
    ...reminderMenu(c),
  ];
}

export function groupMenu(g: Group): MenuItem[] {
  const vis = visibleGroups().filter(x => x.sourceId === g.sourceId);
  const i = vis.findIndex(x => x.id === g.id);
  const sameCc = g.cc ? vis.filter(x => x.cc === g.cc) : [];
  return [
    { label: "Rename…", run: () => set({ renaming: g.id }) },
    ...(g.dn !== g.original ? [{ label: `Reset name (${g.original})`, run: () => renameGroup(g, "") }] : []),
    { label: "Move to top", run: () => moveGroup(g, "top"), disabled: i <= 0 },
    { label: "Move up", run: () => moveGroup(g, "up"), disabled: i <= 0 },
    { label: "Move down", run: () => moveGroup(g, "down"), disabled: i < 0 || i >= vis.length - 1 },
    { label: "Move to bottom", run: () => moveGroup(g, "bottom"), disabled: i < 0 || i >= vis.length - 1 },
    { label: "Hide group", run: () => hideGroups([g], true) },
    ...(sameCc.length > 1 ? [{ label: `Hide all ${g.cc} groups (${sameCc.length})`, run: () => hideGroups(sameCc, true), danger: true }] : []),
    { label: "Manage groups…", run: () => setView("settings") },
  ];
}

export async function refreshLibrary() {
  await loadLibrary({ reload: g => g.kind !== "group" });
}

export async function reloadCatalogue() {
  const current = rangeReq.begin();
  const [range] = await Promise.all([api.epgRange(), loadSources()]);
  if (current()) {
    clearEpg();
    set({ range });
  }
  await loadLibrary({ start: true });
}

export const fullscreen = (on: boolean) =>
  api.setFullscreen(on).catch(e => console.error(`full screen could not be turned ${on ? "on" : "off"}`, e));

export async function playRecording(r: RecordingItem) {
  const current = playback.begin();
  const s = get();
  showRequest("none");
  set({
    player: {
      mode: "movie",
      channel: null,
      vod: { kind: "movie", sourceId: -1, id: r.id, ext: "ts", title: r.title, sub: `${r.channel} · recording`, poster: null, parent: null, next: null },
      ended: false, show: null, list: false, lf: 0, menu: false, stats: false, zap: "", ui: true,
    },
    prevPlaying: s.playing ?? s.prevPlaying,
    playing: null,
    playingCatchup: false,
    catchupShow: null,
    ...OPENING,
  });
  document.body.classList.add("player-open");
  await fullscreen(true);
  await untilStopped();
  if (!current()) return;
  const request = newRequest();
  try {
    await api.playRecording(r.id, request);
  } catch (e) {
    if (!isShown(request)) return;
    set({ playState: "error", playError: errText(e) });
    toast(errText(e));
  }
}

export function setView(view: View) {
  if (get().reorder) set({ reorder: false });
  if (view !== "settings" && get().settingsAt) set({ settingsAt: null });
  if (view === "movies" || view === "series") {
    openVodView(view === "movies" ? "movie" : "series");
    return;
  }
  set({ view, zone: "grid", detail: null });
}

const SEARCH_CC_KEY = "search_countries";

/** Settings, scrolled to one section. The section links keep that section highlighted until the user scrolls,
 *  even when it sits too low to reach the top of the page. */
export function openSettingsAt(id: string, smooth = false) {
  if (get().view !== "settings") setView("settings");
  set({ settingsAt: { id, smooth } });
}

export function openUpdates() {
  openSettingsAt("set-updates");
}

/** Saved as a comma list; unset means the defaults and an empty value means none. */
async function loadSearchCountries() {
  const [list, pref] = await Promise.all([api.getSetting(SEARCH_CC_KEY), api.getSetting("preferred_country")]);
  set({
    searchCc: list == null ? DEFAULT_COUNTRIES : list.split(",").filter(Boolean),
    prefCc: pref || "FR",
  });
}

/** Changes the Search countries. If the preferred country was removed, the first one left takes its place, so
 *  Search never ranks a country the user no longer picks. */
export function setSearchCountries(f: (cur: string[]) => string[]) {
  const searchCc = [...new Set(f(get().searchCc))];
  set({ searchCc });
  api.setSetting(SEARCH_CC_KEY, searchCc.join(",")).catch(e => toast(errText(e)));
  if (searchCc.length && !searchCc.includes(get().prefCc)) setPreferredCountry(searchCc[0]);
}

export function setPreferredCountry(cc: string) {
  set({ prefCc: cc });
  api.setSetting("preferred_country", cc).catch(e => toast(errText(e)));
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

const tuned = (c: Channel) => {
  const s = get();
  return s.playing?.id === c.id && !s.playingCatchup && s.playState !== "error";
};

export async function tune(c: Channel) {
  if (tuned(c)) return;
  await tuneWith(c, playback.begin());
}

async function tuneWith(c: Channel, current: () => boolean) {
  await untilStopped();
  if (!current()) return;
  const s = get();
  const request = newRequest();
  set({ playingCatchup: false, catchupShow: null, prevPlaying: s.playing && s.playing.id !== c.id ? s.playing : s.prevPlaying, playing: c, ...OPENING });
  try {
    await api.playChannel(c.id, request);
  } catch (e) {
    if (isShown(request)) {
      set({ playState: "error", playError: errText(e) });
      toast(errText(e));
    }
    return;
  }
  if (!isShown(request)) return;
  api.setSetting("last_channel", JSON.stringify({ sourceId: c.sourceId, key: c.key })).catch(e => console.error("the last channel could not be saved", e));
  safely(refreshLibrary);
}

export function stopPlayback(): Promise<boolean> {
  const current = playback.begin();
  const s = get();
  const request = shownRequest();
  const was = { playing: s.playing, playingCatchup: s.playingCatchup, catchupShow: s.catchupShow, stats: s.stats, playStart: s.playStart };
  showRequest("none");
  set({ playing: null, playingCatchup: false, catchupShow: null, playState: "idle", playError: null, playDetail: null, stats: null, playStart: null });
  const done = api.stop().then(
    () => true,
    e => {
      const why = `Couldn't stop playback: ${errText(e)}`;
      toast(why);
      if (current()) {
        showRequest(request);
        set({ ...was, playState: "error", playError: why, playDetail: null });
      }
      return false;
    },
  );
  stopWith(done);
  return done;
}

const freshPlayer = (mode: PlayerUI["mode"], channel: Channel | null, show: Show | null): PlayerUI => ({
  mode, channel, vod: null, ended: false, show, list: false, lf: 0, menu: false, stats: false, zap: "", ui: true,
});

export async function openLive(c: Channel) {
  const current = playback.begin();
  const fresh = !tuned(c);
  set({ player: freshPlayer("live", c, null) });
  document.body.classList.add("player-open");
  await fullscreen(true);
  if (fresh && current()) await tuneWith(c, current);
}

export const showOf = (p: Prog): Show => ({ start: p[1], stop: p[2], title: p[3] });

export function isPlayingCatchup(c: Channel, show: Pick<Show, "start" | "stop">) {
  const s = get();
  const cu = s.catchupShow;
  return s.playingCatchup && s.playing?.sourceId === c.sourceId && s.playing.key === c.key && cu?.start === show.start && cu.stop === show.stop && s.playState !== "error";
}

async function startCatchup(c: Channel, show: Show, current: () => boolean) {
  await untilStopped();
  if (!current()) return;
  const s = get();
  const request = newRequest();
  set({ playingCatchup: true, catchupShow: show, prevPlaying: s.playing && s.playing.id !== c.id ? s.playing : s.prevPlaying, playing: c, ...OPENING });
  try {
    await api.playCatchup(c.id, show.start, show.stop, request);
  } catch (e) {
    if (!isShown(request)) return;
    set({ playState: "error", playError: errText(e) });
    toast(errText(e));
  }
}

export async function previewCatchup(c: Channel, show: Show) {
  if (isPlayingCatchup(c, show)) return;
  await startCatchup(c, show, playback.begin());
}

export async function openCatchup(c: Channel, show: Show) {
  const current = playback.begin();
  const fresh = !isPlayingCatchup(c, show);
  set({ player: freshPlayer("catchup", c, show) });
  document.body.classList.add("player-open");
  await fullscreen(true);
  if (fresh && current()) await startCatchup(c, show, current);
}

export async function openPreviewFull() {
  const s = get();
  if (!s.playing) return;
  if (s.playingCatchup && s.catchupShow) return openCatchup(s.playing, s.catchupShow);
  return openLive(s.playing);
}

export async function closePlayer() {
  cancelPendingZap();
  const current = playback.begin();
  const p = get().player;
  if (p?.vod) await beforeVodClose();
  if (!current()) return;
  const keep = p?.mode === "live" || (p?.mode === "catchup" && get().view === "live" && get().playingCatchup);
  if (p && !keep) {
    const stopping = stopPlayback();
    const still = playback.watch();
    if (!(await stopping) || !still()) return;
  }
  set({ player: null, volFlash: 0 });
  document.body.classList.remove("player-open");
  await fullscreen(false);
  if (p?.vod) await afterVodClose();
}

export async function togglePip() {
  const on = !get().pip;
  try {
    await api.setPip(on);
    set({ pip: on });
    if (!on) forcePlace();
  } catch (e) {
    toast(`Picture in picture failed: ${errText(e)}`);
  }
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

const NET_KEEP = 150;

function netPoint(st: PlayerStats) {
  const p = st.props;
  const cache = p["demuxer-cache-state"];
  const bps = Number(p["video-bitrate"] ?? 0) + Number(p["audio-bitrate"] ?? 0);
  return {
    t: Date.now(),
    down: Number(p["cache-speed"] ?? 0) * 8 / 1e6,
    bitrate: bps / 1e6,
    buf: (cache?.["fw-bytes"] ?? 0) / 1048576,
  };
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

async function syncAudioFromPlayer() {
  const [v, m] = await Promise.all([api.get("volume"), api.get("mute")]).catch(() => [null, null]);
  const volume = v != null && Number.isFinite(Number(v)) ? Math.max(0, Math.min(100, Math.round(Number(v)))) : get().volume;
  const muted = m == null ? get().muted : m === "yes";
  if (volume === get().volume && muted === get().muted) return;
  set({ volume, muted });
  persistAudio();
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

export async function chooseRecordingsFolder(): Promise<string | null> {
  const picked = await pickFolder({ directory: true, multiple: false, title: "Choose where recordings are saved" });
  if (typeof picked !== "string") return null;
  await api.setSetting("recordings_dir", picked);
  return picked;
}

export function canRecord(c: Channel, p: Prog, now = get().now) {
  if (p[0] === NO_PROG) return false;
  if (p[1] > now) return true;
  return p[2] <= now && c.archiveDays > 0 && now - p[1] <= c.archiveDays * 86400;
}

export async function recordShow(c: Channel, p: Prog) {
  try {
    if (!(await api.getSetting("recordings_dir")) && !(await chooseRecordingsFolder())) return;
    await api.scheduleRecording(c.id, p[3], p[1], p[2]);
    toast(p[1] > get().now ? `Recording set: ${p[3]} · ${fmt(p[1])}` : `Recording queued: ${p[3]}`);
  } catch (e) {
    toast(errText(e));
  }
}

export function reminderMenu(c?: Channel, p?: Prog): MenuItem[] {
  const upcoming = upcomingReminders(get());
  const total = upcoming.length;
  const onChannel = c ? upcoming.filter(r => r.sourceId === c.sourceId && r.key === c.key).length : 0;
  const items: MenuItem[] = [];
  if (c && p) items.push({ label: "Record this show…", run: () => recordShow(c, p), disabled: !canRecord(c, p) });
  if (c && p && hasReminder(c, p)) items.push({ label: "Remove this reminder", run: () => toggleReminder(c, p) });
  if (c) items.push({ label: `Clear reminders on ${c.dn} (${onChannel})`, run: () => clearReminders(c), disabled: !onChannel });
  items.push({ label: `Clear all reminders (${total})`, run: () => clearReminders(), danger: true, disabled: !total });
  return items;
}

export const hasReminder = (c: Channel, p: Prog) =>
  upcomingReminders(get()).some(r => r.sourceId === c.sourceId && r.key === c.key && r.start === p[1]);

const ZAP_SETTLE_MS = 500;
const ZAP_DIGITS_MS = 1200;
let zapTimer = 0;
let digitTimer = 0;
let zapBuf = "";
const digitZap = latest();

function cancelArrowZap() {
  clearTimeout(zapTimer);
}

function cancelDigitZap() {
  clearTimeout(digitTimer);
  zapBuf = "";
  digitZap.begin();
}

export function cancelPendingZap() {
  cancelArrowZap();
  cancelDigitZap();
  const { player, playing } = get();
  if (player?.mode === "live") patchPlayer({ zap: "", channel: playing ?? player.channel });
}

export function zapDigit(d: string) {
  cancelArrowZap();
  digitZap.begin();
  zapBuf += d;
  const { player, playing } = get();
  patchPlayer({ zap: zapBuf, channel: playing ?? player?.channel ?? null });
  clearTimeout(digitTimer);
  digitTimer = window.setTimeout(async () => {
    const n = zapBuf;
    zapBuf = "";
    patchPlayer({ zap: "" });
    const current = digitZap.begin();
    let c: Channel | null;
    try {
      c = await api.channelByNum(Number(n));
    } catch (e) {
      if (current()) toast(`Couldn't look up channel ${n}: ${errText(e)}`);
      return;
    }
    if (!current()) return;
    if (c) await zapTo(c);
    else toast(`No channel ${n}`);
  }, ZAP_DIGITS_MS);
}

function showZap(c: Channel) {
  userMoved();
  const s = get();
  const r = s.channels.findIndex(x => x.id === c.id);
  if (r >= 0) set({ row: r, progId: null, ft: s.now });
  if (s.player) set({ player: { ...s.player, mode: "live", channel: c, show: null, vod: null, ended: false, zap: "" } });
}

export function zapSoon(c: Channel) {
  cancelArrowZap();
  cancelDigitZap();
  showZap(c);
  zapTimer = window.setTimeout(() => safely(tune, c), ZAP_SETTLE_MS);
}

export async function zapTo(c: Channel) {
  cancelArrowZap();
  cancelDigitZap();
  showZap(c);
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

function parseLastChannel(raw: string): { sourceId: number; key: string } | null {
  let v: unknown;
  try {
    v = JSON.parse(raw);
  } catch {
    return null;
  }
  if (typeof v !== "object" || v === null) return null;
  const { sourceId, key } = v as Record<string, unknown>;
  return typeof sourceId === "number" && typeof key === "string" ? { sourceId, key } : null;
}

async function restoreLast(moved: () => boolean, played: () => boolean): Promise<boolean> {
  const raw = await api.getSetting("last_channel");
  const ref = raw ? parseLastChannel(raw) : null;
  if (!ref) return false;
  const c = await api.channelByKey(ref.sourceId, ref.key);
  const untouched = () => moved() && played();
  if (!c || c.group == null || !untouched()) return false;
  if (!(await loadChannels({ kind: "group", id: c.group }, { ft: get().now, select: ref, progId: null, still: untouched }))) return false;
  const picked = get().channels[get().row];
  if (!picked || picked.id !== c.id) return false;
  await tune(picked);
  return true;
}

async function pickStartRow(untouched: () => boolean) {
  const { channels, row, now } = get();
  await ensureEpg(channels, now, now + 1);
  if (!untouched() || get().channels !== channels || get().row !== row) return;
  const first = channels.find(c => progAt(c, now));
  if (!first) return;
  requestScrollToSelection("row");
  set({ row: channels.indexOf(first) });
}

function setRecording(activeRec: number | null, recPaused: boolean) {
  recState.begin();
  set({ activeRec, recPaused });
}

export async function syncRecordingState() {
  const current = recState.begin();
  try {
    const st = await api.recordingState();
    if (current()) set({ activeRec: st.id, recPaused: st.paused });
  } catch (e) {
    console.error("the recording state could not be read", e);
  }
}

export async function togglePauseRecording() {
  if (get().activeRec == null) return;
  const p = get().recPaused ? api.resumeRecording() : api.pauseRecording();
  await p.then(() => toast(get().recPaused ? "Recording resumed" : "Recording paused"), e => toast(errText(e)));
  await syncRecordingState();
}

export async function toggleRecord() {
  const s = get();
  if (s.activeRec != null) {
    try {
      await api.stopRecording();
      setRecording(null, false);
      toast("Recording stopped");
    } catch (e) {
      toast(errText(e));
      await syncRecordingState();
    }
    return;
  }
  if (!s.playing) return toast("Nothing is playing");
  try {
    if (!(await api.getSetting("recordings_dir")) && !(await chooseRecordingsFolder())) return;
    cancelPendingZap();
    const now = get();
    const c = now.playing;
    if (!c) return toast("Nothing is playing");
    const show = now.playingCatchup ? now.catchupShow : null;
    const live = progAt(c, now.now);
    const title = show ? show.title : live ? live[3] : c.dn;
    const start = show ? show.start : now.now;
    const stop = show ? show.stop : 0;
    const id = await api.recordNow(title, start, stop);
    setRecording(id, false);
    toast(`Recording: ${title}`);
  } catch (e) {
    toast(errText(e));
  }
}

export async function cancelRecordingWarning(id: number) {
  set({ recWarn: null });
  try {
    await api.cancelRecording(id);
    toast("Recording cancelled");
  } catch (e) {
    toast(errText(e));
  }
  await syncRecordingState();
}

function showAsRecording(r: RecordingStarted) {
  cancelPendingZap();
  playback.begin();
  const current = recStarts.begin();
  showRequest(null);
  const s = get();
  const P = s.player;
  const saving = P?.vod ? beforeVodClose() : null;
  const show: Show | null = r.catchup ? { start: r.start, stop: r.stop, title: r.title } : null;
  set({
    recWarn: null,
    playing: null,
    playingCatchup: r.catchup,
    catchupShow: show,
    ...OPENING,
    prevPlaying: s.playing ?? s.prevPlaying,
    player: P ? freshPlayer(r.catchup ? "catchup" : "live", null, show) : null,
  });
  toast(`Recording: ${r.title} · ${r.channel}`);
  if (saving) void saving.then(afterVodClose);
  api.channelByKey(r.sourceId, r.key).then(
    c => {
      if (!current() || !isShown(null)) return;
      if (!c) return toast(`Recording ${r.channel}: this channel is no longer in the list`);
      const p = get().player;
      set({ playing: c, player: p && !p.vod ? { ...p, channel: c } : p });
    },
    e => toast(`Recording ${r.channel}: couldn't find the channel: ${errText(e)}`),
  );
}

const UPDATE_EVERY_MS = 12 * 3600 * 1000;

export async function checkForUpdate(manual: boolean) {
  const u = get().upd;
  if (u.state === "checking" || u.state === "downloading" || u.state === "installing") return;
  set({ upd: { ...u, state: "checking", error: null } });
  try {
    const info = await api.checkUpdate();
    set(s => ({ upd: { ...s.upd, state: info ? (info.needs ? "blocked" : "available") : "current", info, checkedAt: nowS() } }));
    if (info && !info.needs && !manual && u.info?.version !== info.version) toast(`AlterTV ${info.version} is available · Settings › Updates`);
  } catch (e) {
    set(s => ({ upd: manual ? { ...s.upd, state: "error", info: null, error: errText(e) } : { ...s.upd, state: s.upd.info ? (s.upd.info.needs ? "blocked" : "available") : "idle" } }));
  }
}

let consBusy = false;
let consFreshAfter = false;
let consAsked = false;

export async function refreshConnections(fresh: boolean, asked = false) {
  if (asked) consAsked = true;
  if (consBusy) {
    if (fresh) consFreshAfter = true;
    return;
  }
  consBusy = true;
  const report = consAsked;
  consAsked = false;
  try {
    set({ cons: await api.currentConnections(fresh) });
  } catch (e) {
    if (report) toast(`Couldn't check the connections in use: ${errText(e)}`);
    else console.error("the connections in use could not be checked", e);
    set({ cons: null });
  } finally {
    consBusy = false;
  }
  if (consFreshAfter) {
    consFreshAfter = false;
    await refreshConnections(true);
  }
}

export async function installUpdate() {
  set(s => ({ upd: { ...s.upd, state: "downloading", got: 0, total: null, error: null } }));
  try {
    await api.installUpdate();
  } catch (e) {
    set(s => ({ upd: { ...s.upd, state: "error", error: errText(e) } }));
  }
}

async function explainFailure(sourceId: number, request: number | null, wait = false) {
  const why = await api.explainStreamFailure(sourceId).catch(e => {
    console.error("the stream failure could not be explained", e);
    return null;
  });
  if (!why || !isShown(request) || get().playState !== "error") return;
  const text = why.charAt(0).toUpperCase() + why.slice(1);
  if (wait) waitForConnection(text);
  else set({ playError: text });
}

function waitForConnection(why: string) {
  set({ playState: "waiting", playError: why, playDetail: null, waitUntil: Date.now() + WAIT_S * 1000 });
  scheduleRetry(RETRY_MS);
}

function scheduleRetry(ms: number) {
  clearTimeout(retryTimer);
  const request = shownRequest();
  retryTimer = window.setTimeout(() => void retryConnection(request), ms);
}

async function retryConnection(waitingOn: Shown) {
  const s = get();
  const c = s.playing;
  if (shownRequest() !== waitingOn || s.playState !== "waiting" || !c) return;
  const request = newRequest();
  try {
    if (s.playingCatchup && s.catchupShow) await api.playCatchup(c.id, s.catchupShow.start, s.catchupShow.stop, request);
    else await api.playChannel(c.id, request);
  } catch (e) {
    if (isShown(request)) set({ playState: "error", playError: errText(e), waitUntil: null });
  }
}

export async function cancelWaiting() {
  if (await stopPlayback()) await closePlayer();
}

export function retryConnectionNow() {
  if (get().playState !== "waiting") return;
  clearTimeout(retryTimer);
  void retryConnection(shownRequest());
}

let started = false;
export async function init() {
  if (started) return;
  started = true;
  const moved = userMoves.watch();
  const played = playback.watch();
  const info = await api.appInfo();
  setClockOffset(info.clockOffset);
  set({ info, now: nowS(), ft: nowS() });
  on.updateProgress(p => set(s => ({ upd: { ...s.upd, got: p.downloaded, total: p.total } })));
  on.updateInstalling(() => set(s => ({ upd: { ...s.upd, state: "installing" } })));
  if (!info.devData) {
    window.setTimeout(() => checkForUpdate(false), 8000);
    window.setInterval(() => checkForUpdate(false), UPDATE_EVERY_MS);
  }
  if (info.playerReady) restoreAudio().catch(() => undefined);
  on.importProgress(p => set(s => ({ importing: { ...s.importing, [p.sourceId]: p } })));
  on.sourcesChanged(() => loadSources().catch(e => toast(errText(e))));
  on.importDone(async d => {
    set(s => {
      const im = { ...s.importing };
      delete im[d.sourceId];
      return { importing: im, sources: s.sources.map(x => (x.id === d.sourceId ? { ...x, importing: false, paused: false } : x)) };
    });
    const titles = d.summary?.titles ? `, ${d.summary.titles.toLocaleString()} movies & series` : "";
    const odd = d.summary?.unsupported ? ` · ${d.summary.unsupported.toLocaleString()} entries skipped (only http and https addresses are supported)` : "";
    const warn = d.summary?.warnings?.length ? ` · ${d.summary.warnings.join(" · ")}` : "";
    if (!d.ok) toast(d.auto ? `Update failed: ${d.error}${d.retryAt ? `. AlterTV tries again at ${fmt(d.retryAt)}` : ""}` : `Refresh failed: ${d.error}`);
    else if (!d.auto) toast(`Playlist updated · ${d.summary?.channels} channels, ${d.summary?.programmes} programmes${titles}${odd}${warn}`);
    try {
      await reloadCatalogue();
    } catch (e) {
      toast(`Couldn't reload the channel list: ${errText(e)}`);
    }
    if (d.summary?.titles) for (const k of ["movie", "series"] as const) void afterVodSync(k);
  });
  let trayRec = false;
  subscribe(() => {
    const rec = get().activeRec != null;
    if (rec === trayRec) return;
    trayRec = rec;
    api.setTrayRecording(rec).catch(() => undefined);
  });
  on.vodSynced(d => {
    set(s => {
      const im = { ...s.importing };
      delete im[d.sourceId];
      return { importing: im };
    });
    if (d.ok) void afterVodSync(d.kind);
  });
  on.pipChanged(v => {
    set({ pip: v });
    if (!v) {
      forcePlace();
      syncAudioFromPlayer();
    }
  });
  on.appHidden(kept => {
    cancelPendingZap();
    if (kept) return;
    playback.begin();
    showRequest("none");
    document.body.classList.remove("player-open");
    set({ player: null, playing: null, playingCatchup: false, catchupShow: null, playState: "idle", playError: null, playDetail: null, stats: null, playStart: null, volFlash: 0 });
  });
  on.recordingWarning(w => set({ recWarn: { ...w, at: Date.now() } }));
  on.recordingChanged(() => {
    void syncRecordingState();
  });
  on.recordingStarted(showAsRecording);
  on.playerEvent(e => {
    if (!isShown(e.request)) return;
    if (e.name === "playback-restart" || e.name === "file-loaded") set(s => ({ playState: "playing", playStart: s.playStart ?? Date.now() }));
  });
  on.playerEnded(e => {
    if (!isShown(e.request)) return;
    const s = get();
    if (s.player?.vod) {
      if (e.reason === END_EOF) void onVodEnded();
      else if (e.reason === END_ERROR) {
        set({ playState: "error", playError: "This title could not be opened" });
        void explainFailure(s.player.vod.sourceId, e.request);
      }
      return;
    }
    if (e.reason === END_ERROR && s.playState === "waiting") {
      if (Date.now() < (s.waitUntil ?? 0)) scheduleRetry(RETRY_MS);
      else set({ playState: "error", waitUntil: null });
    } else if (e.reason === END_ERROR && s.playState !== "idle") {
      set({ playState: "error", playError: "Stream could not be opened", playDetail: e.detail });
      if (s.playing) void explainFailure(s.playing.sourceId, e.request, s.playStart == null);
    } else if (e.reason === END_EOF && s.playing) {
      set({ playState: "error", playError: s.playingCatchup ? "This show has ended · press Live or L to go back to live" : "Stream ended", playDetail: e.detail });
    }
  });
  on.recordingStreamClosed(request => {
    if (isShown(request) && get().playing) set({ playState: "error", playError: "The recording has ended and its stream was closed", playDetail: null, stats: null });
  });
  on.playerReconnecting(e => {
    if (!isShown(e.request)) return;
    set({
      playState: "reconnecting",
      playError: `Connection lost · reconnecting in ${e.wait} s (try ${e.attempt} of ${e.max})`,
      playDetail: e.detail,
    });
  });
  on.playerStats(st => {
    if (!isShown(st.request)) return;
    const pt = netPoint(st);
    set(s => ({ stats: st, statsAt: Date.now(), net: [...(s.stats ? s.net : []), pt].slice(-NET_KEEP) }));
    onVodStats(st);
  });
  window.setInterval(() => {
    set({ now: nowS() });
    checkReminders();
  }, 15000);
  await reloadCatalogue();
  loadSearchCountries().catch(e => console.error("the Search countries could not be read", e));
  const restored = await restoreLast(moved, played).catch(e => {
    toast(`Couldn't open the last channel: ${errText(e)}`);
    return false;
  });
  const sources = get().sources;
  for (const src of sources) {
    if (!src.lastRefresh && !src.importing) api.refreshSource(src.id, true).catch(e => toast(errText(e)));
  }
  if (!restored) await pickStartRow(() => moved() && played());
}

export { ensureEpg };
