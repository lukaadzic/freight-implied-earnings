"""Static figures for the README and the GitHub social preview, from research/data/derived only."""

import json
from pathlib import Path

import matplotlib as mpl
import matplotlib.dates as mdates
import numpy as np
import pandas as pd
from matplotlib.figure import Figure
from matplotlib.ticker import FuncFormatter

from nowcast import config

__all__ = ["main"]

OUT_DIR = Path("docs/figures")
STYLE = Path(__file__).with_name("style.mplstyle")
N_BOOT = 2000
SEED = 0
LEFT, RIGHT = 0.07, 0.86  # axes margins as figure fractions

# Only the nowcast (dl) series gets the accent, the same signal orange as the dashboard. The dark
# orange is a lighter step of the same hue, since #C2410C is too dim as text on #0D1117.
THEMES = {
    "light": dict(
        bg="#FFFFFF", ink="#17150F", muted="#7A756B", grid="#E6E1D5", accent="#C2410C",
        seasonal="#A29C8F", naive="#7A756B", band="#D8D2C4",
    ),
    "dark": dict(
        bg="#0D1117", ink="#EBE6DA", muted="#8B8579", grid="#2C2A24", accent="#F97341",
        seasonal="#6B665C", naive="#8B8579", band="#3D3A33",
    ),
}  # fmt: skip
NAMES = {"cosco": "COSCO", "hapag-lloyd": "Hapag-Lloyd", "maersk": "Maersk", "zim": "ZIM"}
MODELS = {"dl": "DL nowcast", "seasonal": "Seasonal", "naive": "Naive"}


def _read() -> dict:
    d = config.DERIVED_DIR
    return {
        "panel": pd.read_parquet(d / "panel.parquet"),
        "nowcasts": pd.read_parquet(d / "nowcasts.parquet"),
        "backtest": pd.read_parquet(d / "backtest.parquet"),
        "accuracy": json.loads((d / "accuracy.json").read_text()),
        "summary": json.loads((d / "backtest_summary.json").read_text()),
        "mechanism": json.loads((d / "mechanism.json").read_text()),
    }


def _carrier(data: dict) -> str:
    """Figure 1 carrier, fixed before looking at results: the one with the most nowcast quarters."""
    return data["nowcasts"].groupby("carrier").size().idxmax()


def _frame(fig, c, title, subtitle):
    fig.patch.set_facecolor(c["bg"])
    fig.text(0.04, 0.955, title, ha="left", va="top", fontsize=12, fontweight="bold",
             color=c["ink"])  # fmt: skip
    fig.text(0.04, 0.9, subtitle, ha="left", va="top", fontsize=8.5, color=c["muted"])


def _axis(ax, c):
    ax.set_facecolor("none")
    ax.grid(axis="y", color=c["grid"])
    ax.spines["bottom"].set_color(c["muted"])
    ax.tick_params(colors=c["muted"], labelcolor=c["muted"])


def _spread(ys, gap):
    """Nudge label positions apart, top to bottom, so end labels never overlap."""
    order = np.argsort(ys)[::-1]
    out = np.array(ys, dtype=float)
    for a, b in zip(order, order[1:], strict=False):
        out[b] = min(out[b], out[a] - gap)
    return out


def _end_labels(ax, labels, gap, size=8):
    """labels: (y, text, color, bold), drawn to the right of the axes at the line ends."""
    ys = _spread([y for y, *_ in labels], gap)
    for y, (_, text, color, bold) in zip(ys, labels, strict=True):
        ax.annotate(
            text, xy=(1.015, y), xycoords=("axes fraction", "data"), ha="left", va="center",
            fontsize=size, color=color, fontweight="bold" if bold else "normal",
        )  # fmt: skip


def _rate_panel(ax, c, carrier, data, lw=1.4, label_size=8, year_step=1):
    panel = data["panel"].query("carrier == @carrier").sort_values("fiscal_period_end")
    now = data["nowcasts"].query("carrier == @carrier")
    ax.plot(panel["fiscal_period_end"], panel["rate_per_teu_usd"], color=c["ink"], lw=lw)
    last = [(panel["rate_per_teu_usd"].iloc[-1], "Actual", c["ink"], True)]
    for model, color in [("naive", c["naive"]), ("seasonal", c["seasonal"]), ("dl", c["accent"])]:
        m = now.query("model == @model").sort_values("fiscal_period_end")
        ax.plot(m["fiscal_period_end"], m["rate_per_teu_pred_usd"], color=color, lw=lw,
                zorder=3 if model == "dl" else 2)  # fmt: skip
        last.append((m["rate_per_teu_pred_usd"].iloc[-1], MODELS[model], color, model == "dl"))
    top = max(panel["rate_per_teu_usd"].max(), now["rate_per_teu_pred_usd"].max())
    ax.set_ylim(0, top * 1.08)  # zero baseline, no truncated axis
    ax.set_xlim(panel["fiscal_period_end"].min(), panel["fiscal_period_end"].max())
    ax.yaxis.set_major_formatter(FuncFormatter(lambda v, _: f"{v:,.0f}"))
    ax.xaxis.set_major_locator(mdates.YearLocator(year_step))
    ax.xaxis.set_major_formatter(mdates.DateFormatter("%Y"))
    _axis(ax, c)
    _end_labels(ax, last, gap=top * 0.09, size=label_size)


