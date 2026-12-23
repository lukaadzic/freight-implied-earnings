# Review guide

Failure in this repo means a published number (README, dashboard, figures) is wrong: a nowcast that saw data not public at the cutoff, or a README figure that no longer matches `research/data/derived/`. TODO(luka): confirm

- Every claim needs file:line evidence. Call out patterns, not just single instances.
- When `panel.py` or `freight.py` changes, check freight still joins on `pub_date <= cutoff_date` and uses first-release ALFRED vintages (`research/src/nowcast/panel.py:54`).
- When `model.py` changes, check training only uses `_information_set` rows known at the cutoff, no future quarters (`research/src/nowcast/model.py:52`).
- When `research/data/fundamentals/*.csv` changes, check each row has a `source_url` and first-reported figures, and that excluded carriers in `docs/decisions.md` stay excluded.
- When README numbers change, check `research/data/derived/*.json` was regenerated and `test_readme_numbers.py` still passes without new `ALLOWED` entries.
- When derived outputs change, check `dashboard/src/data.json` was re-exported with `dashboard/export_data.py`.
- Skip `uv.lock`, `dashboard/bun.lock`, `dashboard/src/data.json` diffs, `docs/figures/*.svg`, and anything ruff or pytest already checks.
- Style and naming are Nits. Five at most.
