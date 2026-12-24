"""Write dashboard/src/data.json from research/data/derived. Run from the repo root."""

import json
import math
from pathlib import Path

from nowcast import tables

ROOT = Path(__file__).resolve().parent.parent
DERIVED = ROOT / "research" / "data" / "derived"
OUT = ROOT / "dashboard" / "src" / "data.json"
MODELS = ("dl", "naive", "seasonal")


def compact(obj):
    """Round floats to 6 significant digits; turn NaN into null."""
    if isinstance(obj, float):
        return None if math.isnan(obj) else float(f"{obj:.6g}")
    if isinstance(obj, dict):
        return {k: compact(v) for k, v in obj.items()}
    if isinstance(obj, list):
        return [compact(v) for v in obj]
    return obj


def read_json(name):
    path = DERIVED / name
    return json.loads(path.read_text()) if path.exists() else None


def day(s):
    return s.dt.strftime("%Y-%m-%d").tolist()


def carrier_block(carrier, panel, nowcasts):
    p = panel[panel.carrier == carrier].sort_values("fiscal_period_end")
    n = nowcasts[nowcasts.carrier == carrier]
    oos = n.pivot(
        index="fiscal_period_end",
        columns="model",
        values=["revenue_pred_usd", "rate_per_teu_pred_usd"],
    ).sort_index()
    return {
        "id": carrier,
        "actual": {
            "period": day(p.fiscal_period_end),
            "revenue": p.revenue_usd.tolist(),
            "rate": p.rate_per_teu_usd.tolist(),
        },
        "oos": {
            "period": day(oos.index.to_series()),
            **{f"revenue_{m}": oos[("revenue_pred_usd", m)].tolist() for m in MODELS},
            **{f"rate_{m}": oos[("rate_per_teu_pred_usd", m)].tolist() for m in MODELS},
        },
    }


def main():
    panel = tables.read("panel")
    nowcasts = tables.read("nowcasts")
    backtest = tables.read("backtest")
    accuracy = read_json("accuracy.json")
    data = {
        "sample": accuracy["sample"],
        "carriers": [carrier_block(c, panel, nowcasts) for c in sorted(nowcasts.carrier.unique())],
        "accuracy": {k: accuracy[k] for k in ("revenue", "rate_per_teu")},
        "backtest": {
            **read_json("backtest_summary.json"),
            "first_entry": backtest.entry_date.min().strftime("%Y-%m-%d"),
            "last_exit": backtest.exit_date.max().strftime("%Y-%m-%d"),
        },
        "robustness": read_json("robustness.json"),
        "mechanism": read_json("mechanism.json"),
    }
    OUT.parent.mkdir(parents=True, exist_ok=True)
    OUT.write_text(json.dumps(compact(data), separators=(",", ":")) + "\n")
    print(f"wrote {OUT.relative_to(ROOT)} ({OUT.stat().st_size} bytes)")


if __name__ == "__main__":
    main()
