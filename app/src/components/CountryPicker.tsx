import { useEffect, useMemo, useRef, useState, type KeyboardEvent } from "react";
import { countryLabel } from "../countries";
import { useStore } from "../store";
import { fold } from "../util";
import { Icon } from "./Icon";

/** The playlist's countries, biggest first, with their channel count. */
function useCountries(): { cc: string; label: string; channels: number }[] {
  const groups = useStore(s => s.groups);
  return useMemo(() => {
    const m = new Map<string, number>();
    for (const g of groups?.groups ?? []) if (g.cc) m.set(g.cc, (m.get(g.cc) ?? 0) + g.total);
    return [...m].map(([cc, channels]) => ({ cc, label: countryLabel(cc), channels })).sort((a, b) => b.channels - a.channels);
  }, [groups]);
}

/** The countries offered in Search: the picked ones as removable chips, plus an "Add a country…" list.
 *  onChange gets a function of the latest list, so quick clicks never undo each other. */
export function CountryPicker({ picked, onChange }: { picked: string[]; onChange: (f: (cur: string[]) => string[]) => void }) {
  const all = useCountries();
  const [q, setQ] = useState("");
  const [open, setOpen] = useState(false);
  const box = useRef<HTMLDivElement>(null);
  useEffect(() => {
    if (!open) return;
    const close = (e: MouseEvent) => !box.current?.contains(e.target as Node) && setOpen(false);
    window.addEventListener("mousedown", close);
    return () => window.removeEventListener("mousedown", close);
  }, [open]);
  const toggle = (cc: string) => onChange(cur => (cur.includes(cc) ? cur.filter(x => x !== cc) : [...cur, cc]));
  const f = fold(q.trim());
  const shown = all.filter(c => !picked.includes(c.cc) && (!f || fold(c.cc).includes(f) || fold(c.label).includes(f)));
  const add = (cc: string) => {
    toggle(cc);
    setQ("");
  };
  const onKey = (e: KeyboardEvent) => {
    if (e.key === "Escape") {
      e.stopPropagation();
      setOpen(false);
    } else if (e.key === "Enter" && open && q.trim() && shown[0]) add(shown[0].cc);
  };

  return (
    <>
      <div className="cc-picked">
        {picked.map(cc => (
          <span key={cc} className="chip on">
            {cc} · {countryLabel(cc)}
            <button className="cc-x" aria-label={`Remove ${countryLabel(cc)}`} onClick={() => toggle(cc)}><Icon id="x" sm /></button>
          </span>
        ))}
      </div>
      <div className="cc-combo" ref={box}>
        <input className="cc-filter" value={q} placeholder="Add a country…" aria-label="Add a country" onChange={e => { setQ(e.target.value); setOpen(true); }} onFocus={() => setOpen(true)} onKeyDown={onKey} />
        {open && (
          <div className="cc-menu">
            {!shown.length && <div className="cc-none">{q.trim() ? `No country matches “${q.trim()}”` : "Every country is already picked"}</div>}
            {shown.map(c => (
              <button key={c.cc} onClick={() => add(c.cc)}>
                <Icon id="plus" sm /> {c.cc} · {c.label}<small>{c.channels.toLocaleString()} channels</small>
              </button>
            ))}
          </div>
        )}
      </div>
    </>
  );
}
