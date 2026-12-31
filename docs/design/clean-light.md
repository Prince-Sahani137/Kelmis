# Clean light — Kelmis design language

The interface is a clean, light workspace: white canvas, hairline borders, ink typography, generous whitespace, and a single blue accent. Reference points: Vercel dashboard / Notion, not a retro or neon dashboard.

## Tokens

| Token | Value | Use |
| --- | --- | --- |
| `--bg` | `#ffffff` | Canvas, top bar, chat area |
| `--bg-soft` | `#fafafa` | Sidebars, table headers, code blocks |
| `--panel` | `#ffffff` | Cards, inputs, modals, popovers |
| `--panel-2` | `#f6f6f7` | Hover surfaces, segmented controls |
| `--border` | `#dcdce1` | Inputs, secondary buttons |
| `--border-soft` | `#e9e9ec` | Card and layout dividers |
| `--text` | `#18181b` | Primary ink |
| `--text-soft` | `#3f3f46` | Secondary copy |
| `--muted` | `#71717a` | Labels, descriptions |
| `--accent` | `#18181b` | Primary buttons, active switches, brand mark |
| `--accent-2` / `--blue` | `#2563eb` | Links, focus, selection, informational accents |
| `--success` / `--warn` / `--danger` | `#16a34a` / `#b45309` / `#dc2626` | Status only |

Radii: 6–8px for controls, 10px for cards, 12px for modals. Shadows are soft and low-contrast (`--shadow-xs` … `--shadow-lg`).

## Type

- **UI:** Inter Variable (`--sans`, `--display`), 12–13px body, 11–12px metadata, 24px chat hero.
- **Code:** Reddit Mono (`--mono`).
- Tight heading tracking (`-0.02em` to `-0.03em`), normal weight 500–650. Fonts are bundled locally via `@fontsource`; CSP blocks remote fonts.

## Controls & states

- Buttons: 32px default, 28px small; white bordered secondary, ink-black primary, ghost for toolbars; visible 2px blue `:focus-visible` ring on every interactive element.
- Inputs: white, 1px border, blue focus border plus 3px `rgba(37,99,235,0.12)` halo.
- Segmented tabs/chips: grey track with a white active pill (tabs) or ink-black active pill (filters).
- Sidebar: 228px `#fafafa` panel with grouped labels, grey active row, and a 56px icon rail via Ctrl+B.
- Empty states: minimal line icons, one-line title, one line of real guidance, no mascot or fake data.
- Terminal keeps its dark console surface inside a light frame; the editor uses the light CodeMirror theme in `src/lib/editorTheme.ts`.

## Rules

- No fake data, no unrequested persistent memory/Obsidian writes.
- 24px+ hit targets; hover polish behind `@media (hover: hover)` where practical.
- `prefers-reduced-motion` disables transitions and animations.
- All 16 page IDs share the same shell tokens: `chat`, `agents`, `tasks`, `git`, `editor`, `terminal`, `mcp`, `skills`, `timemachine`, `verify`, `dashboard`, `diagnostics`, `audit`, `memory`, `music`, `settings`.
- The implementation lives in the base rules plus the appended "CLEAN LIGHT" layer at the end of `src/styles.css`.