def _n_oos(data, carrier):
    return int((data["nowcasts"]["carrier"].eq(carrier) & data["nowcasts"]["model"].eq("dl")).sum())


def nowcast_vs_actual(data, c):
    carrier = _carrier(data)
    fig = Figure(figsize=(7.2, 4.2))
    _frame(fig, c, f"{NAMES[carrier]}: the nowcast does not beat last quarter",
           f"Revenue per TEU, USD. Nowcasts are out of sample, n = {_n_oos(data, carrier)} "
           "quarters.")  # fmt: skip
    _rate_panel(fig.add_axes([LEFT, 0.1, RIGHT - LEFT, 0.68]), c, carrier, data)
    return fig


def nowcast_grid(data, c):
    fig = Figure(figsize=(7.2, 5.4))
    n = int(data["nowcasts"]["model"].eq("dl").sum())
    _frame(fig, c, "Nowcast against actual, by carrier",
           f"Revenue per TEU, USD. Nowcasts are out of sample, n = {n} carrier-quarters.",
           )  # fmt: skip
    for i, carrier in enumerate(sorted(data["panel"]["carrier"].unique())):
        row, col = divmod(i, 2)
        ax = fig.add_axes([0.07 + col * 0.47, 0.54 - row * 0.4, 0.28, 0.27])
        _rate_panel(ax, c, carrier, data, lw=1.2, label_size=7, year_step=2)
        ax.set_title(f"{NAMES[carrier]}  (n = {_n_oos(data, carrier)})", color=c["ink"],
                     fontsize=9, fontweight="bold", pad=8)  # fmt: skip
    return fig


def error_by_model(data, c):
    acc = data["accuracy"]
    fig = Figure(figsize=(7.2, 3.6))
    n = acc["revenue"]["models"]["dl"]["pooled"]["n"]
    _frame(fig, c, "Out-of-sample error, by model",
           f"Mean absolute percentage error, pooled over {n} carrier-quarters, out of sample. "
           "Lower is better.")  # fmt: skip
    targets = [("rate_per_teu", "Revenue per TEU"), ("revenue", "Revenue")]
    top = max(m["pooled"]["mape"] for t, _ in targets for m in acc[t]["models"].values())
    shade = {"dl": c["accent"], "naive": c["naive"], "seasonal": c["seasonal"]}
    for k, (target, title) in enumerate(targets):
        ax = fig.add_axes([0.16 + k * 0.45, 0.14, 0.27, 0.62])
        rows = sorted((v["pooled"]["mape"], m) for m, v in acc[target]["models"].items())
        for j, (mape, model) in enumerate(rows):
            ax.barh(j, mape, height=0.55, color=shade[model])
            ax.text(mape + top * 0.02, j, f"{mape:.1f}%", va="center", fontsize=8.5,
                    color=c["ink"], fontweight="bold" if model == "dl" else "normal")  # fmt: skip
        ax.set_yticks(range(len(rows)), [MODELS[m] for _, m in rows])
        ax.set_xlim(0, top * 1.22)
        ax.set_ylim(len(rows) - 0.4, -0.6)
        ax.set_xticks([])
        ax.grid(False)
        ax.set_title(title, color=c["ink"], fontsize=9, fontweight="bold", pad=8)
        _axis(ax, c)
        ax.grid(False)
        ax.tick_params(axis="y", labelcolor=c["ink"], labelsize=8.5)
    return fig


def lead_lag(data, c):
    by_k = data["mechanism"]["lead_lag"]["by_k"]["pooled"]
    ks = sorted(int(k) for k in by_k)
    rows = [by_k[str(k)] for k in ks]
    peak = ks[max(range(len(ks)), key=lambda i: rows[i]["corr"])]
    word = "trails" if peak < 0 else "leads" if peak > 0 else "moves with"
    n = by_k[str(peak)]["n"]
    fig = Figure(figsize=(7.2, 3.6))
    _frame(fig, c, f"The freight index {word} the carriers",
           "Correlation of the quarterly freight change with carriers' revenue-per-TEU change "
           "k quarters later.\n"
           f"Pooled over carriers, 95% bootstrap intervals, n = {n} at the peak.")  # fmt: skip
    ax = fig.add_axes([LEFT, 0.2, RIGHT - LEFT + 0.06, 0.58])
    for k, r in zip(ks, rows, strict=True):
        ax.bar(k, r["corr"], width=0.6, color=c["accent"] if k == peak else c["band"])
        ax.plot([k, k], [r["low"], r["high"]], color=c["muted"], lw=1)
    ax.axhline(0, color=c["muted"], lw=0.8)
    ax.set_xticks(ks, [f"{k:+d}" if k else "0" for k in ks])
    ax.set_ylim(-1, 1)
    _axis(ax, c)
    ax.set_xlabel("k, quarters.  Negative: carriers move first.  Positive: freight moves first.",
                  color=c["muted"], fontsize=8)  # fmt: skip
    return fig


