"""Out-of-sample accuracy of the nowcasts: errors, beat shares, Diebold-Mariano tests."""

import json

import numpy as np
import pandas as pd
from scipy import stats

from nowcast import config, tables
from nowcast.panel import build_panel
from nowcast.schemas import validate_nowcasts

__all__ = ["evaluate"]

KEYS = ["carrier", "fiscal_period_end"]
BASELINES = ["naive", "seasonal"]


def _errors(g: pd.DataFrame) -> dict:
    return {
        "n": len(g),
        "mae": float(g["abs_err"].mean()),
        "mape": float((g["abs_err"] / g["actual"].abs()).mean() * 100),
    }


def _dm(d: pd.Series) -> dict:
    """h=1: variance of the mean is the sample variance over n; HLN scales by sqrt((n-1)/n)."""
    n = len(d)
    out = {"n": n, "mean_diff": float(d.mean()), "dm_stat": None, "p_value": None}
    if n > 1 and d.var() > 0:
        stat = d.mean() / np.sqrt(d.var() / n) * np.sqrt((n - 1) / n)
        out["dm_stat"] = float(stat)
        out["p_value"] = float(2 * stats.t.sf(abs(stat), n - 1))
    return out


def _target(df: pd.DataFrame, pred_col: str) -> dict:
    df = df.assign(abs_err=(df["actual"] - df[pred_col]).abs())
    wide = df.pivot(index=KEYS, columns="model", values="abs_err")
    result = {"models": {}, "beat_share": {}, "dm": {}}
    for model, g in df.groupby("model"):
        result["models"][model] = {
            "pooled": _errors(g),
            "carriers": {c: _errors(x) for c, x in g.groupby("carrier")},
        }
    for base in BASELINES:
        d = (wide["dl"] - wide[base]).rename("d").reset_index()
        result["beat_share"][base] = {"share": float((d["d"] < 0).mean()), "n": len(d)}
        pooled = d.groupby("fiscal_period_end")["d"].mean().sort_index()
        result["dm"][base] = {
            "pooled": _dm(pooled),
            "carriers": {c: _dm(x["d"]) for c, x in d.groupby("carrier")},
        }
    return result


def evaluate(nowcasts: pd.DataFrame, actuals: pd.DataFrame) -> dict:
    validate_nowcasts(nowcasts)
    df = nowcasts.merge(actuals[[*KEYS, "revenue_usd", "volume_teu"]], on=KEYS, how="left")
    missing = df[df["revenue_usd"].isna() | df["volume_teu"].isna()][KEYS].drop_duplicates()
    if not missing.empty:
        raise ValueError(f"nowcasts without actuals:\n{missing.to_string(index=False)}")
    return {
        "revenue": _target(df.assign(actual=df["revenue_usd"]), "revenue_pred_usd"),
        "rate_per_teu": _target(
            df.assign(actual=df["revenue_usd"] / df["volume_teu"]), "rate_per_teu_pred_usd"
        ),
    }


if __name__ == "__main__":
    nowcasts = tables.read("nowcasts")
    panel = build_panel(config.CUTOFF_DAYS, config.MAX_LAG_PERIODS)
    report = evaluate(nowcasts, panel)
    quarters = nowcasts["fiscal_period_end"]
    report["sample"] = {
        "n": len(nowcasts.drop_duplicates(KEYS)),
        "carriers": sorted(nowcasts["carrier"].unique()),
        "first_fiscal_period_end": str(quarters.min().date()),
        "last_fiscal_period_end": str(quarters.max().date()),
        "note": "out of sample, expanding window",
    }
    path = config.DERIVED_DIR / "accuracy.json"
    path.write_text(json.dumps(report, indent=2, sort_keys=True) + "\n")
    print(f"wrote {path}")
