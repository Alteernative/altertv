import { invoke } from "@tauri-apps/api/core";
import { listen, type UnlistenFn } from "@tauri-apps/api/event";

export interface Channel {
  id: number;
  sourceId: number;
  key: string;
  num: number;
  name: string;
  dn: string;
  cc: string;
  q: string;
  ini: string;
  logo: string | null;
  epg: string | null;
  archiveDays: number;
  group: number | null;
  fav: boolean;
}

export interface Group {
  id: number;
  sourceId: number;
  extId: string;
  name: string;
  dn: string;
  original: string;
  cc: string;
  count: number;
  total: number;
  hidden: boolean;
}

export interface TreeChannel {
  groupId: number;
  key: string;
  num: number;
  dn: string;
  quality: string;
  hidden: boolean;
}

export interface Groups {
  library: { favourites: number; recent: number };
  groups: Group[];
}

export type GroupRef =
  | { kind: "favourites" }
  | { kind: "recent" }
  | { kind: "reminders" }
  | { kind: "group"; id: number };

export type Prog = [id: number, start: number, stop: number, title: string];

export interface ProgDetail {
  id: number;
  start: number;
  stop: number;
  title: string;
  descr: string;
}

export interface Reminder {
  sourceId: number;
  key: string;
  start: number;
  stop: number;
  title: string;
}

export type Hit =
  | { type: "channel"; channel: Channel; now: Prog | null }
  | { type: "group"; id: number; dn: string; cc: string; count: number }
  | { type: "programme"; channel: Channel; prog: Prog; alts: number };

export interface SearchSection {
  kind: "channels" | "groups" | "now" | "upcoming" | "catchup";
  total: number;
  fuzzy: boolean;
  more: boolean;
  items: Hit[];
}

export interface SearchResults {
  sections: SearchSection[];
  ms: number;
}

export interface SourceInfo {
  id: number;
  kind: "xtream" | "m3u";
  name: string;
  host: string;
  lastRefresh: number | null;
  lastEpg: number | null;
  lastVod: number | null;
  info: Record<string, unknown> | null;
  groups: number;
  channels: number;
  programmes: number;
  catchup: number;
  importing: boolean;
  paused: boolean;
  guideUntil: number | null;
  auto: { nextGuide: number | null; nextChannels: number | null; retryAt: number | null; error: string | null };
}

export interface NewSource {
  kind: "xtream" | "m3u";
  name: string;
  url: string;
  username?: string;
  password?: string;
  epgUrl?: string;
}

export interface AppInfo {
  version: string;
  devData: string | null;
  streamOverride: string | null;
  allowNetwork: boolean;
  clockOffset: number;
  playerReady: boolean;
  playerError: string | null;
}

export interface UpdateInfo {
  version: string;
  current: string;
  notes: string | null;
  date: number | null;
  needs: string | null;
}

export interface ImportProgress {
  sourceId: number;
  stage: "groups" | "channels" | "epg" | "index" | "vod" | "done";
  done: number;
  message: string;
  total: number | null;
  estimated: boolean;
  download: boolean;
}

export interface ImportDone {
  sourceId: number;
  ok: boolean;
  error?: string;
  auto?: boolean;
  retryAt?: number | null;
  summary?: { groups: number; channels: number; programmes: number; unsupported?: number; titles: number; seconds: number; warnings?: string[] };
}

export interface Track {
  id: number;
  type: "video" | "audio" | "sub";
  title?: string;
  lang?: string;
  codec?: string;
  selected?: boolean;
  "demux-channel-count"?: number;
  "demux-w"?: number;
  "demux-h"?: number;
  external?: boolean;
}

export interface Connections {
  active: number;
  max: number;
  thisDevice: boolean;
  recentOwn: boolean;
}

export interface TrackKey {
  kind: "movie" | "series";
  extId: string;
}

export interface TrackPref {
  audio: string | null;
  sub: string | null;
  subHint: string | null;
}

export interface PlayerStats {
  request: number | null;
  props: Record<string, string | number | boolean | Record<string, unknown> | Track[] | undefined> & {
    "track-list"?: Track[];
    "demuxer-cache-state"?: { "fw-bytes"?: number; "cache-duration"?: number; "total-bytes"?: number };
  };
}

export type VodKind = "movie" | "series";

export interface VodCategory {
  sourceId: number;
  id: number;
  name: string;
  dn: string;
  cc: string;
  items: number | null;
  fetched: number | null;
}

export interface VodItem {
  sourceId: number;
  kind: VodKind;
  id: number;
  title: string;
  year: number | null;
  quality: string;
  cc: string;
  poster: string | null;
  rating: number | null;
  added: number | null;
  ext: string | null;
  genre: string | null;
  progress: number | null;
  watched: boolean;
}

