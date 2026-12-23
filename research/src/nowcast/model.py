"""Expanding-window nowcasts of revenue and rate per TEU, using only data public at each cutoff."""

import numpy as np
import pandas as pd

from nowcast import config
from nowcast.panel import build_panel
from nowcast.schemas import validate_nowcasts

__all__ = ["fit_predict"]

GROUP = 3  # monthly lags averaged into one feature, about one quarter


def _information_set(
    carriers: np.ndarray, report_dates: np.ndarray, carrier: str, cutoff: np.datetime64
) -> np.ndarray:
    """Positions of the carrier's rows already reported by the cutoff: the only data a model
    may see."""
    return np.flatnonzero((carriers == carrier) & (report_dates <= cutoff))


def _ridge_predict(x: np.ndarray, y: np.ndarray, x_new: np.ndarray, alpha: float) -> float:
    mean, std = x.mean(axis=0), x.std(axis=0)
    std[std == 0] = 1.0
    z = (x - mean) / std
    beta = np.linalg.solve(z.T @ z + alpha * np.eye(z.shape[1]), z.T @ (y - y.mean()))
    return float(y.mean() + ((x_new - mean) / std) @ beta)


def fit_predict(
    panel: pd.DataFrame, min_train_quarters: int, *, alpha: float = config.RIDGE_ALPHA
) -> pd.DataFrame:
    lag_columns = [c for c in panel.columns if c.startswith("freight_lag_")]
    if len(lag_columns) % GROUP:
        raise ValueError(f"max_lag_periods must be a multiple of {GROUP}, got {len(lag_columns)}")
    features = panel[lag_columns].to_numpy().reshape(len(panel), -1, GROUP).mean(axis=2)
    # Plain arrays, by position: robustness.py runs this 211 times and pandas row lookups
    # dominated the run.
    carriers = panel["carrier"].to_numpy()
    report_dates = panel["report_date"].to_numpy()
    cutoffs = panel["cutoff_date"].to_numpy()
    period_ends = panel["fiscal_period_end"]
    ends = period_ends.to_numpy()
    year_ago_ends = (period_ends - pd.DateOffset(years=1)).to_numpy()
    rate = panel["rate_per_teu_usd"].to_numpy()
    revenue_usd = panel["revenue_usd"].to_numpy()
    volume = panel["volume_teu"].to_numpy()

    rows = []
    for t in range(len(panel)):
        known = _information_set(carriers, report_dates, carriers[t], cutoffs[t])
        year_ago = known[ends[known] == year_ago_ends[t]]
        if len(known) < min_train_quarters or len(year_ago) == 0:
            continue
        seasonal = year_ago[0]
        latest = known[np.argmax(ends[known])]
        # Column-major like the pandas frames this replaced, so BLAS sums in the same order
        # and the published numbers stay bit-for-bit.
        x = np.asfortranarray(features[known])
        dl_rate = _ridge_predict(x, rate[known], features[t], alpha)
        for model, rate_pred, revenue in [
            ("naive", rate[latest], revenue_usd[latest]),
            ("seasonal", rate[seasonal], revenue_usd[seasonal]),
            ("dl", dl_rate, dl_rate * volume[seasonal]),
        ]:
            rows.append(
                {
                    "carrier": carriers[t],
                    "fiscal_period_end": ends[t],
                    "cutoff_date": cutoffs[t],
                    "model": model,
                    "revenue_pred_usd": revenue,
                    "rate_per_teu_pred_usd": rate_pred,
                }
            )
    return validate_nowcasts(
        pd.DataFrame(
            rows,
            columns=[
                "carrier",
                "fiscal_period_end",
                "cutoff_date",
                "model",
                "revenue_pred_usd",
                "rate_per_teu_pred_usd",
            ],
        )
    )


if __name__ == "__main__":
    panel = build_panel(config.CUTOFF_DAYS, config.MAX_LAG_PERIODS)
    nowcasts = fit_predict(panel, config.MIN_TRAIN_QUARTERS).sort_values(
        ["carrier", "fiscal_period_end", "model"]
    )
    config.DERIVED_DIR.mkdir(parents=True, exist_ok=True)
    nowcasts.to_parquet(config.DERIVED_DIR / "nowcasts.parquet", index=False)
    print(nowcasts.groupby(["model", "carrier"]).size().unstack("model"))
