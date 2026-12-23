import { api, type Channel, type GroupRef, type Prog } from "./api";
import {
  closePlayer, cycleTheme, isPlayingCatchup, previewCatchup, stopPlayback, toggleMute, togglePip, toggleRecord, togglePauseRecording, volumeStep, hasReminder, NO_PROG, openCatchup, openLive, patchPlayer, rowProgs, selectGroup,
  selected, setView, toast, toggleFavourite, toggleReminder, tune, windowRange, zapSoon, zapTo,
} from "./actions";
import { requestScrollToSelection, scrollToNow } from "./scroll";
import { toggleSidebar } from "./sidebar";
import { catchupOk } from "./epg";
import { get, sameGroup, set } from "./store";
import { errText, IS_MAC, mins } from "./util";
import { closeDetail, playNext } from "./vod";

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
  if (st.k === "catch" && p) return s.view === "live" && !isPlayingCatchup(c, p) ? previewCatchup(c, p) : openCatchup(c, p);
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
    ...(g?.groups ?? []).filter(x => !x.hidden).map(x => ({ kind: "group" as const, id: x.id })),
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
  const cur = list.findIndex(c => c.id === P.channel?.id);
  if (P.list) {
    const nav = ["ArrowDown", "ArrowUp", "PageDown", "PageUp", "Enter", "Escape", "ArrowRight", "ArrowLeft", "Backspace"];
    if (nav.includes(e.key)) {
      e.preventDefault();
      if (e.key === "ArrowDown") patchPlayer({ lf: Math.min(list.length - 1, P.lf + 1) });
      else if (e.key === "ArrowUp") patchPlayer({ lf: Math.max(0, P.lf - 1) });
      else if (e.key === "PageDown") patchPlayer({ lf: Math.min(list.length - 1, P.lf + 10) });
      else if (e.key === "PageUp") patchPlayer({ lf: Math.max(0, P.lf - 10) });
      else if (e.key === "Enter") {
        patchPlayer({ list: false });
        if (list[P.lf]) zapTo(list[P.lf]);
      } else patchPlayer({ list: false });
      return;
    }
    patchPlayer({ list: false });
  }
  if (P.ended) {
    if (e.key === "Enter" && P.vod?.next) {
      e.preventDefault();
      playNext();
    } else if (e.key === "Escape" || e.key === "Backspace") closePlayer();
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
      else api.command("seek", P.vod ? "-10" : "-30").catch(() => undefined);
      break;
    case "n": case "N":
      if (P.vod?.next) playNext();
      break;
    case "ArrowRight":
      if (P.mode !== "live") api.command("seek", "30").catch(() => undefined);
      break;
    case " ":
      if (P.mode !== "live") api.command("cycle", "pause").catch(() => undefined);
      break;
    case "Backspace":
      if (P.vod) closePlayer();
      else if (s.prevPlaying && P.mode === "live") zapTo(s.prevPlaying);
      break;
    case "m": case "M":
      toggleMute();
      break;
    case "l": case "L":
      if (P.mode === "catchup" && P.channel) openLive(P.channel);
      break;
    case "r": case "R":
      toggleRecord();
      break;
    case "p": case "P":
      if (s.activeRec != null) togglePauseRecording();
      break;
    case "+": case "=":
      volumeStep(1);
      break;
    case "-": case "_":
      volumeStep(-1);
      break;
    case "a": case "A": case "c": case "C": case "ContextMenu":
      patchPlayer({ menu: !P.menu });
      break;
    case "i": case "I":
      patchPlayer({ stats: !P.stats, menu: false });
      break;
    case "w": case "W":
      if (IS_MAC) togglePip();
      break;
    case "Enter":
      if (P.mode === "live" && list.length) patchPlayer({ list: true, lf: Math.max(0, cur) });
      break;
  }
}

