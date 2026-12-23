"""One row per carrier-quarter: rate per TEU and the freight index as known at the cutoff."""

from pathlib import Path

import numpy as np
import pandas as pd

from nowcast import freight as freight_data
from nowcast import fundamentals as fundamentals_data
from nowcast import market
from nowcast.schemas import validate_panel

__all__ = ["build_panel", "trading_cutoff"]

RAW_DIR = Path("research/data/raw")

# docs/decisions.md: "COSCO enters the rate-per-TEU model from 2018 Q3 onward."
MODEL_START = {"cosco": "2018-09-30"}


def build_panel(
    cutoff_days: int,
    max_lag_periods: int,
    *,
    fundamentals: pd.DataFrame | None = None,
    freight: pd.DataFrame | None = None,
    prices: pd.DataFrame | None = None,
) -> pd.DataFrame:
    """Rows keep only freight observations published by the cutoff, cutoff_days trading days
    before report_date on the carrier's own exchange (see trading_cutoff)."""
    if fundamentals is None or prices is None:
        fx = market.load_fx(RAW_DIR)
        if fundamentals is None:
            fundamentals = fundamentals_data.load_fundamentals(fx)
        if prices is None:
            prices = market.load_prices(RAW_DIR, fx)
    if freight is None:
        freight = freight_data.load_freight()
    freight = freight[freight["index_id"] == freight_data.DEFAULT_SERIES[0]]

    df = fundamentals.dropna(subset=["revenue_usd", "volume_teu"])
    df = df[df["volume_teu"] != 0]
    for carrier, start in MODEL_START.items():
        df = df[(df["carrier"] != carrier) | (df["fiscal_period_end"] >= start)]
    df = df[["carrier", "fiscal_period_end", "report_date", "revenue_usd", "volume_teu"]].copy()
    df["cutoff_date"] = trading_cutoff(df, cutoff_days, prices)
    df["rate_per_teu_usd"] = df["revenue_usd"] / df["volume_teu"]

    newest_first = freight.sort_values("obs_date", ascending=False)
    pub_dates = newest_first["pub_date"].to_numpy()
    values = newest_first["value"].to_numpy(dtype=float)
    lags = np.full((len(df), max_lag_periods), np.nan)  # NaN pads short history
    for i, cutoff in enumerate(df["cutoff_date"].to_numpy()):
        known = values[pub_dates <= cutoff][:max_lag_periods]
        lags[i, : len(known)] = known
    lag_columns = [f"freight_lag_{i}" for i in range(max_lag_periods)]
    df[lag_columns] = pd.DataFrame(lags, index=df.index, columns=lag_columns)

    df = df.dropna(subset=lag_columns).sort_values(["carrier", "fiscal_period_end"])
    columns = [
        "carrier",
        "fiscal_period_end",
        "report_date",
        "cutoff_date",
        "rate_per_teu_usd",
        "revenue_usd",
        "volume_teu",
        *lag_columns,
    ]
    return validate_panel(df[columns].reset_index(drop=True))


def trading_cutoff(rows: pd.DataFrame, cutoff_days: int, prices: pd.DataFrame) -> pd.Series:
    """The cutoff_days-th trading day before each row's report_date, on its carrier's exchange.

    A listing's trading days are the dates it has a close in `prices`, so exchange holidays are
    skipped without a calendar dependency. Where that history doesn't cover the window (before
    the listing, or a report after the last fetched close), weekdays stand in.
    """
    cutoff = rows["report_date"] - pd.offsets.BDay(cutoff_days)
    for carrier, group in rows.groupby("carrier"):
        days = np.sort(prices.loc[prices["carrier"] == carrier, "date"].unique())
        if len(days) == 0:
            continue
        days = days.astype("datetime64[ns]")
        report = group["report_date"].to_numpy(dtype="datetime64[ns]")
        before = np.searchsorted(days, report, side="left")  # trading days strictly before
        covered = (before >= cutoff_days) & (days[-1] >= report)
        cutoff.loc[group.index[covered]] = days[before[covered] - cutoff_days]
    return cutoff


if __name__ == "__main__":
    from nowcast import config

    panel = build_panel(config.CUTOFF_DAYS, config.MAX_LAG_PERIODS)
    config.DERIVED_DIR.mkdir(parents=True, exist_ok=True)
    panel.to_parquet(config.DERIVED_DIR / "panel.parquet", index=False)
    print(f"{len(panel)} rows")
