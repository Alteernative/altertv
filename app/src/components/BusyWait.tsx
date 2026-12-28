import { useEffect, useState } from "react";
import { retryConnectionNow, safely, WAIT_S } from "../actions";
import { useStore } from "../store";

export function BusyWait({ onCancel }: { onCancel: () => unknown }) {
  const until = useStore(s => s.waitUntil);
  const name = useStore(s => s.playing?.dn);
  const [now, setNow] = useState(() => Date.now());
  useEffect(() => {
    const t = window.setInterval(() => setNow(Date.now()), 1000);
    return () => clearInterval(t);
  }, []);
  if (until == null || !name) return null;
  const left = Math.max(0, Math.ceil((until - now) / 1000));
  return (
    <div className="state busy">
      <div className="busy-box">
        <b>Your account is in use on another device</b>
        <span>{name} will start by itself as soon as it is free.</span>
        <small>Stops trying in {Math.floor(left / 60)}:{String(left % 60).padStart(2, "0")}</small>
        <div className="busy-bar" aria-hidden="true"><i style={{ width: `${Math.min(100, (left / WAIT_S) * 100)}%` }} /></div>
        <div className="busy-btns" onDoubleClick={e => e.stopPropagation()}>
          <button className="btn" tabIndex={-1} onClick={() => safely(onCancel)}>Cancel</button>
          <button className="btn" tabIndex={-1} onClick={retryConnectionNow}>Try now</button>
        </div>
      </div>
    </div>
  );
}
