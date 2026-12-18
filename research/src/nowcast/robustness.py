"""Headline pipeline rerun under fixed variations, plus a freight placebo."""

import json
import math
import time
from pathlib import Path

import numpy as np
import pandas as pd

from nowcast import config, fundamentals, market
from nowcast import freight as freight_data
from nowcast.backtest import summarize, trades
from nowcast.evaluate import evaluate
from nowcast.model import fit_predict
from nowcast.panel import build_panel

__all__ = ["check_headline", "run_config", "shuffle_freight"]

RAW = Path("research/data/raw")
BOOM_YEARS = (2020, 2021, 2022)
CARRIERS = ["cosco", "hapag-lloyd", "maersk", "zim"]
N_DRAWS = 200
SEED = 0
PLACEBO_N_BOOT = 200
RTOL = 1e-5  # prices are re-fetched from Yahoo and differ at about 1e-6


def run_config(
    cutoff_days: int,
    max_lag_periods: int,
    funds: pd.DataFrame,
    freight: pd.DataFrame,
    prices: pd.DataFrame,
    *,
    drop_years: tuple[int, ...] = (),
    leave_out: str | None = None,
    n_boot: int = 10_000,
) -> tuple[dict, dict]:
    """Returns (evaluate report, backtest summary). Training is untouched by drop_years."""
    panel = build_panel(
        cutoff_days, max_lag_periods, fundamentals=funds, freight=freight, prices=prices
    )
    if leave_out:
        panel = panel[panel["carrier"] != leave_out]
        prices = prices[prices["carrier"] != leave_out]
    nowcasts = fit_predict(panel, config.MIN_TRAIN_QUARTERS)
    nowcasts = nowcasts[~nowcasts["fiscal_period_end"].dt.year.isin(drop_years)]
    report = evaluate(nowcasts, panel)
    summary = summarize(trades(nowcasts, panel, prices), n_boot=n_boot)
    return report, summary


def shuffle_freight(freight: pd.DataFrame, rng: np.random.Generator) -> pd.DataFrame:
    """Permute values across obs_date; obs_date and pub_date stay put."""
    return freight.assign(value=rng.permutation(freight["value"].to_numpy()))


def _entry(name: str, group: str, cutoff: int, lags: int, report: dict, summary: dict) -> dict:
    revenue = report["revenue"]
    return {
        "name": name,
        "group": group,
        "cutoff_days": cutoff,
        "max_lag_periods": lags,
        "n_quarters": summary["n_quarters"],
        "revenue_mape": {m: v["pooled"]["mape"] for m, v in revenue["models"].items()},
        "rate_mape": {m: v["pooled"]["mape"] for m, v in report["rate_per_teu"]["models"].items()},
        "dm_p_dl_vs_naive": revenue["dm"]["naive"]["pooled"]["p_value"],
        "dm_p_dl_vs_seasonal": revenue["dm"]["seasonal"]["pooled"]["p_value"],
        "n_trades": summary["n_trades"],
        "hit_rate": summary["hit_rate"]["value"],
        "mean_net_ret": summary["mean_net_ret"]["value"],
        "t_stat_net_ret": summary["t_stat_net_ret"]["value"],
        "boot_low": summary["boot_ci95_net_ret"]["low"],
        "boot_high": summary["boot_ci95_net_ret"]["high"],
    }


def check_headline(entry: dict, accuracy: dict, summary: dict) -> None:
    """Raise unless the headline entry matches the committed outputs within RTOL."""
    pairs = {"n_trades": (entry["n_trades"], summary["n_trades"])}
    for key in ("hit_rate", "mean_net_ret", "t_stat_net_ret"):
        pairs[key] = (entry[key], summary[key]["value"])
    for target, name in (("revenue", "revenue_mape"), ("rate_per_teu", "rate_mape")):
        for model, value in entry[name].items():
            pairs[f"{name}.{model}"] = (value, accuracy[target]["models"][model]["pooled"]["mape"])
    for base in ("naive", "seasonal"):
        pairs[f"dm_p_dl_vs_{base}"] = (
            entry[f"dm_p_dl_vs_{base}"],
            accuracy["revenue"]["dm"][base]["pooled"]["p_value"],
        )
    bad = {k: v for k, v in pairs.items() if not math.isclose(*v, rel_tol=RTOL)}
    if bad:
        raise AssertionError(f"headline differs from committed outputs: {bad}")


def main() -> None:
    start = time.time()
    fx = market.load_fx(RAW)
    funds = fundamentals.load_fundamentals(fx)
    freight = freight_data.load_freight()
    prices = market.load_prices(RAW, fx)

    cutoff, lags = config.CUTOFF_DAYS, config.MAX_LAG_PERIODS
    grid = [("headline", "headline", cutoff, lags, {})]
    grid += [(f"cutoff_{c}", "cutoff", c, lags, {}) for c in (1, 2, 10)]
    grid += [(f"lags_{k}", "lags", cutoff, k, {}) for k in (3, 9)]
    grid += [("ex_2020_2022", "sample", cutoff, lags, {"drop_years": BOOM_YEARS})]
    grid += [(f"leave_out_{c}", "leave_out", cutoff, lags, {"leave_out": c}) for c in CARRIERS]
    configs = []
    for name, group, c, k, kwargs in grid:
        report, summary = run_config(c, k, funds, freight, prices, **kwargs)
        configs.append(_entry(name, group, c, k, report, summary))
    check_headline(
        configs[0],
        json.loads((config.DERIVED_DIR / "accuracy.json").read_text()),
        json.loads((config.DERIVED_DIR / "backtest_summary.json").read_text()),
    )
    print("headline matches accuracy.json and backtest_summary.json (rtol 1e-5)")

    rng = np.random.default_rng(SEED)
    draws = []
    for _ in range(N_DRAWS):
        report, summary = run_config(
            cutoff, lags, funds, shuffle_freight(freight, rng), prices, n_boot=PLACEBO_N_BOOT
        )
        draws.append(
            (
                summary["hit_rate"]["value"],
                summary["mean_net_ret"]["value"],
                report["revenue"]["models"]["dl"]["pooled"]["mape"],
            )
        )
    lo, hi = np.percentile(np.array(draws), [2.5, 97.5], axis=0)
    head = configs[0]
    placebo = {
        "n_draws": N_DRAWS,
        "seed": SEED,
        "hit_rate_p2_5": float(lo[0]),
        "hit_rate_p97_5": float(hi[0]),
        "mean_net_ret_p2_5": float(lo[1]),
        "mean_net_ret_p97_5": float(hi[1]),
        "dl_revenue_mape_p2_5": float(lo[2]),
        "dl_revenue_mape_p97_5": float(hi[2]),
        "actual_hit_rate": head["hit_rate"],
        "actual_mean_net_ret": head["mean_net_ret"],
        "actual_dl_revenue_mape": head["revenue_mape"]["dl"],
    }
    out = {
        "configs": configs,
        "note": "out of sample, expanding window; configs fixed before results",
        "placebo": placebo,
    }
    path = config.DERIVED_DIR / "robustness.json"
    path.write_text(json.dumps(out, indent=2, sort_keys=True) + "\n")
    print(f"wrote {path} in {time.time() - start:.0f}s")
    if not placebo["hit_rate_p2_5"] <= 0.5 <= placebo["hit_rate_p97_5"]:
        print("placebo hit-rate interval does NOT contain 0.5")


if __name__ == "__main__":
    main()
