# Review guide

Failure in this repo means a published number (README, dashboard, figures) is wrong: a nowcast that saw data not public at the cutoff, or a README figure that no longer matches `research/data/derived/`.

- Every claim needs file:line evidence. Call out patterns, not just single instances.
- When `panel.rs` or the freight loader in `data.rs` changes, check freight still joins on `pub_date <= cutoff` and uses first-release ALFRED vintages (`rust/app/src/panel.rs:62`, `rust/app/src/data.rs:182`).
- When `model.rs` changes, check training only uses `information_set` rows known at the cutoff, no future quarters (`rust/app/src/model.rs:25`).
- When `research/data/fundamentals/*.csv` changes, check each row has a `source_url` and first-reported figures, and that excluded carriers in `docs/decisions.md` stay excluded.
- When README numbers change, check `research/data/derived/*.json` was regenerated and `rust/app/src/readme_numbers.rs` still passes without new `ALLOWED` entries.
- When derived outputs change, check `dashboard/src/data.json` was re-exported with `make export`.
- Skip `rust/app/Cargo.lock`, `dashboard/bun.lock`, `dashboard/src/data.json` diffs, `docs/figures/*.svg`, `rust/app-cases/` recordings, and anything rustfmt, clippy or cargo test already checks.
- Style and naming are Nits. Five at most.
