"""Pre-earnings long/short backtest: trade the dl-vs-seasonal revenue surprise against peers."""

import json
from pathlib import Path

import numpy as np
import pandas as pd
import statsmodels.api as sm

from nowcast import config, market, tables
from nowcast.panel import build_panel
from nowcast.schemas import validate_backtest

__all__ = ["summarize", "trades"]

# docs/decisions.md: ZIM trades on or after 2026-02-16 are excluded (Hapag-Lloyd cash offer),
# as trades and as a benchmark peer.
ZIM_DEAL_DATE = pd.Timestamp("2026-02-16")
KEYS = ["carrier", "fiscal_period_end"]


def _first_after(book: pd.DataFrame, column: str, prices: pd.DataFrame, out: str) -> pd.DataFrame:
    """Add the first price date strictly after `column` and its close, on the carrier's own days."""
    quotes = prices[["carrier", "date", "adj_close_usd"]]
    quotes = quotes.rename(columns={"date": out, "adj_close_usd": f"{out}_close"})
    return pd.merge_asof(
        book.sort_values(column),
        quotes.sort_values(out),
        left_on=column,
        right_on=out,
        by="carrier",
        direction="forward",
        allow_exact_matches=False,
    )


def _benchmark(book: pd.DataFrame, prices: pd.DataFrame) -> pd.Series:
    """Equal-weight mean return of the other carriers, using each one's last close on or before."""
    peers = pd.DataFrame({"peer": prices["carrier"].unique()})
    others = book[[*KEYS, "entry_date", "exit_date"]].merge(peers, how="cross")
    others = others[others["carrier"] != others["peer"]]
    others = others[(others["peer"] != "zim") | (others["entry_date"] < ZIM_DEAL_DATE)]
    quotes = prices.rename(columns={"carrier": "peer"})[["peer", "date", "adj_close_usd"]]
    for day in ("entry", "exit"):
        asof = quotes.rename(columns={"date": f"{day}_quote", "adj_close_usd": f"{day}_px"})
        others = pd.merge_asof(
            others.sort_values(f"{day}_date"),
            asof.sort_values(f"{day}_quote"),
            left_on=f"{day}_date",
            right_on=f"{day}_quote",
            by="peer",
            direction="backward",
        )
    others["ret"] = others["exit_px"] / others["entry_px"] - 1
    return others.groupby(KEYS)["ret"].mean()


def trades(
    nowcasts: pd.DataFrame,
    panel: pd.DataFrame,
    prices: pd.DataFrame,
    cost_bps_per_side: float = config.COST_BPS_PER_SIDE,
) -> pd.DataFrame:
    pred = nowcasts.pivot(index=KEYS, columns="model", values="revenue_pred_usd")
    book = ((pred["dl"] - pred["seasonal"]) / pred["seasonal"]).rename("signal").reset_index()
    book = book.merge(panel[[*KEYS, "cutoff_date", "report_date"]], on=KEYS)
    book["position"] = np.sign(book["signal"]).astype(int)
    book = book[book["position"] != 0]

    book = _first_after(book, "cutoff_date", prices, "entry_date")
    book = _first_after(book, "report_date", prices, "exit_date")
    book = book.dropna(subset=["entry_date", "exit_date"])
    book = book[(book["carrier"] != "zim") | (book["entry_date"] < ZIM_DEAL_DATE)]

    book["bench_ret"] = book.set_index(KEYS).index.map(_benchmark(book, prices))
    book = book.dropna(subset=["bench_ret"])
    excess = book["exit_date_close"] / book["entry_date_close"] - 1 - book["bench_ret"]
    book["gross_ret"] = (book["position"] * excess).astype(float)
    book["net_ret"] = book["gross_ret"] - 2 * cost_bps_per_side / 10_000
    columns = [*KEYS, "signal", "position", "entry_date", "exit_date", "gross_ret", "net_ret"]
    return validate_backtest(book[columns].sort_values(KEYS, ignore_index=True))


def _clustered(y: pd.Series, x, groups: pd.Series):
    return sm.OLS(y, x).fit(cov_type="cluster", cov_kwds={"groups": groups.factorize()[0]})


def summarize(book: pd.DataFrame, n_boot: int = 10_000, seed: int = 0) -> dict:
    """Standard errors cluster on fiscal_period_end; the bootstrap resamples whole quarters."""
    n = len(book)
    quarters = book["fiscal_period_end"]
    mean_fit = _clustered(book["net_ret"], np.ones((n, 1)), quarters)

    blocks = book.groupby("fiscal_period_end")["net_ret"].agg(["sum", "count"])
    draws = np.random.default_rng(seed).integers(0, len(blocks), (n_boot, len(blocks)))
    means = blocks["sum"].to_numpy()[draws].sum(1) / blocks["count"].to_numpy()[draws].sum(1)

    # gross_ret = position * excess, so dividing by position recovers the unsigned excess return
    excess = book["gross_ret"] / book["position"]
    slope_fit = _clustered(excess, sm.add_constant(book["signal"]), quarters)
    return {
        "assumptions": {
            "cost_bps_per_side": config.COST_BPS_PER_SIDE,
            "window": "enter at first close after cutoff_date, exit at first close after "
            "report_date, vs equal-weight mean of the other carriers",
            "sample": "out of sample",
        },
        "n_trades": n,
        "n_quarters": len(blocks),
        "hit_rate": {"value": float((book["net_ret"] > 0).mean()), "n": n},
        "mean_net_ret": {"value": float(book["net_ret"].mean()), "n": n},
        "mean_gross_ret": {"value": float(book["gross_ret"].mean()), "n": n},
        "t_stat_net_ret": {"value": float(mean_fit.tvalues.iloc[0]), "n": n},
        "boot_ci95_net_ret": {
            "low": float(np.percentile(means, 2.5)),
            "high": float(np.percentile(means, 97.5)),
            "n": n,
            "n_boot": n_boot,
            "seed": seed,
        },
        "excess_on_signal": {
            "slope": float(slope_fit.params["signal"]),
            "t": float(slope_fit.tvalues["signal"]),
            "p": float(slope_fit.pvalues["signal"]),
            "n": n,
        },
    }


if __name__ == "__main__":
    raw = Path("research/data/raw")
    panel = build_panel(config.CUTOFF_DAYS, config.MAX_LAG_PERIODS)
    nowcasts = tables.read("nowcasts")
    book = trades(nowcasts, panel, market.load_prices(raw, market.load_fx(raw)))
    tables.write(book, "backtest")
    summary = json.dumps(summarize(book), indent=2, sort_keys=True)
    (config.DERIVED_DIR / "backtest_summary.json").write_text(summary + "\n")
    print(summary)
