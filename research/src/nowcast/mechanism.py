"""Second study: what the freight index tracks. Descriptive tests plus a changes-based rematch."""

import json

import numpy as np
import pandas as pd
import statsmodels.api as sm

from nowcast import config
from nowcast import freight as freight_data
from nowcast.evaluate import KEYS, evaluate
from nowcast.model import GROUP, _information_set, _ridge_predict

__all__ = [
    "dl_chg",
    "freight_by_quarter",
    "lead_lag",
    "pass_through",
    "quarterly_series",
    "rematch",
]

KS = range(-4, 5)
N_BOOT = 2_000
SEED = 0


def _month(dates: pd.Series) -> pd.Series:
    return dates.dt.year * 12 + dates.dt.month


def quarterly_series(panel: pd.DataFrame, freight: pd.DataFrame) -> pd.DataFrame:
    """Per carrier-quarter: log freight (mean of the quarter's three monthly values) and log rate.

    Adds first differences, kept only where the previous quarter is also present.
    """
    freight = freight[freight["index_id"] == freight_data.DEFAULT_SERIES[0]]
    monthly = freight.set_index(_month(freight["obs_date"]))["value"]
    df = panel[["carrier", "fiscal_period_end", "rate_per_teu_usd"]].copy()
    end = _month(df["fiscal_period_end"])
    months = [monthly.reindex(end - i).to_numpy() for i in range(3)]  # NaN if any month is missing
    df["log_freight"] = np.log(np.mean(months, axis=0))
    df["log_rate"] = np.log(df["rate_per_teu_usd"])
    df["q"] = end
    df = df.dropna(subset=["log_freight"]).sort_values(["carrier", "q"]).reset_index(drop=True)
    prev = df.groupby("carrier").shift()
    consecutive = df["q"] - prev["q"] == 3
    df["d_freight"] = (df["log_freight"] - prev["log_freight"]).where(consecutive)
    df["d_rate"] = (df["log_rate"] - prev["log_rate"]).where(consecutive)
    df["prev_log_rate"] = prev["log_rate"].where(consecutive)
    return df


def freight_by_quarter(freight: pd.DataFrame) -> dict:
    """Quarterly mean of the first-release monthly index, complete calendar quarters only."""
    f = freight[freight["index_id"] == freight_data.DEFAULT_SERIES[0]]
    q = f.set_index("obs_date")["value"].resample("QE").agg(["mean", "count"])
    q = q[q["count"] == 3]["mean"]
    return {d.strftime("%Y-%m-%d"): round(float(v), 2) for d, v in q.items()}


def _corr_ci(pairs: pd.DataFrame) -> dict:
    """Pearson correlation of x and y; 95% interval from resampling whole quarters."""
    sums = pairs.assign(n=1, xx=pairs.x**2, yy=pairs.y**2, xy=pairs.x * pairs.y)
    sums = sums.groupby("q")[["n", "x", "y", "xx", "yy", "xy"]].sum().to_numpy()

    def corr(s):
        n, sx, sy, sxx, syy, sxy = s.T
        return (n * sxy - sx * sy) / np.sqrt((n * sxx - sx**2) * (n * syy - sy**2))

    nq = len(sums)
    draws = np.random.default_rng(SEED).integers(0, nq, size=(N_BOOT, nq))
    counts = np.stack([np.bincount(d, minlength=nq) for d in draws])
    with np.errstate(invalid="ignore", divide="ignore"):
        low, high = np.nanpercentile(corr(counts @ sums), [2.5, 97.5])
        point = corr(sums.sum(axis=0, keepdims=True))[0]
    return {
        "corr": float(point),
        "low": float(low),
        "high": float(high),
        "n": int(sums[:, 0].sum()),
    }


def lead_lag(series: pd.DataFrame) -> dict:
    """corr(freight change at t, carrier change at t+k). Positive k means freight leads."""
    z = series.dropna(subset=["d_freight", "d_rate"])
    by_carrier = z.groupby("carrier")
    z = z.assign(
        x=by_carrier["d_freight"].transform(lambda s: (s - s.mean()) / s.std(ddof=0)),
        y=by_carrier["d_rate"].transform(lambda s: (s - s.mean()) / s.std(ddof=0)),
    )
    out = {"pooled": {}, **{c: {} for c in sorted(z["carrier"].unique())}}
    for k in KS:
        later = z[["carrier", "q", "y"]].assign(
            q=z["q"] - 3 * k
        )  # carrier change at t+k, keyed by t
        pairs = z[["carrier", "q", "x"]].merge(later, on=["carrier", "q"])
        out["pooled"][str(k)] = _corr_ci(pairs)
        for c, g in pairs.groupby("carrier"):
            out[c][str(k)] = _corr_ci(g)
    return out


def pass_through(series: pd.DataFrame) -> dict:
    """log(rate_t) = c + b log(freight_t) + lambda log(rate_t-1), Newey-West errors, 2 lags."""
    out = {}
    for c, g in series.dropna(subset=["prev_log_rate"]).groupby("carrier"):
        x = sm.add_constant(g[["log_freight", "prev_log_rate"]])
        fit = sm.OLS(g["log_rate"], x).fit(cov_type="HAC", cov_kwds={"maxlags": 2})
        lam = float(fit.params["prev_log_rate"])
        out[c] = {
            "b": float(fit.params["log_freight"]),
            "b_se": float(fit.bse["log_freight"]),
            "lambda": lam,
            "lambda_se": float(fit.bse["prev_log_rate"]),
            "half_life_quarters": float(np.log(0.5) / np.log(lam)) if 0 < lam < 1 else None,
            "n": int(fit.nobs),
        }
    return out


