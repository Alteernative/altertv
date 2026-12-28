import { useEffect } from "react";
import { api } from "./api";
import { subscribe, get } from "./store";

let last = "";
let raf = 0;
let busy = false;
let again = false;
let tracking = false;
let trackRaf = 0;

function place() {
  raf = 0;
  const cw = window.innerWidth, ch = window.innerHeight;
  let r = { x: 0, y: 0, w: cw, h: ch };
  if (!get().player) {
    const el = document.getElementById("video-hole");
    if (!el) return;
    const b = el.getBoundingClientRect();
    if (b.width < 2 || b.height < 2) return;
    r = { x: b.left, y: b.top, w: b.width, h: b.height };
  }
  const key = [r.x, r.y, r.w, r.h, cw, ch].map(v => v.toFixed(1)).join(",");
  if (key === last) return;
  if (busy) {
    again = true;
    return;
  }
  last = key;
  busy = true;
  api
    .videoRect(r.x, r.y, r.w, r.h, cw, ch)
    .catch(() => {
      last = "";
    })
    .finally(() => {
      busy = false;
      if (again) {
        again = false;
        place();
      }
    });
}

export function startTracking() {
  tracking = true;
  if (trackRaf) return;
  const step = () => {
    place();
    if (tracking) {
      trackRaf = requestAnimationFrame(step);
    } else {
      trackRaf = 0;
      forcePlace();
    }
  };
  trackRaf = requestAnimationFrame(step);
}

export function stopTracking() {
  tracking = false;
}

export function forcePlace() {
  last = "";
  requestPlace();
}

export function requestPlace() {
  if (!raf) raf = requestAnimationFrame(place);
}

export function useVideoPlacement() {
  useEffect(() => {
    const ro = new ResizeObserver(requestPlace);
    ro.observe(document.body);
    const hole = () => document.getElementById("video-hole");
    let observed: Element | null = null;
    const unsub = subscribe(() => {
      const h = hole();
      if (h !== observed) {
        if (observed) ro.unobserve(observed);
        if (h) ro.observe(h);
        observed = h;
      }
      requestPlace();
    });
    window.addEventListener("resize", requestPlace);
    requestPlace();
    return () => {
      ro.disconnect();
      unsub();
      window.removeEventListener("resize", requestPlace);
    };
  }, []);
}
