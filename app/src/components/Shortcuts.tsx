import { Fragment, useEffect, useRef } from "react";
import { set, useStore } from "../store";
import { IS_MAC } from "../util";
import { Icon } from "./Icon";

/** Keys, each one a <kbd>; "or" and "/" between keys are written as plain words. */
type Keys = (string | { or: true } | { slash: true })[];
const OR = { or: true } as const;
const SLASH = { slash: true } as const;

const GROUPS: [string, [string, Keys][]][] = [
  ["Anywhere", [
    ["Search", ["/", OR, "Ctrl", "K"]],
    ["Live TV", ["L"]],
    ["TV Guide", ["G"]],
    ["Movies", ["M"]],
    ["Series", ["S"]],
    ["Recordings", ["D"]],
    ["Settings", [","]],
    ["Show or hide the sidebar", ["B"]],
    ["Next theme", ["T"]],
    ["Volume up / down", ["+", "−"]],
    ["Mute", ["F8"]],
  ]],
  ["Live TV and TV Guide", [
    ["Move around", ["↑", "↓", "←", "→"]],
    ["Jump 8 channels", ["Page Up", "Page Down"]],
    ["Watch, catch up, or set a reminder", ["Enter"]],
    ["Favourite", ["F"]],
    ["Reminder for an upcoming show", ["R"]],
    ["Back to the current time", ["N"]],
    ["Previous channel", ["Backspace"]],
    ["Pause the preview", ["Space"]],
    ["Stop, or back to live from catch-up", ["Esc"]],
  ]],
  ["Full screen", [
    ["Change channel", ["↑", "↓"]],
    ["Channel list", ["←", OR, "Enter"]],
    ["Go to a channel number", ["0–9"]],
    ["Back 10 s / forward 30 s (movies, series, catch-up)", ["←", "→"]],
    ["Pause", ["Space"]],
    ["Next episode", ["N"]],
    ["Go live (from catch-up)", ["L"]],
    ["Record / pause the recording", ["R", SLASH, "P"]],
    ["Mute", ["M"]],
    ["Audio and subtitles", ["A"]],
    ["Stream info", ["I"]],
    ...(IS_MAC ? [["Picture in picture", ["W"]] as [string, Keys]] : []),
    ["Close", ["Esc"]],
  ]],
  ["Movies and Series", [
    ["Browse", ["↑", "↓", "←", "→"]],
    ["Open", ["Enter"]],
    ["Back", ["Esc", OR, "Backspace"]],
  ]],
];

function KeyList({ keys }: { keys: Keys }) {
  return (
    <span className="k">
      {keys.map((k, i) => (
        <Fragment key={i}>{typeof k === "string" ? <kbd>{k}</kbd> : "or" in k ? "or" : "/"}</Fragment>
      ))}
    </span>
  );
}

/** Keeps Tab inside the dialog: the close button and the scrollable list. */
function trapTab(e: React.KeyboardEvent<HTMLDivElement>) {
  if (e.key !== "Tab") return;
  const f = [...e.currentTarget.querySelectorAll<HTMLElement>("button, [tabindex='0']")];
  const i = f.indexOf(document.activeElement as HTMLElement);
  e.preventDefault();
  f[(i + (e.shiftKey ? -1 : 1) + f.length) % f.length]?.focus();
}

export function ShortcutsDialog() {
  const open = useStore(s => s.shortcuts);
  const close = useRef<HTMLButtonElement>(null);
  useEffect(() => {
    if (!open) return;
    const back = document.activeElement as HTMLElement | null;
    close.current?.focus();
    return () => back?.focus();
  }, [open]);
  if (!open) return null;
  return (
    <div className="search keys-ov" onMouseDown={e => e.target === e.currentTarget && set({ shortcuts: false })}>
      <div className="sbox keys-box" role="dialog" aria-modal="true" aria-labelledby="keys-title" onKeyDown={trapTab}>
        <header>
          <b id="keys-title">Keyboard shortcuts</b>
          <button ref={close} className="keys-x" aria-label="Close" onClick={() => set({ shortcuts: false })}>
            <Icon id="x" />
          </button>
        </header>
        <div className="keys-list" tabIndex={0} aria-label="Shortcut list">
          {GROUPS.map(([title, rows]) => (
            <section key={title}>
              <h4>{title}</h4>
              {rows.map(([what, keys]) => (
                <div className="krow" key={what}>
                  <span>{what}</span>
                  <KeyList keys={keys} />
                </div>
              ))}
            </section>
          ))}
        </div>
      </div>
    </div>
  );
}
