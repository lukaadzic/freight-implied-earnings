# Freight-implied earnings

Can a public freight index, read a week before results, tell you what Maersk, Hapag-Lloyd, COSCO and ZIM will report? Point in time, it does worse than repeating last quarter, and scrambling the index makes it better. That second fact is the interesting one.

This repo builds the nowcast with no look-ahead, tests it out of sample against simple baselines, backtests the surprise as a pre-earnings long/short trade, and then digs into why the index misleads.

[![CI](https://img.shields.io/github/actions/workflow/status/lukaadzic/freight-implied-earnings/ci.yml?branch=main&style=flat)](https://github.com/lukaadzic/freight-implied-earnings/actions/workflows/ci.yml) [![License](https://img.shields.io/github/license/lukaadzic/freight-implied-earnings?style=flat)](LICENSE) [![Python](https://img.shields.io/badge/python-3.12-blue?style=flat)](https://www.python.org/) [![Dashboard](https://img.shields.io/badge/dashboard-open-blue?style=flat)](https://freight-implied-earnings.vercel.app)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/figures/nowcast-vs-actual-dark.svg">
  <img src="docs/figures/nowcast-vs-actual-light.svg" alt="Line chart of Hapag-Lloyd revenue per TEU in USD against the out-of-sample freight nowcast, the naive baseline and the seasonal baseline. The nowcast trails the actual series, including the spike in 2021 and 2022 and the fall after it.">
</picture>

## Result

It doesn't work. The freight-based nowcast (`dl`) does not beat the naive baseline of repeating last quarter's figure. Pooled over 90 out-of-sample carrier-quarters its revenue MAPE is 35.9%, against 13.8% for naive. A Diebold-Mariano test over 37 quarters puts the difference at p < 0.001, in the wrong direction for `dl`. Against the same-quarter-last-year baseline, `dl` scores 35.9% to its 39.6%, but the test gives p = 0.61, so the two can't be told apart.

The pre-earnings long/short trade on the nowcast surprise is not distinguishable from zero. There were 86 trades, a hit rate of 52.3% and a mean net return of 0.39% per trade after costs. The bootstrap 95% interval for that mean runs from -1.1% to 2.1%, which spans zero.

One result is worth reading twice. When freight values are shuffled across months, `dl` gets more accurate: the middle 95% of 200 shuffles has revenue MAPE from 25% to 33%, against 35.9% on the real series. With uninformative inputs the model falls back to each carrier's average rate. Real freight levels pull it away from that and make it worse.

That points at the index rather than the model. The nowcast in the figure looks like a delayed copy of the actual series, so I ran a second study on what the index actually measures. It's below.

## Results table

Out of sample, expanding window. MAPE is mean absolute percentage error, pooled over all carriers.

| Model | Revenue MAPE | Rate per TEU MAPE | n | DM p, `dl` vs this model (revenue) |
| --- | --- | --- | --- | --- |
| naive (last quarter) | 13.8% | 12.8% | 90 | < 0.001 |
| seasonal (same quarter last year) | 39.6% | 37.0% | 90 | 0.61 |
| `dl` (freight ridge) | 35.9% | 35.4% | 90 | - |

The DM test uses the loss differential averaged by quarter, so it has 37 observations, not 90.

Backtest of the `dl` minus seasonal revenue surprise, with trades net of 25 bps per side:

| Statistic | Value |
| --- | --- |
| Trades | 86 |
| Hit rate | 52.3% |
| Mean gross return per trade | 0.89% |
| Mean net return per trade | 0.39% |
| t-statistic, net return | 0.47 |
| Bootstrap 95% interval, mean net return | -1.1% to 2.1% |

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/figures/error-by-model-dark.svg">
  <img src="docs/figures/error-by-model-light.svg" alt="Bar charts of pooled out-of-sample MAPE by model, for revenue per TEU and for revenue. The naive baseline has the lowest error in both. The freight nowcast and the seasonal baseline are close to each other and far above it.">
</picture>

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/figures/backtest-dark.svg">
  <img src="docs/figures/backtest-light.svg" alt="Cumulative net return of the pre-earnings long/short trades, with a bootstrap 95 percent band that contains zero.">
</picture>

The [live dashboard](https://freight-implied-earnings.vercel.app) shows the same results by carrier and quarter.

[![Dashboard screenshot](docs/dashboard.png)](https://freight-implied-earnings.vercel.app)

## Why the index misleads

I logged the second study's three tests, and what I expected from each, in [decisions](docs/decisions.md) before writing any of its code.

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="docs/figures/lead-lag-dark.svg">
  <img src="docs/figures/lead-lag-light.svg" alt="Bar chart of the correlation between the quarterly freight index change and carriers' revenue per TEU change at leads and lags from minus four to plus four quarters. The tallest bar, highlighted, is at minus one quarter: carriers move first and the index follows.">
</picture>

- **The index trails the carriers.** Changes in the freight index line up best with what the carriers reported one quarter earlier: a pooled correlation of 0.61, with a 95% interval of 0.43 to 0.76, and every carrier peaks at the same lag. When the index moves first, the link is weak. By the cutoff, the index mostly describes a quarter the carriers have already reported.
- **A fair rematch still loses.** Predicting the change in revenue per TEU from last quarter's actual, instead of the level, cuts the error from 35.9% to 19.6%. Repeating last quarter is still better at 13.8% (Diebold-Mariano p = 0.009 over 37 quarters). Last quarter's actual is fresher news than the index.
- **Pass-through speed doesn't separate the carriers.** I expected Maersk, with more volume on long contracts, to adjust slower than ZIM. The point estimates go that way, with half-lives of 5.0 and 3.6 quarters, but the standard errors are far too wide to call it. Hapag-Lloyd's rate is so persistent that its half-life can't be pinned down. The freight coefficient comes out negative for every carrier, which fits an index that follows rates rather than drives them.

So the deep-sea freight PPI isn't a leading signal for these carriers. The flip side, whether carrier results nowcast the index, is the obvious next study.

## What's in here

- **Point-in-time data.** Every feature joins on the date it was published, using ALFRED first-release vintages, so no revised or future number reaches a forecast. See [panel.py](research/src/nowcast/panel.py).
- **Hand-checked fundamentals.** Revenue and volume entered from primary filings (EDGAR, HKEXnews, ESEF, company reports), with a source URL on every row. See [research/data/fundamentals](research/data/fundamentals/).
- **Out-of-sample testing.** Expanding-window ridge models against naive and seasonal baselines, with Diebold-Mariano tests and the Harvey-Leybourne-Newbold correction. See [model.py](research/src/nowcast/model.py) and [evaluate.py](research/src/nowcast/evaluate.py).
- **Event backtest.** Pre-earnings trades on each listing's own exchange calendar, hedged against a peer basket, net of costs, with quarter-clustered errors and a block bootstrap. See [backtest.py](research/src/nowcast/backtest.py).
- **Parameters fixed up front.** Every choice is logged with its reason before results were seen, then stress-tested with a robustness grid and a shuffled-freight placebo. See [decisions.md](docs/decisions.md) and [robustness.py](research/src/nowcast/robustness.py).
- **The shipping details.** Contract versus spot pricing, TEU versus FFE reporting, COSCO's group revenue and its OOCL consolidation, and ZIM's takeover breaking the peer basket are all handled in the data, not ignored.
- **Dashboard.** React and TypeScript on Vercel, built from the same derived files as this README. See [dashboard](dashboard/).

## Pipeline

```mermaid
flowchart LR
    A["filings CSVs"] --> P["panel"]
    B["FRED / ALFRED freight"] --> P
    C["Yahoo prices + FRED FX"] --> K["backtest"]
    P --> M["model"]
    M --> E["evaluate"]
    M --> K
    E --> R["robustness"]
    K --> R
    R --> F["figures + dashboard"]
```

## Quickstart

Python 3.12 and [uv](https://docs.astral.sh/uv/) are required. `make data` needs a free [FRED API key](https://fred.stlouisfed.org/docs/api/api_key.html).

```bash
uv sync
export FRED_API_KEY=your_key_here
make data      # fetch freight, prices and FX into research/data/raw (gitignored)
make all       # panel, model, evaluate, backtest, robustness
make figures   # render docs/figures
make test
```

`make data` usually takes a few minutes; FRED's CSV endpoint is sometimes much slower, and the fetch prints each series so you can see it moving. The derived outputs are committed in `research/data/derived/`, so `make test` and `make figures` work without fetching anything.

## Method

Every parameter below was fixed before results were seen and is logged with its reason in [docs/decisions.md](docs/decisions.md). The git history shows the order: the parameter commits land before the first model run.

**Point-in-time rule.** Features join on publication date, never observation date. Freight values come from ALFRED first-release vintages (series `PCU483111483111`, from 2015-04), so later revisions can't leak in. The forecast cutoff is 5 trading days before each carrier's results date, counted on its listing's own exchange calendar. Cutoff, lags and freight series are in [decisions](docs/decisions.md).

**Carriers and sample.** COSCO from 2018 Q3, Hapag-Lloyd, Maersk from 2020 Q4 and ZIM. HMM is excluded because its quarterly volume could not be obtained from its own filings. A carrier-quarter is nowcast only after 8 earlier quarters of that carrier are available, so all models cover the same quarters. Excluded carriers and the reasons are in [decisions](docs/decisions.md).

**Models.** Parameters in [decisions](docs/decisions.md).
- `naive`: last quarter's revenue.
- `seasonal`: the same quarter last year.
- `dl`: a per-carrier ridge regression (alpha 1.0, standardized features, unpenalized intercept) of revenue per TEU on quarterly means of the 6 most recent freight prints. Revenue is the predicted rate times last year's same-quarter volume. Volumes reported in FFE convert at 2 TEU per FFE.

**Evaluation.** MAPE and MAE, pooled and by carrier. Diebold-Mariano tests use absolute-error loss with the Harvey-Leybourne-Newbold small-sample correction, on the per-quarter average across carriers.

**Backtest.** The signal is the `dl` revenue nowcast minus the seasonal nowcast, as a share of the seasonal one. Positive means long, negative means short. Entry is the close of the first trading day after the cutoff. Exit is the close of the first trading day after results. Returns are measured against an equal-weight basket of the other sample carriers and cost 25 bps per side. ZIM is dropped from trades and from the peer basket from 2026-02-16, after Hapag-Lloyd's cash offer made its price track the deal. Standard errors cluster by quarter, and the bootstrap resamples whole quarters 10,000 times. Parameters in [decisions](docs/decisions.md).

**Robustness.** Ten alternatives sit next to the headline, 11 configurations in all: cutoffs of 1, 2 and 10 days, lags of 3 and 9, scoring without 2020 to 2022 (training unchanged), and each carrier left out in turn. Separately, a 200-draw placebo shuffles freight values across months. The alternatives never replace the headline. The grid is in [decisions](docs/decisions.md).

## Data sources and licenses

- Company filings, entered by hand into `research/data/fundamentals/` with a source URL on every row: [SEC EDGAR](https://www.sec.gov/edgar) for ZIM, [HKEXnews](https://www.hkexnews.hk) for COSCO, Hapag-Lloyd's own quarterly and annual reports (linked per row in [hapag-lloyd.csv](research/data/fundamentals/hapag-lloyd.csv)), and [filings.xbrl.org](https://filings.xbrl.org) (ESEF) for Maersk.
- BLS producer price index for deep sea freight, through [FRED and ALFRED](https://alfred.stlouisfed.org). It is a US government work in the public domain. FRED's terms apply to the API.
- Yahoo Finance daily prices, fetched locally by `make data`. They are never committed or redistributed.
- FRED H.10 daily exchange rates, fetched by `make data`.

The code is Apache-2.0. See [LICENSE](LICENSE).

## Limits

- The sample is small: 90 carrier-quarters. Under the project's own rule, anything under 150 carrier-quarters is framed as a case study: the tests describe this sample and shouldn't be read as general evidence about freight indices or carriers.
- The freight series is a monthly, contract-heavy index. Weekly spot indices (FBX, SCFI) can't be redistributed, so they are not used.
- Maersk enters only from 2020 Q4.
- COSCO revenue is on a group basis, not a liner segment.
- HMM is excluded.
- Yahoo prices re-fetched later differ by float noise of about 1e-6, so the backtest reproduces to within that, not bit for bit. The backtest SVGs shift in the 6th decimal of their coordinates for the same reason; every other output is byte-identical.
- There are no analyst consensus estimates, because that data is licensed. The surprise is measured against a statistical expectation, not the market's.

Across all 11 configurations, `dl` is less accurate than naive in every one, with revenue MAPE of 30.3% to 44.4% against 12.1% to 16.7%. The backtest hit rate ranges from 40% to 61% across them, and the bootstrap interval for the mean net return spans zero in each.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md). There are three ways in: add a carrier, add a freight index, or add a robustness check.

Want somewhere to start? Issues labeled [good first issue](https://github.com/lukaadzic/freight-implied-earnings/issues?q=is%3Aissue+is%3Aopen+label%3A%22good+first+issue%22) are the easiest way in, and [help wanted](https://github.com/lukaadzic/freight-implied-earnings/issues?q=is%3Aissue+is%3Aopen+label%3A%22help+wanted%22) are the bigger open questions. Comment on one before you start so two people don't build the same thing.

## Author

Built by Luka Adzic. More work on [GitHub](https://github.com/lukaadzic).

## Citation

Citation metadata is in [CITATION.cff](CITATION.cff), which GitHub's "Cite this repository" button reads.
