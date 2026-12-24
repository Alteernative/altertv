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

const sliding = (rail: HTMLElement) =>
  rail.getAnimations().some(a => a instanceof CSSTransition && a.transitionProperty === "width" && a.playState === "running");

function followSlide() {
  const rail = document.querySelector<HTMLElement>(".rail");
  if (!rail || !sliding(rail)) {
    forcePlace();
    return;
  }
  startTracking();
  const done = (e: TransitionEvent) => {
    if (e.target !== rail || e.propertyName !== "width" || sliding(rail)) return;
    rail.removeEventListener("transitionend", done);
    rail.removeEventListener("transitioncancel", done);
    stopTracking();
  };
  rail.addEventListener("transitionend", done);
  rail.addEventListener("transitioncancel", done);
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
