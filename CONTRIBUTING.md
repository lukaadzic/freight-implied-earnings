# Contributing

## Setup

```
make lint
make test
```

The pipeline is one Rust binary in `rust/app`; `make all` runs its stages in order. `make format` applies rustfmt, and `make lint` is what CI runs: rustfmt check plus clippy with warnings as errors. Tests sit next to the code they cover, in each module's `#[cfg(test)]` block.

## How data flows

`make data` fetches the free public sources into `research/data/raw/`. That directory is gitignored. Raw downloads are never committed, because some sources allow use but not redistribution. Everything downstream is derived from raw files plus the hand-entered fundamentals, so a clean clone can rebuild every number.

## Ways to contribute

### Add a carrier

Add one CSV at `research/data/fundamentals/<carrier>.csv` with these columns:

```
carrier, fiscal_period_end, report_date, revenue_basis, revenue_local, ebit_local, volume, volume_unit, reported_currency, source_url, note
```

- Every row links to the filing it came from in `source_url`.
- Enter figures as first reported, not as restated later.
- If a figure isn't disclosed, leave it empty. Don't estimate it.
- `report_date` is the date the quarter's results were first made public, usually the results announcement.

Check `docs/decisions.md` first. Some carriers are excluded on purpose, with a reason.

### Add a freight series

Only if the source is free and its terms allow reuse. Open a data source issue first. The PR needs a loader that downloads the series by script, and the rule for when each value became public (publication date), including whether past values get revised.

### Add a robustness check

Alternative lags, cutoffs, samples or models go in as checks next to the headline result. They never replace it.

## Rules for every PR

- Join on publication date, never observation date. A value dated after the forecast cutoff can't enter that forecast.
- No estimated or interpolated numbers in the fundamentals.
- No licensed or paid data, even locally.
- Parameters in `docs/decisions.md` are fixed before results are seen. A different choice goes in as a robustness check, and the headline stays as it was.
- Link a source for every number you add.

Commit messages are short, lowercase summaries, for example `add hapag-lloyd fundamentals`.
