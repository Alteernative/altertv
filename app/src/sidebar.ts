import { useEffect, useState } from "react";
import { requestPlace } from "./video";

export type SidebarMode = "overlay" | "push" | "open";

const KEY = "iptv-sidebar";
const OPEN_DELAY_MS = 180;
const MIN_PUSH_WIDTH = 1280;

let mode: SidebarMode = read();
let hovered = false;
let timer = 0;
const listeners = new Set<() => void>();

function read(): SidebarMode {
  const v = localStorage.getItem(KEY);
  return v === "overlay" || v === "open" ? v : "push";
}

function effective(): SidebarMode {
  return mode !== "overlay" && window.innerWidth < MIN_PUSH_WIDTH ? "overlay" : mode;
}

function apply() {
  const m = effective();
  const root = document.documentElement;
  root.classList.toggle("rail-overlay", m === "overlay");
  root.classList.toggle("rail-push", m === "push");
  root.classList.toggle("rail-open", m === "open");
  const expanded = m === "open" || (m === "push" && hovered);
  if (root.classList.contains("rail-expanded") !== expanded) {
    root.classList.toggle("rail-expanded", expanded);
    requestPlace();
  }
}

export function setSidebarMode(m: SidebarMode) {
  mode = m;
  localStorage.setItem(KEY, m);
  apply();
  listeners.forEach(f => f());
}

export function sidebarHover(on: boolean) {
  clearTimeout(timer);
  if (on) {
    timer = window.setTimeout(() => {
      hovered = true;
      apply();
    }, OPEN_DELAY_MS);
  } else if (hovered) {
    hovered = false;
    apply();
  }
}

export function initSidebar() {
  apply();
  window.addEventListener("resize", apply);
}

export function useSidebarMode(): SidebarMode {
  const [m, setM] = useState(mode);
  useEffect(() => {
    const f = () => setM(mode);
    listeners.add(f);
    return () => {
      listeners.delete(f);
    };
  }, []);
  return m;
}
