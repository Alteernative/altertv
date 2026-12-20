# Design decisions

## Themes (decided 2026-12-20)
All 4 themes ship in the app and are available to every user — no locked/premium themes.

| id | Name | Reference |
|---|---|---|
| `regie` | Régie (default) | TV control room — graphite, tally amber, IBM Plex + Plex Mono, square edges |
| `listings` | Listings | Printed TV magazine — newsprint light theme, Newsreader serif titles, vermilion |
| `cinema` | Cinema | Living-room 10-ft UI — pure black, white focus, Hanken Grotesk |
| `v1` | Original | First draft (Inter, Tailwind blue, glass) — kept as an option |

- Switch: bottom-bar theme button (keys 1–4 in popover), `T` to cycle, Settings › Appearance › Theme.
- Choice persists per user (mockup: `localStorage["iptv-theme"]`; app: settings DB).
- Implementation: tokens in `styles.css :root`, per-theme overrides in `themes.css` (`[data-theme="…"]`).
- Accent-colour swatches only apply to `v1`; the other themes have a fixed, designed accent.
- Player overlays stay dark in every theme (they sit on video).
- In the app, bundle the fonts locally (no Google Fonts at runtime) so themes work offline.
