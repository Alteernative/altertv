import { api, type Episode, type MovieDetail, type PlayerStats, type SeriesDetail, type VodItem, type VodKind } from "./api";
import { toast } from "./actions";
import { get, set, type VodPlay, type VodState } from "./store";
import { errText } from "./util";

export const PAGE = 120;
export const SORTS: [string, string][] = [
  ["", "Provider order"],
  ["added", "Recently added"],
  ["title", "A–Z"],
  ["rating", "Rating"],
  ["year", "Year"],
];
const SAVE_EVERY_MS = 10000;
const RESUME_MIN_S = 30;
const OFFLINE = "offline:";

const blank = (kind: VodKind): VodState => ({
  kind, cats: [], cat: null, items: [], shown: 0, sort: "", loading: false, updating: false, error: null, offline: false, cont: [],
});

export const patchVod = (p: Partial<VodState>) => set(s => ({ vod: { ...s.vod, ...p } }));

const viewOf = (kind: VodKind) => (kind === "movie" ? "movies" : "series");

export function friendly(e: unknown) {
  const t = errText(e);
  return t.startsWith(OFFLINE) ? "Not available in the offline data" : t;
}

export async function refreshContinue() {
  const kind = get().vod.kind;
  const cont = await api.continueWatching(kind).catch(() => []);
  if (get().vod.kind === kind) patchVod({ cont });
}

export async function openVodView(kind: VodKind) {
  set({ view: viewOf(kind), zone: "grid", detail: null });
  const s = get();
  if (s.vod.kind === kind && s.vod.cats.length) {
    await refreshContinue();
    return;
  }
  set({ vod: { ...blank(kind), loading: true } });
  try {
    const [cats, cont, saved, country] = await Promise.all([
      api.vodCategories(kind),
      api.continueWatching(kind),
      api.getSetting(`vod_cat_${kind}`),
      api.getSetting("preferred_country"),
    ]);
    if (get().vod.kind !== kind) return;
    patchVod({ cats, cont, loading: false });
    const [sid, cid] = (saved ?? "").split(":").map(Number);
    const first =
      cats.find(c => c.sourceId === sid && c.id === cid) ??
      cats.find(c => c.fetched) ??
      cats.find(c => c.cc === (country ?? "FR")) ??
      cats[0];
    if (first) await selectCategory(first.sourceId, first.id);
  } catch (e) {
    patchVod({ loading: false, error: friendly(e) });
  }
}

export async function selectCategory(sourceId: number, id: number, refresh = false) {
  const kind = get().vod.kind;
  patchVod({ cat: { sourceId, id }, loading: true, updating: false, error: null, offline: false, items: [], shown: 0 });
  api.setSetting(`vod_cat_${kind}`, `${sourceId}:${id}`).catch(() => undefined);
  try {
    const r = await api.vodItems(sourceId, kind, id, get().vod.sort, refresh);
    const cur = get().vod;
    if (cur.kind !== kind || cur.cat?.id !== id || cur.cat.sourceId !== sourceId) return;
    patchVod({
      items: r.items,
      shown: PAGE,
      loading: false,
      error: r.items.length ? null : r.offline ? "This category is not in the offline data." : r.error,
      offline: r.offline,
      cats: cur.cats.map(c => (c.sourceId === sourceId && c.id === id ? { ...c, items: r.fetched ? r.items.length : c.items, fetched: r.fetched } : c)),
    });
    if (r.error && r.items.length) toast(`Showing the saved list · ${friendly(r.error)}`);
    if (r.stale && !refresh && r.items.length) void refreshInBackground(sourceId, kind, id);
  } catch (e) {
    patchVod({ loading: false, error: friendly(e) });
  }
}

/** Downloads a fresh copy of an old saved list while the saved one stays on screen. */
async function refreshInBackground(sourceId: number, kind: VodKind, id: number) {
  patchVod({ updating: true });
  const r = await api.vodItems(sourceId, kind, id, get().vod.sort, true).catch(() => null);
  const cur = get().vod;
  if (cur.kind !== kind || cur.cat?.id !== id || cur.cat.sourceId !== sourceId) return;
  if (!r || r.error || !r.items.length) {
    patchVod({ updating: false });
    return;
  }
  patchVod({
    updating: false,
    items: r.items,
    cats: cur.cats.map(c => (c.sourceId === sourceId && c.id === id ? { ...c, items: r.items.length, fetched: r.fetched } : c)),
  });
}

