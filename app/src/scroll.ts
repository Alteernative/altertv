let pending = false;

export const requestScrollToSelection = () => {
  pending = true;
};

export const NOW_EVENT = "epg-now";

export const scrollToNow = () => window.dispatchEvent(new Event(NOW_EVENT));

export const takeScrollRequest = () => {
  const p = pending;
  pending = false;
  return p;
};
