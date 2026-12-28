import { DEFAULT_COUNTRIES } from "./countries";
import { useSyncExternalStore } from "react";
import type {
  AppInfo, Channel, Connections, ContinueItem, Episode, GroupRef, Groups, ImportProgress, MovieDetail, PlayerStats, Reminder, SeriesDetail,
  SourceInfo, UpdateInfo, VodCategory, VodItem, VodKind,
} from "./api";
import { applyLook, readDensity, readTheme, type Density, type ThemeId } from "./themes";
import { nowS } from "./util";

export interface NetPoint {
  t: number;
  down: number;
  bitrate: number;
  buf: number;
}

export interface Show {
  start: number;
  stop: number;
  title: string;
}

export type View = "live" | "movies" | "series" | "recordings" | "settings";

export interface VodPlay {
  kind: "movie" | "episode";
  sourceId: number;
  id: number;
  ext: string;
  title: string;
  sub: string;
  poster: string | null;
  parent: number | null;
  next: Episode | null;
}

export interface VodState {
  kind: VodKind;
  cats: VodCategory[];
  cat: { sourceId: number; id: number } | null;
  items: VodItem[];
  shown: number;
  sort: string;
  loading: boolean;
  updating: boolean;
  error: string | null;
  offline: boolean;
  cont: ContinueItem[];
}

export type Detail =
  | { kind: "movie"; data: MovieDetail }
  | { kind: "series"; data: SeriesDetail; season: number }
  | { kind: "loading"; title: string }
  | null;

export interface UpdateUI {
  state: "idle" | "checking" | "current" | "available" | "blocked" | "downloading" | "installing" | "error";
  info: UpdateInfo | null;
  got: number;
  total: number | null;
  error: string | null;
  checkedAt: number | null;
}

/** An update was found and is not installed yet: the sidebar dot and the status-bar pill show it. */
export const updatePending = (u: UpdateUI): boolean =>
  !!u.info && (u.state === "available" || u.state === "downloading" || u.state === "installing");

/** Download progress in percent, or null while the size is unknown. */
export const updatePercent = (u: UpdateUI): number | null =>
  u.total ? Math.min(100, Math.round((u.got / u.total) * 100)) : null;

export interface PlayerUI {
  mode: "live" | "catchup" | "movie" | "episode";
  channel: Channel | null;
  vod: VodPlay | null;
  ended: boolean;
  show: Show | null;
  list: boolean;
  lf: number;
  menu: boolean;
  stats: boolean;
  zap: string;
  ui: boolean;
}

export interface MenuItem {
  label: string;
  run: () => void | Promise<void>;
  danger?: boolean;
  disabled?: boolean;
}

export interface State {
  view: View;
  theme: ThemeId;
  density: Density;
  info: AppInfo | null;
  sources: SourceInfo[];
  importing: Record<number, ImportProgress>;
  groups: Groups | null;
  group: GroupRef;
  channels: Channel[];
  row: number;
  ft: number;
  progId: number | null;
  zone: "grid" | "groups";
  gfocus: number;
  playing: Channel | null;
  playingCatchup: boolean;
  catchupShow: Show | null;
  prevPlaying: Channel | null;
  playState: "idle" | "opening" | "playing" | "reconnecting" | "waiting" | "error";
  waitUntil: number | null;
  playError: string | null;
  playDetail: string | null;
  playStart: number | null;
  player: PlayerUI | null;
  pip: boolean;
  search: boolean;
  /** The keyboard shortcuts dialog (Settings › Keyboard shortcuts) is open. */
  shortcuts: boolean;
  /** Country buttons in Search, in order, and the one whose channels rank first. */
  searchCc: string[];
  prefCc: string;
  reminders: Reminder[];
  range: { from: number; to: number };
  epgVersion: number;
  epgGeneration: number;
  toast: { text: string; id: number } | null;
  stats: PlayerStats | null;
  statsAt: number | null;
  net: NetPoint[];
  now: number;
  cons: Connections | null;
  menu: { x: number; y: number; items: MenuItem[] } | null;
  activeRec: number | null;
  recPaused: boolean;
  recWarn: { id: number; channel: string; title: string; start: number; seconds: number; at: number } | null;
  vod: VodState;
  detail: Detail;
  volume: number;
  muted: boolean;
  volFlash: number;
  renaming: number | null;
  reorder: boolean;
  upd: UpdateUI;
  settingsAt: { id: string; smooth: boolean } | null;
}

let state: State = {
  view: "live",
  theme: readTheme(),
  density: readDensity(),
  info: null,
  sources: [],
  importing: {},
  groups: null,
  group: { kind: "favourites" },
  channels: [],
  row: 0,
  ft: nowS(),
  progId: null,
  zone: "grid",
  gfocus: 0,
  playing: null,
  playingCatchup: false,
  catchupShow: null,
  prevPlaying: null,
  playState: "idle",
  waitUntil: null,
  playError: null,
  playDetail: null,
  playStart: null,
  player: null,
  pip: false,
  search: false,
  shortcuts: false,
  searchCc: DEFAULT_COUNTRIES,
  prefCc: "FR",
  reminders: [],
  range: { from: 0, to: 0 },
  epgVersion: 0,
  epgGeneration: 0,
  toast: null,
  stats: null,
  statsAt: null,
  net: [],
  now: nowS(),
  cons: null,
  menu: null,
  recWarn: null,
  activeRec: null,
  recPaused: false,
  vod: { kind: "movie", cats: [], cat: null, items: [], shown: 0, sort: "", loading: false, updating: false, error: null, offline: false, cont: [] },
  detail: null,
  volume: 100,
  muted: false,
  volFlash: 0,
  renaming: null,
  reorder: false,
  upd: { state: "idle", info: null, got: 0, total: null, error: null, checkedAt: null },
  settingsAt: null,
};

applyLook(state.theme, state.density);

const subs = new Set<() => void>();

export const get = () => state;

export const set = (patch: Partial<State> | ((s: State) => Partial<State>)) => {
  const p = typeof patch === "function" ? patch(state) : patch;
  state = { ...state, ...p };
  subs.forEach(f => f());
};

export const subscribe = (f: () => void) => {
  subs.add(f);
  return () => {
    subs.delete(f);
  };
};

export function useStore<T>(sel: (s: State) => T): T {
  return useSyncExternalStore(subscribe, () => sel(state));
}

export const upcomingReminders = (s: State) => s.reminders.filter(r => r.start > s.now);

export const sameGroup = (a: GroupRef, b: GroupRef) =>
  a.kind === b.kind && (a.kind !== "group" || (b.kind === "group" && a.id === b.id));