export async function setSort(sort: string) {
  patchVod({ sort });
  const c = get().vod.cat;
  if (c) await selectCategory(c.sourceId, c.id);
}

export function showMore() {
  const v = get().vod;
  if (v.shown < v.items.length) patchVod({ shown: v.shown + PAGE });
}

const firstUnwatched = (d: SeriesDetail): Episode | undefined => {
  const all = d.seasons.flatMap(s => s.episodes);
  const started = all.filter(e => e.resume && !e.resume.watched && e.resume.pos >= RESUME_MIN_S);
  if (started.length) return started[0];
  let lastWatched = -1;
  all.forEach((e, i) => {
    if (e.resume?.watched) lastWatched = i;
  });
  return all[lastWatched + 1] ?? all[0];
};

export const resumeEpisode = firstUnwatched;

export async function openDetail(it: { sourceId: number; kind: VodKind; id: number; title: string }) {
  set({ detail: { kind: "loading", title: it.title } });
  try {
    if (it.kind === "movie") {
      const data = await api.movieInfo(it.sourceId, it.id);
      if (get().detail?.kind === "loading") set({ detail: { kind: "movie", data } });
    } else {
      const data = await api.seriesInfo(it.sourceId, it.id);
      const ep = firstUnwatched(data);
      if (get().detail?.kind === "loading") set({ detail: { kind: "series", data, season: ep?.season ?? data.seasons[0]?.num ?? 1 } });
    }
  } catch (e) {
    set({ detail: null });
    toast(`${it.title}: ${friendly(e)}`);
  }
}

export const openItem = (it: VodItem) => openDetail(it);

export function closeDetail() {
  set({ detail: null });
}

export function setSeason(season: number) {
  const d = get().detail;
  if (d?.kind === "series") set({ detail: { ...d, season } });
}

async function reloadDetail() {
  const d = get().detail;
  try {
    if (d?.kind === "movie") set({ detail: { kind: "movie", data: await api.movieInfo(d.data.sourceId, d.data.id) } });
    else if (d?.kind === "series") set({ detail: { ...d, data: await api.seriesInfo(d.data.sourceId, d.data.id) } });
  } catch {
    return;
  }
}

let last = { pos: 0, dur: 0, saved: 0 };

const progressFor = (v: VodPlay, pos: number, dur: number) => ({
  sourceId: v.sourceId,
  kind: v.kind,
  id: v.id,
  pos,
  dur,
  title: v.kind === "episode" ? `${v.sub} · ${v.title}` : v.title,
  poster: v.poster,
  parent: v.parent,
  ext: v.ext,
});

async function save(pos: number, dur: number) {
  const v = get().player?.vod;
  if (!v || !dur || v.sourceId < 0) return;
  last.saved = Date.now();
  await api.saveProgress(progressFor(v, pos, dur)).catch(() => undefined);
}

export function onVodStats(st: PlayerStats) {
  const P = get().player;
  if (!P?.vod || P.ended) return;
  const pos = Number(st.props["time-pos"]);
  const dur = Number(st.props.duration);
  if (!Number.isFinite(pos) || !Number.isFinite(dur) || dur <= 0) return;
  last.pos = pos;
  last.dur = dur;
  if (pos > 5 && Date.now() - last.saved > SAVE_EVERY_MS) save(pos, dur);
}

export async function onVodEnded() {
  const P = get().player;
  if (!P?.vod) return;
  if (last.dur) await save(last.dur, last.dur);
  set({ player: { ...P, ended: true, ui: true }, playState: "idle" });
}

export async function beforeVodClose() {
  const P = get().player;
  if (!P?.vod) return;
  if (!P.ended && last.dur && last.pos > 5) await save(last.pos, last.dur);
}

