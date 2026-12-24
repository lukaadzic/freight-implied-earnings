# Dashboard

Single-page results view (React, TypeScript, Vite, Plotly basic bundle). The browser reads one file, `src/data.json`, bundled at build time.

- Export data (repo root): `make export`. Reads `research/data/derived/` only; `robustness` is `null` and the section hides if `robustness.json` is missing.
- Dev server: `bun install && bun run dev` (from `dashboard/`).
- Build: `bun run build`, preview with `bun run preview`.
- Deploy: `vercel deploy --prod --yes` from `dashboard/` (project `freight-implied-earnings`).
