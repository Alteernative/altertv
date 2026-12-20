import { useSyncExternalStore } from "react";
import type { AppInfo, Channel, GroupRef, Groups, ImportProgress, PlayerStats, Prog, Reminder, SourceInfo } from "./api";
import { applyLook, readDensity, readTheme, type Density, type ThemeId } from "./themes";
import { nowS } from "./util";

export type View = "live" | "guide" | "settings";

export interface PlayerUI {
  mode: "live" | "catchup";
  channel: Channel;
  prog: Prog | null;
  list: boolean;
  lf: number;
  menu: boolean;
  stats: boolean;
  zap: string;
  ui: boolean;
}

export interface MenuItem {
  label: string;
  run: () => void;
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
  prevPlaying: Channel | null;
  playState: "idle" | "opening" | "playing" | "error";
  playError: string | null;
  player: PlayerUI | null;
  search: boolean;
  reminders: Reminder[];
  range: { from: number; to: number };
  epgVersion: number;
  toast: { text: string; id: number } | null;
  stats: PlayerStats | null;
  now: number;
  themePop: boolean;
  menu: { x: number; y: number; items: MenuItem[] } | null;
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
  prevPlaying: null,
  playState: "idle",
  playError: null,
  player: null,
  search: false,
  reminders: [],
  range: { from: 0, to: 0 },
  epgVersion: 0,
  toast: null,
  stats: null,
  now: nowS(),
  themePop: false,
  menu: null,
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

export const sameGroup = (a: GroupRef, b: GroupRef) =>
  a.kind === b.kind && (a.kind !== "group" || (b.kind === "group" && a.id === b.id));