def dl_chg(
    panel: pd.DataFrame, min_train_quarters: int, *, alpha: float = config.RIDGE_ALPHA
) -> pd.DataFrame:
    """Ridge on quarter-on-quarter changes; same eligible carrier-quarters as model.fit_predict."""
    lag_columns = [c for c in panel.columns if c.startswith("freight_lag_")]
    features = pd.DataFrame(
        panel[lag_columns].to_numpy().reshape(len(panel), -1, GROUP).mean(axis=2),
        index=panel.index,
    )
    log_rate = np.log(panel["rate_per_teu_usd"])
    carriers, report_dates = panel["carrier"].to_numpy(), panel["report_date"].to_numpy()
    rows = []
    for t, row in panel.iterrows():
        known = panel.iloc[
            _information_set(carriers, report_dates, row["carrier"], row["cutoff_date"])
        ].sort_values("fiscal_period_end")
        year_ago = known[
            known["fiscal_period_end"] == row["fiscal_period_end"] - pd.DateOffset(years=1)
        ]
        if len(known) < min_train_quarters or year_ago.empty:
            continue
        x = features.loc[known.index].to_numpy()
        y = log_rate.loc[known.index].to_numpy()
        # only pairs one quarter apart are quarter-on-quarter changes
        one_quarter = np.diff(known["fiscal_period_end"].to_numpy()) < np.timedelta64(100, "D")
        dx, dy = np.diff(x, axis=0)[one_quarter], np.diff(y)[one_quarter]
        change = _ridge_predict(dx, dy, features.loc[t].to_numpy() - x[-1], alpha)
        rate = known.iloc[-1]["rate_per_teu_usd"] * np.exp(change)
        rows.append(
            {
                "carrier": row["carrier"],
                "fiscal_period_end": row["fiscal_period_end"],
                "cutoff_date": row["cutoff_date"],
                "model": "dl",
                "revenue_pred_usd": rate * year_ago.iloc[0]["volume_teu"],
                "rate_per_teu_pred_usd": rate,
            }
        )
    return pd.DataFrame(rows)


def rematch(panel: pd.DataFrame, headline: pd.DataFrame) -> dict:
    """dl_chg against naive on the headline carrier-quarters (evaluate scores the 'dl' label)."""
    chg = dl_chg(panel, config.MIN_TRAIN_QUARTERS)
    same = set(map(tuple, chg[KEYS].to_numpy())) == set(
        map(tuple, headline[KEYS].drop_duplicates().to_numpy())
    )
    assert same, "dl_chg carrier-quarters differ from the headline nowcasts"
    report = evaluate(pd.concat([chg, headline[headline["model"] != "dl"]]), panel)
    revenue, rate = report["revenue"], report["rate_per_teu"]
    dm = revenue["dm"]["naive"]["pooled"]

    def mape(model: str) -> dict:
        models = revenue["models"][model]
        return {
            "revenue_mape": models["pooled"]["mape"],
            "rate_mape": rate["models"][model]["pooled"]["mape"],
            "revenue_mape_by_carrier": {c: v["mape"] for c, v in models["carriers"].items()},
        }

    return {
        "dl_chg": {**mape("dl"), "n": revenue["models"]["dl"]["pooled"]["n"]},
        "naive_same_quarters": mape("naive"),
        "dm_vs_naive": {"p_value": dm["p_value"], "n": dm["n"]},
    }


if __name__ == "__main__":
    panel = pd.read_parquet(config.DERIVED_DIR / "panel.parquet")
    freight = freight_data.load_freight()
    series = quarterly_series(panel, freight)
    headline = pd.read_parquet(config.DERIVED_DIR / "nowcasts.parquet")
    out = {
        "freight_by_quarter": freight_by_quarter(freight),
        "lead_lag": {
            "by_k": lead_lag(series),
            "note": "Correlation of the freight change at quarter t with the carrier rate-per-TEU "
            "change at t+k, both log first differences. Positive k means freight leads. "
            "Per-carrier series standardized, then stacked for pooled. 95% interval resamples "
            "whole quarters, 2,000 draws, seed 0.",
        },
        "pass_through": {
            "by_carrier": pass_through(series),
            "note": "Per carrier, log rate on log freight and last quarter's log rate, OLS with "
            "Newey-West errors (2 lags). Half-life is ln(0.5)/ln(lambda) quarters, only when "
            "0 < lambda < 1.",
        },
        "rematch": {
            **rematch(panel, headline),
            "note": "Ridge on quarter-on-quarter log change in rate per TEU, scored on the same "
            "carrier-quarters as the headline. Nowcast rate is the last reported rate times "
            "exp(predicted change). MAPE in percent. DM is dl_chg vs naive on revenue.",
        },
    }
    path = config.DERIVED_DIR / "mechanism.json"
    path.write_text(json.dumps(out, indent=2, sort_keys=True) + "\n")
    print(f"wrote {path}")
