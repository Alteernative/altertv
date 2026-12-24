export type ScrollRequest = "row" | "programme";

let pending: ScrollRequest | null = null;

export const requestScrollToSelection = (to: ScrollRequest = "programme") => {
  pending = to;
};

export const NOW_EVENT = "epg-now";

export const scrollToNow = () => window.dispatchEvent(new Event(NOW_EVENT));

export const takeScrollRequest = () => {
  const p = pending;
  pending = null;
  return p;
};
