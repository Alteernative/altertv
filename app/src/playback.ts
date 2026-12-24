import { latest } from "./util";

export const playback = latest();

export type Shown = number | null | "none";

let lastRequest = 0;
let shown: Shown = "none";
let stopping: Promise<void> = Promise.resolve();

export function newRequest(): number {
  lastRequest += 1;
  shown = lastRequest;
  return lastRequest;
}

export const shownRequest = (): Shown => shown;

export function showRequest(request: Shown) {
  shown = request;
}

export const isShown = (request: number | null) => request === shown;

export const untilStopped = () => stopping;

export function stopWith(done: Promise<unknown>) {
  stopping = Promise.all([stopping, done]).then(() => undefined);
}
