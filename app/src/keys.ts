import { api, type Channel, type GroupRef, type Prog } from "./api";
import {
  closePlayer, cycleTheme, hasReminder, NO_PROG, openCatchup, openLive, patchPlayer, rowProgs, selectGroup,
  selected, setTheme, setView, toast, toggleFavourite, toggleReminder, tune, windowRange, zapSoon, zapTo,
} from "./actions";
import { requestScrollToSelection } from "./scroll";
import { catchupOk } from "./epg";
import { get, sameGroup, set } from "./store";
import { THEMES } from "./themes";
import { errText, mins } from "./util";

export type Status =
  | { k: "live"; pct: number; left: number }
  | { k: "catch" }
  | { k: "past" }
  | { k: "soon"; in: number }
  | { k: "none" };

export function statusOf(c: Channel, p: Prog | undefined, now: number): Status {
  if (!p || p[0] === NO_PROG) return { k: "none" };
  if (p[1] <= now && now < p[2]) return { k: "live", pct: (now - p[1]) / (p[2] - p[1]), left: mins(p[2] - now) };
  if (p[2] <= now) return catchupOk(c, p, now) ? { k: "catch" } : { k: "past" };
  return { k: "soon", in: mins(p[1] - now) };
}

export async function activate() {
  const { c, p } = selected();
  if (!c) return;
  const s = get();
  const st = statusOf(c, p, s.now);
  if (st.k === "catch" && p) return openCatchup(c, p);
  if (st.k === "soon" && p) return toggleReminder(c, p);
  if ((s.playing?.id === c.id && !s.playingCatchup && s.playState !== "error") || s.view === "guide") return openLive(c);
  await tune(c);
}

export function groupItems(): GroupRef[] {
  const g = get().groups;
  return [
    { kind: "favourites" },
    { kind: "recent" },
    { kind: "reminders" },
    ...(g?.groups ?? []).map(x => ({ kind: "group" as const, id: x.id })),
  ];
}

function select(row: number, p: Prog | undefined, ft?: number) {
  requestScrollToSelection();
  set({ row, progId: p ? p[0] : null, ft: ft ?? get().ft, zone: "grid" });
}

function pickRow(row: number) {
  requestScrollToSelection();
  set({ row, progId: null, zone: "grid" });
}

let zapBuf = "";
let zapTimer = 0;
let uiTimer = 0;

export function pokePlayerUI() {
  const p = get().player;
  if (!p) return;
  if (!p.ui) patchPlayer({ ui: true });
  clearTimeout(uiTimer);
  uiTimer = window.setTimeout(() => {
    const q = get().player;
    if (q && !q.list && !q.menu) patchPlayer({ ui: false });
  }, 4000);
}

function playerKey(e: KeyboardEvent) {
  const s = get();
  const P = s.player!;
  pokePlayerUI();
  const list = P.mode === "live" ? s.channels : [];
  const cur = list.findIndex(c => c.id === P.channel.id);
  if (P.list) {
    e.preventDefault();
    if (e.key === "ArrowDown") patchPlayer({ lf: Math.min(list.length - 1, P.lf + 1) });
    else if (e.key === "ArrowUp") patchPlayer({ lf: Math.max(0, P.lf - 1) });
    else if (e.key === "PageDown") patchPlayer({ lf: Math.min(list.length - 1, P.lf + 10) });
    else if (e.key === "PageUp") patchPlayer({ lf: Math.max(0, P.lf - 10) });
    else if (e.key === "Enter") {
      patchPlayer({ list: false });
      if (list[P.lf]) zapTo(list[P.lf]);
    } else if (["Escape", "ArrowRight", "ArrowLeft", "Backspace"].includes(e.key)) patchPlayer({ list: false });
    return;
  }
  if (/^\d$/.test(e.key) && P.mode === "live") {
    zapBuf += e.key;
    patchPlayer({ zap: zapBuf });
    clearTimeout(zapTimer);
    zapTimer = window.setTimeout(async () => {
      const n = zapBuf;
      zapBuf = "";
      patchPlayer({ zap: "" });
      const c = await api.channelByNum(Number(n)).catch(() => null);
      if (c) zapTo(c);
      else toast(`No channel ${n}`);
    }, 1200);
    return;
  }
  const nav = ["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight", "Backspace", " "];
  if (nav.includes(e.key)) e.preventDefault();
  switch (e.key) {
    case "Escape":
      if (P.menu || P.stats) patchPlayer({ menu: false, stats: false });
      else closePlayer();
      break;
    case "ArrowUp":
      if (list.length && P.mode === "live") zapSoon(list[(cur - 1 + list.length) % list.length]);
      break;
    case "ArrowDown":
      if (list.length && P.mode === "live") zapSoon(list[(cur + 1) % list.length]);
      break;
    case "ArrowLeft":
      if (P.mode === "live" && list.length) patchPlayer({ list: true, lf: Math.max(0, cur) });
      else api.command("seek", "-30").catch(() => undefined);
      break;
    case "ArrowRight":
      if (P.mode !== "live") api.command("seek", "30").catch(() => undefined);
      break;
    case " ":
      if (P.mode !== "live") api.command("cycle", "pause").catch(() => undefined);
      break;
    case "Backspace":
      if (s.prevPlaying && P.mode === "live") zapTo(s.prevPlaying);
      break;
    case "m": case "M": case "ContextMenu":
      patchPlayer({ menu: !P.menu });
      break;
    case "i": case "I":
      patchPlayer({ stats: !P.stats, menu: false });
      break;
    case "Enter":
      if (P.mode === "live" && list.length) patchPlayer({ list: true, lf: Math.max(0, cur) });
      break;
  }
}

