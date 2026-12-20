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
  name: string;
  dn: string;
  cc: string;
  count: number;
}

export interface Groups {
  library: { favourites: number; recent: number; reminders: number };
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
  info: Record<string, unknown> | null;
  groups: number;
  channels: number;
  programmes: number;
  catchup: number;
  importing: boolean;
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
  devData: string | null;
  streamOverride: string | null;
  allowNetwork: boolean;
  playerReady: boolean;
  playerError: string | null;
}

export interface ImportProgress {
  sourceId: number;
  stage: "groups" | "channels" | "epg" | "index" | "done";
  done: number;
  message: string;
}

export interface ImportDone {
  sourceId: number;
  ok: boolean;
  error?: string;
  summary?: { groups: number; channels: number; programmes: number; seconds: number };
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

export interface PlayerStats {
  props: Record<string, string | number | boolean | Record<string, unknown> | Track[] | undefined> & {
    "track-list"?: Track[];
    "demuxer-cache-state"?: { "fw-bytes"?: number; "cache-duration"?: number; "total-bytes"?: number };
  };
}

export const epgKey = (c: { sourceId: number; epg: string | null }) => `${c.sourceId}|${c.epg}`;

export const api = {
  appInfo: () => invoke<AppInfo>("app_info"),
  listSources: () => invoke<SourceInfo[]>("list_sources"),
  addSource: (src: NewSource) => invoke<number>("add_source", { src }),
  deleteSource: (id: number) => invoke<void>("delete_source", { id }),
  refreshSource: (id: number, epg: boolean) => invoke<void>("refresh_source", { id, epg }),
  groups: (now: number) => invoke<Groups>("get_groups", { now }),
  channels: (group: GroupRef) => invoke<Channel[]>("get_channels", { group }),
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
  playChannel: (id: number) => invoke<void>("play_channel", { id }),
  playCatchup: (id: number, start: number, stop: number, offset?: number) =>
    invoke<void>("play_catchup", { id, start, stop, offset }),
  stop: () => invoke<void>("player_stop"),
  command: (...args: string[]) => invoke<void>("player_command", { args }),
  set: (name: string, value: string) => invoke<void>("player_set", { name, value }),
  get: (name: string) => invoke<string | null>("player_get", { name }),
  videoRect: (x: number, y: number, w: number, h: number, cw: number, ch: number) =>
    invoke<void>("video_rect", { x, y, w, h, cw, ch }),
  setFullscreen: (on: boolean) => invoke<void>("set_fullscreen", { on }),
};

export const on = {
  importProgress: (f: (p: ImportProgress) => void): Promise<UnlistenFn> => listen<ImportProgress>("import-progress", e => f(e.payload)),
  importDone: (f: (p: ImportDone) => void): Promise<UnlistenFn> => listen<ImportDone>("import-done", e => f(e.payload)),
  playerEvent: (f: (name: string) => void): Promise<UnlistenFn> => listen<string>("player-event", e => f(e.payload)),
  playerEnded: (f: (p: { reason: number; error: number }) => void): Promise<UnlistenFn> =>
    listen<{ reason: number; error: number }>("player-ended", e => f(e.payload)),
  playerStats: (f: (s: PlayerStats) => void): Promise<UnlistenFn> => listen<PlayerStats>("player-stats", e => f(e.payload)),
};