export interface VodItems {
  items: VodItem[];
  fetched: number | null;
  error: string | null;
  offline: boolean;
  stale: boolean;
}

export interface Tech {
  vcodec?: string;
  profile?: string;
  width?: number;
  height?: number;
  hdr?: string;
  stereo?: string;
  acodec?: string;
  channels?: string;
  alang?: string;
  kbps?: number;
}

export interface Resume {
  pos: number;
  dur: number;
  watched: boolean;
}

export interface MovieDetail {
  sourceId: number;
  id: number;
  title: string;
  year: number | null;
  quality: string;
  cc: string;
  poster: string | null;
  backdrop: string | null;
  plot: string | null;
  genre: string | null;
  cast: string | null;
  director: string | null;
  country: string | null;
  rating: number | null;
  duration: number | null;
  trailer: string | null;
  ext: string;
  tech: Tech | null;
  resume: Resume | null;
  note: string | null;
}

export interface Episode {
  id: number;
  season: number;
  num: number;
  title: string;
  plot: string | null;
  duration: number | null;
  still: string | null;
  aired: string | null;
  ext: string;
  tech: Tech | null;
  resume: Resume | null;
}

export interface Season {
  num: number;
  name: string;
  cover: string | null;
  episodes: Episode[];
}

export interface SeriesDetail {
  sourceId: number;
  id: number;
  title: string;
  year: number | null;
  quality: string;
  cc: string;
  poster: string | null;
  backdrop: string | null;
  plot: string | null;
  genre: string | null;
  cast: string | null;
  director: string | null;
  rating: number | null;
  trailer: string | null;
  seasons: Season[];
}

export interface ContinueItem {
  sourceId: number;
  kind: "movie" | "episode";
  id: number;
  title: string;
  poster: string | null;
  parent: number | null;
  ext: string | null;
  pos: number;
  dur: number;
  updated: number;
}

export interface ProgressIn {
  sourceId: number;
  kind: "movie" | "episode";
  id: number;
  pos: number;
  dur: number;
  title: string;
  poster: string | null;
  parent: number | null;
  ext: string | null;
}