function gridKey(e: KeyboardEvent) {
  const s = get();
  const k = e.key;
  if (s.zone === "groups") {
    const items = groupItems();
    if (k === "ArrowDown" || k === "ArrowUp") {
      e.preventDefault();
      const gf = Math.max(0, Math.min(items.length - 1, s.gfocus + (k === "ArrowDown" ? 1 : -1)));
      set({ gfocus: gf });
      selectGroup(items[gf]).then(() => set({ zone: "groups" }));
    } else if (k === "ArrowRight" || k === "Enter") {
      e.preventDefault();
      set({ zone: "grid" });
    }
    return;
  }
  const toGroups = () => set({ zone: "groups", gfocus: Math.max(0, groupItems().findIndex(g => sameGroup(g, s.group))) });
  if (!s.channels.length) {
    if (k === "ArrowLeft") toGroups();
    return;
  }
  const { c, p } = selected();
  const ps = c ? rowProgs(c) : [];
  const i = p ? ps.indexOf(p) : -1;
  const { W0 } = windowRange();
  switch (k) {
    case "ArrowRight":
      e.preventDefault();
      if (i < ps.length - 1) select(s.row, ps[i + 1], ps[i + 1][1] + 1);
      break;
    case "ArrowLeft":
      e.preventDefault();
      if (i > 0 && ps[i - 1][2] > W0 + 1) select(s.row, ps[i - 1], Math.max(ps[i - 1][1], W0) + 1);
      else toGroups();
      break;
    case "ArrowDown":
      e.preventDefault();
      if (s.row < s.channels.length - 1) pickRow(s.row + 1);
      break;
    case "ArrowUp":
      e.preventDefault();
      if (s.row > 0) pickRow(s.row - 1);
      break;
    case "PageDown":
      e.preventDefault();
      pickRow(Math.min(s.channels.length - 1, s.row + 8));
      break;
    case "PageUp":
      e.preventDefault();
      pickRow(Math.max(0, s.row - 8));
      break;
    case "Home":
      e.preventDefault();
      requestScrollToSelection();
      set({ ft: s.now, progId: null });
      break;
    case "Enter":
      e.preventDefault();
      activate().catch(err => toast(errText(err)));
      break;
    case "f": case "F":
      if (c) toggleFavourite(c);
      break;
    case "r": case "R":
      if (c && p && p[0] !== NO_PROG && p[1] > s.now) toggleReminder(c, p);
      else if (c && p && hasReminder(c, p)) toggleReminder(c, p);
      break;
    case "Backspace":
      if (s.prevPlaying) tune(s.prevPlaying);
      break;
  }
}

export function onKeyDown(e: KeyboardEvent) {
  const s = get();
  if (s.menu) {
    if (e.key === "Escape") set({ menu: null });
    return;
  }
  if (s.search) return;
  if (s.player) return playerKey(e);
  const tag = (e.target as HTMLElement)?.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
  const k = e.key;
  if (k === "/" || (k.toLowerCase() === "k" && e.ctrlKey)) {
    e.preventDefault();
    set({ search: true });
    return;
  }
  if (s.themePop && /^[1-4]$/.test(k)) {
    setTheme(THEMES[Number(k) - 1].id);
    return;
  }
  if (k === "Escape" && s.themePop) {
    set({ themePop: false });
    return;
  }
  if ((k === "t" || k === "T") && !e.ctrlKey && !e.altKey) {
    cycleTheme();
    return;
  }
  if (!e.ctrlKey && !e.altKey) {
    const views: Record<string, "live" | "guide" | "settings"> = { l: "live", g: "guide", ",": "settings" };
    const v = views[k.toLowerCase()];
    if (v) {
      if (v !== s.view) setView(v);
      return;
    }
  }
  if (s.view === "live" || s.view === "guide") gridKey(e);
}
