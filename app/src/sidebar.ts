import { useEffect, useState } from "react";
import { trackPlace } from "./video";

const KEY = "iptv-sidebar";
const SLIDE_MS = 200;

let open = read();
const listeners = new Set<() => void>();

function read(): boolean {
  const v = localStorage.getItem(KEY);
  return v === null || v === "open";
}

function apply() {
  document.documentElement.classList.toggle("rail-collapsed", !open);
}

export function toggleSidebar() {
  open = !open;
  localStorage.setItem(KEY, open ? "open" : "closed");
  apply();
  trackPlace(SLIDE_MS);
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