export const epgKey = (c: { sourceId: number; epg: string | null }) => `${c.sourceId}|${c.epg}`;

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  checkUpdate: () => invoke<UpdateInfo | null>("check_update"),
  installUpdate: () => invoke<void>("install_update"),
  listSources: () => invoke<SourceInfo[]>("list_sources"),
  addSource: (src: NewSource) => invoke<number>("add_source", { src }),
  getSourceForEdit: (id: number) => invoke<NewSource>("get_source_for_edit", { id }),
  updateSource: (id: number, src: NewSource) => invoke<void>("update_source", { id, src }),
  deleteSource: (id: number) => invoke<void>("delete_source", { id }),
  refreshSource: (id: number, epg: boolean) => invoke<void>("refresh_source", { id, epg }),
  updateNow: (id: number) => invoke<void>("update_now", { id }),
  pauseRefresh: (id: number) => invoke<void>("pause_refresh", { id }),
  resumeRefresh: (id: number) => invoke<void>("resume_refresh", { id }),
  groups: () => invoke<Groups>("get_groups"),
  setGroupsHidden: (sourceId: number, extIds: string[], hidden: boolean) =>
    invoke<number>("set_groups_hidden", { sourceId, extIds, hidden }),
  renameGroup: (sourceId: number, extId: string, name: string | null) => invoke<void>("rename_group", { sourceId, extId, name }),
  setGroupOrder: (sourceId: number, extIds: string[]) => invoke<void>("set_group_order", { sourceId, extIds }),
  resetGroups: (sourceId: number) => invoke<number>("reset_groups", { sourceId }),
  setChannelOrder: (sourceId: number, groupExt: string, extKeys: string[]) => invoke<void>("set_channel_order", { sourceId, groupExt, extKeys }),
  resetChannelOrder: (sourceId: number, groupExt: string) => invoke<number>("reset_channel_order", { sourceId, groupExt }),
  groupTreeChannels: (groupId: number) => invoke<TreeChannel[]>("group_tree_channels", { groupId }),
  groupTreeSearch: (sourceId: number, query: string) => invoke<TreeChannel[]>("group_tree_search", { sourceId, query }),
  setChannelsHidden: (sourceId: number, groupExt: string, extKeys: string[], hidden: boolean) =>
    invoke<void>("set_channels_hidden", { sourceId, groupExt, extKeys, hidden }),
  showGroupChannels: (sourceId: number, groupExt: string) => invoke<number>("show_group_channels", { sourceId, groupExt }),
  channels: (group: GroupRef) => invoke<Channel[]>("get_channels", { group }),
  channelByKey: (sourceId: number, key: string) => invoke<Channel | null>("channel_by_key", { sourceId, key }),
  channelByNum: (num: number) => invoke<Channel | null>("channel_by_num", { num }),
  epg: (keys: { sourceId: number; epg: string }[], from: number, to: number) =>
    invoke<Record<string, Prog[]>>("get_epg", { keys, from, to }),
  programme: (id: number) => invoke<ProgDetail | null>("get_programme", { id }),
  epgRange: () => invoke<{ from: number; to: number }>("epg_range"),
  search: (q: string, cc: string, now: number) => invoke<SearchResults>("search", { q, cc, now }),
  toggleFavourite: (sourceId: number, key: string) => invoke<boolean>("toggle_favourite", { sourceId, key }),
  reminders: (now: number) => invoke<Reminder[]>("list_reminders", { now }),
  clearReminders: (channel?: { sourceId: number; key: string }) =>
    invoke<number>("clear_reminders", { sourceId: channel?.sourceId ?? null, key: channel?.key ?? null }),
  toggleReminder: (reminder: Reminder) => invoke<boolean>("toggle_reminder", { reminder }),
  getSetting: (key: string) => invoke<string | null>("get_setting", { key }),
  setSetting: (key: string, value: string) => invoke<void>("set_setting", { key, value }),
  scheduleRecording: (channelId: number, title: string, start: number, stop: number) =>
    invoke<number>("schedule_recording", { channelId, title, start, stop }),
  listRecordings: () => invoke<RecordingItem[]>("list_recordings"),
  recordNow: (title: string, start: number, stop: number) => invoke<number>("record_now", { title, start, stop }),
  stopRecording: () => invoke<void>("stop_recording"),
  pauseRecording: () => invoke<void>("pause_recording"),
  resumeRecording: () => invoke<void>("resume_recording"),
  recordingState: () => invoke<{ id: number | null; paused: boolean }>("recording_state"),
  playRecording: (id: number, request: number) => invoke<void>("play_recording", { id, request }),
  showRecordingInFolder: (id: number) => invoke<void>("show_recording_in_folder", { id }),
  cancelRecording: (id: number) => invoke<void>("cancel_recording", { id }),
  deleteRecording: (id: number, removeFile: boolean) => invoke<void>("delete_recording", { id, removeFile }),
  playChannel: (id: number, request: number) => invoke<void>("play_channel", { id, request }),
  playCatchup: (id: number, start: number, stop: number, request: number, offset?: number) =>
    invoke<void>("play_catchup", { id, start, stop, offset, request }),
  vodCategories: (kind: VodKind) => invoke<VodCategory[]>("vod_categories", { kind }),
  vodItems: (sourceId: number, kind: VodKind, cat: number, sort: string, refresh: boolean) =>
    invoke<VodItems>("vod_items", { sourceId, kind, cat, sort, refresh }),
  movieInfo: (sourceId: number, id: number, refresh = false) => invoke<MovieDetail>("movie_info", { sourceId, id, refresh }),
  seriesInfo: (sourceId: number, id: number, refresh = false) => invoke<SeriesDetail>("series_info", { sourceId, id, refresh }),
  playVod: (sourceId: number, kind: "movie" | "episode", id: number, ext: string, request: number, start?: number, tracks?: TrackKey | null) =>
    invoke<void>("play_vod", { sourceId, kind, id, ext, start: start ?? null, tracks: tracks ?? null, request }),
  getTrackPref: (sourceId: number, key: TrackKey) => invoke<TrackPref | null>("get_track_pref", { sourceId, key }),
  saveTrackPref: (sourceId: number, key: TrackKey, which: "audio" | "sub", lang: string | null, hint: string | null) =>
    invoke<void>("save_track_pref", { sourceId, key, which, lang, hint }),
  countTrackPrefs: () => invoke<number>("count_track_prefs"),
  accountConnections: (sourceId: number, fresh = false) => invoke<Connections | null>("account_connections", { sourceId, fresh }),
  currentConnections: (fresh = false) => invoke<Connections | null>("current_connections", { fresh }),
  explainStreamFailure: (sourceId: number) => invoke<string | null>("explain_stream_failure", { sourceId }),
  resetTrackPrefs: () => invoke<number>("reset_track_prefs"),
  saveProgress: (p: ProgressIn) => invoke<void>("save_progress", { p }),
  setWatched: (sourceId: number, kind: "movie" | "episode", id: number, watched: boolean) =>
    invoke<void>("set_watched", { sourceId, kind, id, watched }),
  continueWatching: (kind: VodKind) => invoke<ContinueItem[]>("continue_watching", { kind }),
  searchVod: (q: string) => invoke<VodItem[]>("search_vod", { q }),
  stop: () => invoke<void>("player_stop"),
  command: (...args: string[]) => invoke<void>("player_command", { args }),
  set: (name: string, value: string) => invoke<void>("player_set", { name, value }),
  get: (name: string) => invoke<string | null>("player_get", { name }),
  videoRect: (x: number, y: number, w: number, h: number, cw: number, ch: number) =>
    invoke<void>("video_rect", { x, y, w, h, cw, ch }),
  setFullscreen: (on: boolean) => invoke<void>("set_fullscreen", { on }),
  setPip: (on: boolean) => invoke<boolean>("set_pip", { on }),
  setTrayRecording: (on: boolean) => invoke<void>("set_tray_recording", { on }),
};

