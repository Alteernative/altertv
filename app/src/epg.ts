import { api, epgKey, type Channel, type Prog } from "./api";
import { get, set } from "./store";

const CHUNK = 6 * 3600;
const loaded = new Map<string, Prog[]>();
const pending = new Map<string, Promise<void>>();
const byChannel = new Map<string, Prog[]>();
const previous = new Map<string, Prog[]>();
const waiting = new Map<string, number>();
let generation = 0;

const chunkOf = (t: number) => Math.floor(t / CHUNK) * CHUNK;

export function progsOf(c: Channel): Prog[] {
  if (!c.epg) return [];
  const k = epgKey(c);
  return previous.get(k) ?? byChannel.get(k) ?? [];
}

function settle(keys: string[], ok: boolean) {
  let shown = false;
  for (const k of keys) {
    const n = (waiting.get(k) ?? 1) - 1;
    if (n > 0) waiting.set(k, n);
    else {
      waiting.delete(k);
      if (ok && previous.delete(k)) shown = true;
    }
  }
  return shown;
}

export function progAt(c: Channel, t: number): Prog | undefined {
  return progsOf(c).find(p => p[1] <= t && t < p[2]);
}

export function nextAfter(c: Channel, t: number): Prog | undefined {
  return progsOf(c).find(p => p[1] >= t);
}

function merge(key: string, list: Prog[]) {
  const cur = byChannel.get(key) ?? [];
  const ids = new Set(cur.map(p => p[0]));
  const add = list.filter(p => !ids.has(p[0]));
  if (!add.length) return false;
  byChannel.set(key, [...cur, ...add].sort((a, b) => a[1] - b[1]));
  return true;
}

let bump = 0;
function scheduleBump() {
  if (bump) return;
  bump = requestAnimationFrame(() => {
    bump = 0;
    set(s => ({ epgVersion: s.epgVersion + 1 }));
  });
}

export async function ensureEpg(channels: Channel[], from: number, to: number) {
  const chunks: number[] = [];
  for (let t = chunkOf(from); t < to; t += CHUNK) chunks.push(t);
  const keys = new Map<string, { sourceId: number; epg: string }>();
  for (const c of channels) if (c.epg) keys.set(epgKey(c), { sourceId: c.sourceId, epg: c.epg });
  const gen = generation;
  const jobs = new Set<Promise<void>>();
  for (const ch of chunks) {
    const missing = [...keys].filter(([k]) => {
      if (loaded.has(`${k}@${ch}`)) return false;
      const inFlight = pending.get(`${k}@${ch}`);
      if (inFlight) jobs.add(inFlight);
      return !inFlight;
    });
    if (!missing.length) continue;
    const job = api.epg(missing.map(([, v]) => v), ch, ch + CHUNK).then(
      res => {
        if (gen !== generation) return;
        let changed = false;
        for (const [k] of missing) {
          const list = res[k] ?? [];
          loaded.set(`${k}@${ch}`, list);
          pending.delete(`${k}@${ch}`);
          if (merge(k, list)) changed = true;
        }
        if (settle(missing.map(([k]) => k), true)) changed = true;
        if (changed) scheduleBump();
      },
      e => {
        console.error("guide data could not be loaded", e);
        if (gen !== generation) return;
        missing.forEach(([k]) => pending.delete(`${k}@${ch}`));
        settle(missing.map(([k]) => k), false);
      },
    );
    missing.forEach(([k]) => {
      pending.set(`${k}@${ch}`, job);
      waiting.set(k, (waiting.get(k) ?? 0) + 1);
    });
    jobs.add(job);
  }
  await Promise.all(jobs);
}

export function clearEpg() {
  generation++;
  for (const [k, v] of byChannel) if (!previous.has(k)) previous.set(k, v);
  loaded.clear();
  pending.clear();
  waiting.clear();
  byChannel.clear();
  set(s => ({ epgVersion: s.epgVersion + 1, epgGeneration: s.epgGeneration + 1 }));
}

export function catchupOk(c: Channel, p: Prog, now = get().now) {
  return c.archiveDays > 0 && p[2] <= now && p[1] >= now - c.archiveDays * 86400;
}
