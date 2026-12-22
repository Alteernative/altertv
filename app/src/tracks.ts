import { api, type PlayerStats, type Track, type TrackKey, type TrackPref } from "./api";
import { get, type VodPlay } from "./store";

const LANGS: string[][] = [
  ["en", "eng", "english"],
  ["fr", "fre", "fra", "french", "francais", "français"],
  ["es", "spa", "spanish", "espanol", "español"],
  ["de", "ger", "deu", "german", "deutsch"],
  ["it", "ita", "italian", "italiano"],
  ["pt", "por", "portuguese", "portugues", "português"],
  ["nl", "dut", "nld", "dutch", "nederlands"],
  ["ar", "ara", "arabic"],
  ["tr", "tur", "turkish"],
  ["ru", "rus", "russian"],
  ["pl", "pol", "polish"],
  ["ja", "jpn", "japanese"],
  ["ko", "kor", "korean"],
  ["zh", "chi", "zho", "chinese"],
];

export function langKey(code?: string | null): string {
  const c = (code ?? "").trim().toLowerCase();
  return LANGS.find(g => g.includes(c))?.[0] ?? c;
}

export function trackHint(t: Track): string | null {
  const s = `${t.title ?? ""}`.toLowerCase();
  if (/\b(sdh|cc|hearing|malentendant)/.test(s)) return "sdh";
  if (/\bforced|forcé/.test(s)) return "forced";
  if (/comment/.test(s)) return "commentary";
  if (/descri|\bad\b/.test(s)) return "ad";
  return null;
}

export function keyFor(v: VodPlay): TrackKey | null {
  if (v.kind === "movie") return { kind: "movie", extId: String(v.id) };
  return v.parent != null ? { kind: "series", extId: String(v.parent) } : null;
}

let current: { key: TrackKey; sourceId: number; pref: TrackPref | null; fixed: boolean } | null = null;

export async function prepare(v: VodPlay): Promise<TrackKey | null> {
  const key = keyFor(v);
  current = null;
  if (!key) return null;
  const pref = await api.getTrackPref(v.sourceId, key).catch(() => null);
  current = { key, sourceId: v.sourceId, pref, fixed: false };
  return key;
}

export function forget() {
  current = null;
}

export async function remember(prop: "aid" | "sid", t: Track | null) {
  if (!current || !get().player?.vod) return;
  const which = prop === "aid" ? "audio" : "sub";
  if (which === "audio" && !t?.lang) return;
  if (t && !t.lang) return;
  const lang = t?.lang ?? null;
  const hint = t && which === "sub" ? trackHint(t) : null;
  const pref = current.pref ?? { audio: null, sub: null, subHint: null };
  current.pref = which === "audio" ? { ...pref, audio: lang } : { ...pref, sub: lang ?? "off", subHint: hint };
  current.fixed = true;
  await api.saveTrackPref(current.sourceId, current.key, which, lang, hint).catch(() => undefined);
}

function pick(list: Track[], lang: string, hint: string | null): Track | undefined {
  const same = list.filter(t => langKey(t.lang) === langKey(lang));
  if (!same.length) return undefined;
  return same.find(t => trackHint(t) === hint) ?? same.find(t => trackHint(t) === null) ?? same[0];
}

export function apply(st: PlayerStats) {
  if (!current || current.fixed || get().playState !== "playing") return;
  const tracks = st.props["track-list"] ?? [];
  const audio = tracks.filter(t => t.type === "audio");
  if (!audio.length) return;
  current.fixed = true;
  const p = current.pref;
  if (!p) return;
  if (p.audio) {
    const sel = audio.find(t => t.selected);
    if (!sel || langKey(sel.lang) !== langKey(p.audio)) {
      const want = pick(audio, p.audio, null);
      if (want && want.id !== sel?.id) api.set("aid", String(want.id)).catch(() => undefined);
    }
  }
  const subs = tracks.filter(t => t.type === "sub");
  const selSub = subs.find(t => t.selected);
  if (p.sub === "off") {
    if (selSub) api.set("sid", "no").catch(() => undefined);
  } else if (p.sub) {
    const want = pick(subs, p.sub, p.subHint);
    if (want && want.id !== selSub?.id) api.set("sid", String(want.id)).catch(() => undefined);
  }
}