export interface RecordingItem {
  id: number;
  sourceId: number;
  channel: string;
  title: string;
  start: number;
  stop: number;
  status: "scheduled" | "queued" | "recording" | "paused" | "done" | "cancelled" | "failed";
  parts: number;
  file: string | null;
  error: string | null;
  catchup: boolean;
  ended: number | null;
  size: number | null;
  folder: string | null;
}

export interface RecordingWarning {
  id: number;
  channel: string;
  title: string;
  start: number;
  seconds: number;
}

export interface RecordingStarted {
  id: number;
  sourceId: number;
  key: string;
  catchup: boolean;
  title: string;
  channel: string;
  start: number;
  stop: number;
}

export interface PlayerEvent {
  request: number | null;
  name: string;
}

export interface PlayerEnded {
  request: number | null;
  reason: number;
  error: number;
  detail: string | null;
}

export interface PlayerReconnecting {
  request: number | null;
  attempt: number;
  max: number;
  wait: number;
  detail: string | null;
}

export const on = {
  recordingStreamClosed: (f: (request: number | null) => void): Promise<UnlistenFn> => listen<number | null>("recording-stream-closed", e => f(e.payload)),
  appHidden: (f: (kept: boolean) => void): Promise<UnlistenFn> => listen<boolean>("app-hidden", e => f(e.payload)),
  updateProgress: (f: (p: { downloaded: number; total: number | null }) => void): Promise<UnlistenFn> =>
    listen<{ downloaded: number; total: number | null }>("update-progress", e => f(e.payload)),
  updateInstalling: (f: () => void): Promise<UnlistenFn> => listen("update-installing", () => f()),
  recordingWarning: (f: (p: RecordingWarning) => void): Promise<UnlistenFn> =>
    listen<RecordingWarning>("recording-warning", e => f(e.payload)),
  recordingStarted: (f: (p: RecordingStarted) => void): Promise<UnlistenFn> =>
    listen<RecordingStarted>("recording-started", e => f(e.payload)),
  recordingChanged: (f: (id: number) => void): Promise<UnlistenFn> => listen<number>("recording-changed", e => f(e.payload)),
  recordingSize: (f: (p: { id: number; size: number }) => void): Promise<UnlistenFn> =>
    listen<{ id: number; size: number }>("recording-size", e => f(e.payload)),
  importProgress: (f: (p: ImportProgress) => void): Promise<UnlistenFn> => listen<ImportProgress>("import-progress", e => f(e.payload)),
  importDone: (f: (p: ImportDone) => void): Promise<UnlistenFn> => listen<ImportDone>("import-done", e => f(e.payload)),
  sourcesChanged: (f: () => void): Promise<UnlistenFn> => listen<number>("sources-changed", () => f()),
  playerEvent: (f: (e: PlayerEvent) => void): Promise<UnlistenFn> => listen<PlayerEvent>("player-event", e => f(e.payload)),
  pipChanged: (f: (on: boolean) => void): Promise<UnlistenFn> => listen<boolean>("pip-changed", e => f(e.payload)),
  vodSynced: (f: (d: { sourceId: number; kind: VodKind; ok: boolean }) => void): Promise<UnlistenFn> =>
    listen<{ sourceId: number; kind: VodKind; ok: boolean }>("vod-synced", e => f(e.payload)),
  playerEnded: (f: (p: PlayerEnded) => void): Promise<UnlistenFn> => listen<PlayerEnded>("player-ended", e => f(e.payload)),
  playerReconnecting: (f: (p: PlayerReconnecting) => void): Promise<UnlistenFn> =>
    listen<PlayerReconnecting>("player-reconnecting", e => f(e.payload)),
  playerStats: (f: (s: PlayerStats) => void): Promise<UnlistenFn> => listen<PlayerStats>("player-stats", e => f(e.payload)),
};
