import { useEffect, useState } from "react";
import { forcePlace, startTracking, stopTracking } from "./video";

const KEY = "iptv-sidebar";

let open = read();
const listeners = new Set<() => void>();

function read(): boolean {
  const v = localStorage.getItem(KEY);
  return v === null || v === "open";
}

function apply() {
  document.documentElement.classList.toggle("rail-collapsed", !open);
}

let slides = 0;

function followSlide() {
  const rail = document.querySelector<HTMLElement>(".rail");
  const slide = rail
    ?.getAnimations()
    .find(a => a instanceof CSSTransition && a.transitionProperty === "width" && a.playState === "running");
  if (!slide) {
    forcePlace();
    return;
  }
  const mine = ++slides;
  startTracking();
  const done = () => {
    if (mine === slides) stopTracking();
  };
  slide.finished.then(done, e => {
    if (!(e instanceof DOMException && e.name === "AbortError")) console.error("the sidebar slide failed", e);
    done();
  });
}

export function toggleSidebar() {
  open = !open;
  localStorage.setItem(KEY, open ? "open" : "closed");
  apply();
  followSlide();
  listeners.forEach(f => f());
}

export function useSidebarOpen(): boolean {
  const [o, setO] = useState(open);
  useEffect(() => {
    const f = () => setO(open);
    listeners.add(f);
    return () => {
      listeners.delete(f);
    };
  }, []);
  return o;
}

apply();