function gridKey(e: KeyboardEvent) {
  const s = get();
  const k = e.key;
  if ((k === "n" || k === "N" || k === "Home") && !e.ctrlKey && !e.altKey && !e.metaKey) {
    e.preventDefault();
    scrollToNow();
    return;
  }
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

function focusables(sel: string) {
  return [...document.querySelectorAll<HTMLElement>(sel)].filter(el => el.offsetParent !== null);
}

function columns(items: HTMLElement[]) {
  if (items.length < 2) return 1;
  const top = items[0].getBoundingClientRect().top;
  const n = items.findIndex(el => el.getBoundingClientRect().top > top + 4);
  return n < 0 ? items.length : n;
}

function moveIn(items: HTMLElement[], i: number, step: number) {
  const n = Math.max(0, Math.min(items.length - 1, i + step));
  items[n]?.focus();
  items[n]?.scrollIntoView({ block: "nearest" });
  return n !== i;
}

function detailKey(e: KeyboardEvent) {
  const k = e.key;
  if (k === "Escape" || k === "Backspace") {
    e.preventDefault();
    closeDetail();
    document.querySelector<HTMLElement>(".poster:focus, .poster")?.focus({ preventScroll: true });
    return;
  }
  if (!["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(k)) return;
  e.preventDefault();
  const items = focusables(".detail .btns .btn, .detail .seasons .chip, .detail .ep");
  const i = items.indexOf(document.activeElement as HTMLElement);
  if (i < 0) return items[0]?.focus();
  const cur = items[i];
  const sameRow = (a: HTMLElement) => a.parentElement === cur.parentElement && !a.classList.contains("ep");
  if (k === "ArrowRight" || k === "ArrowLeft") {
    if (!cur.classList.contains("ep")) {
      const row = items.filter(sameRow);
      moveIn(row, row.indexOf(cur), k === "ArrowRight" ? 1 : -1);
      if (cur.parentElement?.classList.contains("seasons")) (document.activeElement as HTMLElement)?.click();
    }
    return;
  }
  const down = k === "ArrowDown";
  let j = i;
  do j += down ? 1 : -1;
  while (j >= 0 && j < items.length && !cur.classList.contains("ep") && items[j].parentElement === cur.parentElement);
  if (j >= 0 && j < items.length) {
    const target = items[j].parentElement?.classList.contains("seasons") ? items.find(x => x.classList.contains("chip") && x.classList.contains("on")) ?? items[j] : items[j];
    target.focus();
    target.scrollIntoView({ block: "nearest" });
  }
}

function vodKey(e: KeyboardEvent) {
  const k = e.key;
  if (!["ArrowUp", "ArrowDown", "ArrowLeft", "ArrowRight"].includes(k)) return;
  e.preventDefault();
  const active = document.activeElement as HTMLElement | null;
  const cats = focusables(".vod-cats .grp");
  const ci = cats.indexOf(active!);
  if (ci >= 0) {
    if (k === "ArrowDown" || k === "ArrowUp") moveIn(cats, ci, k === "ArrowDown" ? 1 : -1);
    else if (k === "ArrowRight") {
      if (!active!.classList.contains("on")) active!.click();
      else focusables(".vod-grid [data-vod]")[0]?.focus();
    }
    return;
  }
  const cont = focusables(".vod-grid .cwc");
  const posters = focusables(".vod-grid .poster");
  const ki = cont.indexOf(active!);
  const pi = posters.indexOf(active!);
  if (ki >= 0) {
    if (k === "ArrowRight") moveIn(cont, ki, 1);
    else if (k === "ArrowLeft") (ki === 0 ? cats.find(x => x.classList.contains("on")) : cont[ki - 1])?.focus();
    else if (k === "ArrowDown") posters[0]?.focus();
    return;
  }
  if (pi >= 0) {
    const cols = columns(posters);
    if (k === "ArrowRight") moveIn(posters, pi, 1);
    else if (k === "ArrowLeft") {
      if (pi % cols === 0) cats.find(x => x.classList.contains("on"))?.focus();
      else moveIn(posters, pi, -1);
    } else if (k === "ArrowDown") moveIn(posters, pi, cols);
    else if (k === "ArrowUp") {
      if (pi < cols) (cont[0] ?? posters[0])?.focus();
      else moveIn(posters, pi, -cols);
    }
    return;
  }
  (posters[0] ?? cont[0] ?? cats.find(x => x.classList.contains("on")) ?? cats[0])?.focus();
}

export function onKeyDown(e: KeyboardEvent) {
  const s = get();
  if (s.menu) {
    if (e.key === "Escape") set({ menu: null });
    return;
  }
  if (s.search) return;
  if (s.shortcuts) {
    if (e.key === "Escape") set({ shortcuts: false });
    return;
  }
  if (s.player) {
    if (["Enter", " ", "Escape", "Backspace"].includes(e.key)) e.preventDefault();
    return playerKey(e);
  }
  const tag = (e.target as HTMLElement)?.tagName;
  if (tag === "INPUT" || tag === "TEXTAREA" || tag === "SELECT") return;
  const k = e.key;
  if (s.detail) {
    if (k === "/" || k === "Escape" || k === "Backspace" || k.startsWith("Arrow")) {
      if (k !== "/") return detailKey(e);
    } else if (!"lgmsd,tTbB".includes(k) || e.ctrlKey || e.altKey) return;
  }
  if (k === "/" || (k.toLowerCase() === "k" && e.ctrlKey)) {
    e.preventDefault();
    set({ search: true });
    return;
  }
  if (k === "Escape" && s.reorder) {
    set({ reorder: false });
    return;
  }
  if ((k === "+" || k === "=" || k === "-" || k === "_") && !e.ctrlKey && !e.altKey) {
    volumeStep(k === "+" || k === "=" ? 1 : -1);
    return;
  }
  if (k === "F8" || k === "AudioVolumeMute") {
    toggleMute();
    return;
  }
  if ((k === "b" || k === "B") && !e.ctrlKey && !e.altKey && !e.metaKey) {
    toggleSidebar();
    return;
  }
  if ((k === "t" || k === "T") && !e.ctrlKey && !e.altKey) {
    cycleTheme();
    return;
  }
  if (!e.ctrlKey && !e.altKey) {
    const views: Record<string, "live" | "guide" | "movies" | "series" | "recordings" | "settings"> = { l: "live", g: "guide", m: "movies", s: "series", d: "recordings", ",": "settings" };
    const v = views[k.toLowerCase()];
    if (v) {
      if (v !== s.view) setView(v);
      else if (v === "live" && s.playingCatchup && s.playing) tune(s.playing);
      return;
    }
  }
  if (k === "Escape" && (s.view === "live" || s.view === "guide") && s.playing && s.zone === "grid") {
    e.preventDefault();
    if (s.view === "live" && s.playingCatchup) tune(s.playing);
    else stopPlayback();
    return;
  }
  if (k === " " && s.view === "live" && s.playing && s.zone === "grid" && !e.ctrlKey && !e.altKey) {
    e.preventDefault();
    api.command("cycle", "pause").catch(() => undefined);
    return;
  }
  if (s.view === "live" || s.view === "guide") gridKey(e);
  else if (s.view === "movies" || s.view === "series") vodKey(e);
}