/** After the daily catalogue download: refresh category counts and the list on screen, quietly. */
export async function afterVodSync(kind: VodKind) {
  const v = get().vod;
  if (v.kind !== kind || !v.cats.length) return;
  const cats = await api.vodCategories(kind).catch(() => null);
  if (!cats || get().vod.kind !== kind) return;
  patchVod({ cats });
  const c = get().vod.cat;
  if (!c || get().vod.loading) return;
  const r = await api.vodItems(c.sourceId, kind, c.id, get().vod.sort, false).catch(() => null);
  const cur = get().vod;
  if (r && cur.kind === kind && cur.cat?.id === c.id && cur.cat.sourceId === c.sourceId && r.items.length) patchVod({ items: r.items });
}

export async function afterVodClose() {
  await Promise.all([reloadDetail(), refreshContinue()]);
  const c = get().vod.cat;
  const v = get().vod;
  if (c && !v.loading) {
    const r = await api.vodItems(c.sourceId, v.kind, c.id, v.sort, false).catch(() => null);
    if (r && get().vod.cat?.id === c.id) patchVod({ items: r.items });
  }
}

async function openVodPlayer(v: VodPlay, start?: number) {
  const s = get();
  last = { pos: start ?? 0, dur: 0, saved: Date.now() };
  set({
    player: { mode: v.kind, channel: null, vod: v, ended: false, prog: null, list: false, lf: 0, menu: false, stats: false, zap: "", ui: true },
    prevPlaying: s.playing ?? s.prevPlaying,
    playing: null,
    playingCatchup: false,
    playState: "opening",
    playError: null,
    stats: null,
  });
  document.body.classList.add("player-open");
  await api.setFullscreen(true).catch(() => undefined);
  try {
    await api.playVod(v.sourceId, v.kind, v.id, v.ext, start);
  } catch (e) {
    set({ playState: "error", playError: friendly(e) });
    toast(friendly(e));
  }
}

const resumeAt = (r: { pos: number; watched: boolean } | null, fromStart: boolean) =>
  !fromStart && r && !r.watched && r.pos >= RESUME_MIN_S ? r.pos : undefined;

export function playMovie(d: MovieDetail, fromStart = false) {
  return openVodPlayer(
    {
      kind: "movie",
      sourceId: d.sourceId,
      id: d.id,
      ext: d.ext,
      title: d.title,
      sub: [d.year, d.genre?.split(",")[0]].filter(Boolean).join(" · "),
      poster: d.backdrop ?? d.poster,
      parent: null,
      next: null,
    },
    resumeAt(d.resume, fromStart),
  );
}

export const epCode = (e: Episode) => `S${e.season} E${e.num}`;

export function nextEpisode(d: SeriesDetail, e: Episode): Episode | null {
  const all = d.seasons.flatMap(s => s.episodes);
  const i = all.findIndex(x => x.id === e.id);
  return i >= 0 ? all[i + 1] ?? null : null;
}

let series: SeriesDetail | null = null;

export function playEpisode(d: SeriesDetail, e: Episode, fromStart = false) {
  series = d;
  return openVodPlayer(
    {
      kind: "episode",
      sourceId: d.sourceId,
      id: e.id,
      ext: e.ext,
      title: e.title,
      sub: `${d.title} · ${epCode(e)}`,
      poster: e.still ?? d.backdrop ?? d.poster,
      parent: d.id,
      next: nextEpisode(d, e),
    },
    resumeAt(e.resume, fromStart),
  );
}

export async function playNext() {
  const v = get().player?.vod;
  if (!v?.next || !series) return;
  await beforeVodClose();
  await playEpisode(series, v.next, true);
}

export async function toggleWatched(sourceId: number, kind: "movie" | "episode", id: number, watched: boolean, meta?: { title: string; dur: number; poster: string | null; parent: number | null; ext: string }) {
  if (watched && meta) {
    await api.saveProgress({ sourceId, kind, id, pos: meta.dur || 1, dur: meta.dur || 1, title: meta.title, poster: meta.poster, parent: meta.parent, ext: meta.ext });
  } else {
    await api.setWatched(sourceId, kind, id, watched);
  }
  await afterVodClose();
}