def _cum_paths(book):
    """Cumulative net return by trade, plus a quarter-block bootstrap band of the same path.

    Each draw resamples fiscal_period_end blocks with replacement and re-sorts them in time; the
    band at quarter slot j is the spread of cumulative return after the j-th drawn quarter, drawn
    at the date of the j-th real quarter's last entry.
    """
    book = book.sort_values(["entry_date", "carrier"], ignore_index=True)
    quarters = book.groupby("fiscal_period_end").agg(
        total=("net_ret", "sum"), last_entry=("entry_date", "max")
    )
    quarters = quarters.sort_values("last_entry")
    sums = quarters["total"].to_numpy()
    draws = np.random.default_rng(SEED).integers(0, len(sums), (N_BOOT, len(sums)))
    paths = np.cumsum(sums[np.sort(draws, axis=1)], axis=1)
    lo, hi = np.percentile(paths, [2.5, 97.5], axis=0)
    return book, quarters["last_entry"].to_numpy(), lo, hi


def backtest(data, c):
    book, qdates, lo, hi = _cum_paths(data["backtest"])
    s = data["summary"]
    fig = Figure(figsize=(7.2, 4.2))
    _frame(fig, c, "Backtest: cumulative return is not distinguishable from zero",
           f"Net return summed over {s['n_trades']} out-of-sample trades, equal size, "
           f"{s['assumptions']['cost_bps_per_side']} bps cost per side.")  # fmt: skip
    ax = fig.add_axes([LEFT, 0.12, RIGHT - LEFT, 0.66])
    ax.fill_between(qdates, lo * 100, hi * 100, color=c["band"], alpha=0.7, lw=0)
    ax.axhline(0, color=c["muted"], lw=0.8, zorder=2)
    cum = book["net_ret"].cumsum() * 100
    ax.plot(book["entry_date"], cum, color=c["accent"], lw=1.6, zorder=3)
    ax.yaxis.set_major_formatter(FuncFormatter(lambda v, _: f"{v:.0f}%"))
    ax.set_xlim(book["entry_date"].min(), book["entry_date"].max())
    _axis(ax, c)
    _end_labels(
        ax,
        [
            (cum.iloc[-1], f"{cum.iloc[-1]:.1f}%", c["accent"], True),
            (hi[-1] * 100, "95% band", c["muted"], False),
        ],
        gap=(ax.get_ylim()[1] - ax.get_ylim()[0]) * 0.06,
    )
    fig.text(0.04, 0.03, f"Band: quarter-block bootstrap of the cumulative path, {N_BOOT:,} draws, "
             f"seed {SEED}.", fontsize=7.5, color=c["muted"])  # fmt: skip
    return fig


def social_preview(data, path):
    c = THEMES["light"]
    fig = Figure(figsize=(12.8, 6.4), dpi=100)
    fig.patch.set_facecolor(c["bg"])
    fig.text(0.05, 0.9, "freight-implied-earnings", fontsize=34, fontweight="bold", color=c["ink"],
             va="top")  # fmt: skip
    fig.text(0.05, 0.775, "Nowcasting container carriers' revenue from public freight data",
             fontsize=16, color=c["muted"], va="top")  # fmt: skip
    ax = fig.add_axes([0.05, 0.1, 0.8, 0.55])
    _rate_panel(ax, c, _carrier(data), data, lw=1.8, label_size=11)
    ax.tick_params(labelsize=10)
    fig.savefig(path, dpi=100, facecolor=c["bg"], metadata={"Software": None})


FIGURES = {
    "nowcast-vs-actual": nowcast_vs_actual,
    "nowcast-grid": nowcast_grid,
    "error-by-model": error_by_model,
    "backtest": backtest,
    "lead-lag": lead_lag,
}


def main() -> None:
    mpl.rc_file(STYLE)
    OUT_DIR.mkdir(parents=True, exist_ok=True)
    data = _read()
    for theme, c in THEMES.items():
        for name, build in FIGURES.items():
            fig = build(data, c)
            fig.savefig(OUT_DIR / f"{name}-{theme}.svg", metadata={"Date": None},
                        transparent=theme == "dark")  # fmt: skip
            social_preview(data, OUT_DIR / "social-preview.png")
    print(f"wrote {OUT_DIR}")


if __name__ == "__main__":
    main()
