import { convertFileSrc } from "@tauri-apps/api/core";

let clockOffset = 0;

export const imgSrc = (url: string | null | undefined): string | undefined =>
  url && /^https?:\/\//i.test(url) ? convertFileSrc(url, "img") : undefined;

export const setClockOffset = (s: number) => {
  clockOffset = s;
};

export const IS_MAC = /Mac/.test(navigator.userAgent);
export const nowS = () => Math.floor(Date.now() / 1000) + clockOffset;

export const fmt = (t: number) =>
  new Date(t * 1000).toLocaleTimeString([], { hour: "2-digit", minute: "2-digit", hour12: false });

export const fmtDay = (t: number) =>
  new Date(t * 1000).toLocaleDateString([], { weekday: "short", day: "numeric", month: "short" });

export const mins = (s: number) => Math.round(s / 60);

export const hms = (s: number) => {
  s = Math.max(0, Math.round(s));
  const h = Math.floor(s / 3600), m = Math.floor((s % 3600) / 60), x = s % 60;
  return (h ? h + ":" : "") + String(m).padStart(h ? 2 : 1, "0") + ":" + String(x).padStart(2, "0");
};

export const startOfLocalDay = (t: number) => {
  const d = new Date(t * 1000);
  d.setHours(0, 0, 0, 0);
  return Math.floor(d.getTime() / 1000);
};

export const fold = (s: string) => s.normalize("NFKD").replace(/[\u0300-\u036f]/g, "").toLowerCase();

export const cx = (...c: (string | false | null | undefined)[]) => c.filter(Boolean).join(" ");

export function latest() {
  let n = 0;
  return {
    begin: () => {
      const id = ++n;
      return () => id === n;
    },
    watch: () => {
      const id = n;
      return () => id === n;
    },
  };
}

export const errText = (e: unknown) => (typeof e === "string" ? e : e instanceof Error ? e.message : JSON.stringify(e));
