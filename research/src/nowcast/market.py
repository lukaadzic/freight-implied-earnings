"""Daily carrier prices (Yahoo chart endpoint) and USD FX (FRED), both fetched by `make data`."""

import json
import time
import urllib.request
from datetime import UTC, datetime
from pathlib import Path

import pandas as pd

from nowcast.schemas import validate_prices

__all__ = [
    "COSCO_A",
    "LISTINGS",
    "fetch_fx",
    "fetch_prices",
    "find_jumps",
    "load_fx",
    "load_prices",
]

USER_AGENT = "freight-implied-earnings-research/0.1"
TIMEOUT = 30

# carrier -> (Yahoo symbol, quote currency)
LISTINGS = {
    "maersk": ("MAERSK-B.CO", "DKK"),
    "hapag-lloyd": ("HLAG.DE", "EUR"),
    "zim": ("ZIM", "USD"),
    "cosco": ("1919.HK", "HKD"),
}
# COSCO's Shanghai A share. The default is the H share, which has the longer daily history
# (2005 vs 2007); pass `LISTINGS | {"cosco": COSCO_A}` to load_prices to use the A share.
COSCO_A = ("601919.SS", "CNY")

# currency -> (FRED series, True when the series quotes units of currency per USD)
FX_SERIES = {
    "DKK": ("DEXDNUS", True),
    "EUR": ("DEXUSEU", False),
    "CNY": ("DEXCHUS", True),
    "HKD": ("DEXHKUS", True),
}

_YAHOO = (
    "https://query1.finance.yahoo.com/v8/finance/chart/{symbol}"
    "?period1=0&period2={end}&interval=1d&events=div,split"
)
_FRED = "https://fred.stlouisfed.org/graph/fredgraph.csv?id={series}"


def _get(url: str, headers: dict[str, str]) -> bytes:
    request = urllib.request.Request(url, headers=headers)
    for attempt in (0, 1):
        try:
            with urllib.request.urlopen(request, timeout=TIMEOUT) as response:
                return response.read()
        except OSError:
            if attempt:
                raise
            time.sleep(2)
    raise AssertionError("unreachable")


def fetch_prices(raw_dir: Path) -> None:
    """Download full daily history for every listing into `raw_dir/prices/<symbol>.json`."""
    out = Path(raw_dir) / "prices"
    out.mkdir(parents=True, exist_ok=True)
    end = int(datetime.now(UTC).timestamp())
    for symbol, _ in [*LISTINGS.values(), COSCO_A]:
        url = _YAHOO.format(symbol=symbol, end=end)
        (out / f"{symbol}.json").write_bytes(_get(url, {"User-Agent": USER_AGENT}))


def fetch_fx(raw_dir: Path) -> None:
    """Download each FRED series into `raw_dir/fx/<series>.csv`."""
    out = Path(raw_dir) / "fx"
    out.mkdir(parents=True, exist_ok=True)
    for series, _ in FX_SERIES.values():
        print(f"fetching {series} from FRED", flush=True)
        # FRED drops connections from custom User-Agents (tested), so urllib's default is used
        (out / f"{series}.csv").write_bytes(_get(_FRED.format(series=series), {}))


def load_fx(raw_dir: Path) -> pd.DataFrame:
    """USD per one unit of currency. FRED's "." missing markers are dropped, not filled."""
    frames = []
    for currency, (series, per_usd) in FX_SERIES.items():
        raw = pd.read_csv(Path(raw_dir) / "fx" / f"{series}.csv", na_values=["."])
        raw.columns = ["date", "rate"]
        raw = raw.dropna()
        frames.append(
            pd.DataFrame(
                {
                    "currency": currency,
                    "date": pd.to_datetime(raw["date"]),
                    "usd_per_unit": (1.0 / raw["rate"] if per_usd else raw["rate"]).astype(float),
                }
            )
        )
    return pd.concat(frames, ignore_index=True)


def _read_symbol(raw_dir: Path, symbol: str) -> pd.DataFrame:
    chart = json.loads((Path(raw_dir) / "prices" / f"{symbol}.json").read_text())["chart"]
    result = chart["result"][0]
    # timestamps are session opens; the exchange offset turns them into the local trading date
    offset = pd.Timedelta(seconds=result["meta"]["gmtoffset"])
    return pd.DataFrame(
        {
            "date": (pd.to_datetime(result["timestamp"], unit="s") + offset).normalize(),
            "adj_close_local": result["indicators"]["adjclose"][0]["adjclose"],
            "volume": result["indicators"]["quote"][0]["volume"],
        }
    )


def load_prices(
    raw_dir: Path, fx: pd.DataFrame, listings: dict[str, tuple[str, str]] | None = None
) -> pd.DataFrame:
    """Adjusted closes in USD, matching the prices contract in schemas.py.

    Each close uses the same-day FX rate. A day with no rate takes the most recent earlier one,
    never a later one, so it is not lookahead. Days with no close are absent, not filled.
    """
    frames = []
    for carrier, (symbol, currency) in (listings or LISTINGS).items():
        prices = _read_symbol(raw_dir, symbol).dropna(subset=["adj_close_local"])
        if currency == "USD":
            prices["usd_per_unit"] = 1.0
        else:
            rates = fx[fx["currency"] == currency][["date", "usd_per_unit"]].sort_values("date")
            prices = pd.merge_asof(prices.sort_values("date"), rates, on="date")
            prices = prices.dropna(subset=["usd_per_unit"])
        prices["adj_close_usd"] = (prices["adj_close_local"] * prices["usd_per_unit"]).astype(float)
        prices["carrier"] = carrier
        prices["volume"] = prices["volume"].astype(float)
        frames.append(prices[["carrier", "date", "adj_close_usd", "volume"]])
    df = pd.concat(frames, ignore_index=True).sort_values(["carrier", "date"], ignore_index=True)
    return validate_prices(df)


def find_jumps(prices: pd.DataFrame, threshold: float) -> pd.DataFrame:
    """Day-over-day adjusted-close moves beyond `threshold` (0.25 = 25%), for manual review."""
    df = prices.sort_values(["carrier", "date"])
    df = df.assign(ret=df.groupby("carrier")["adj_close_usd"].pct_change())
    return df[df["ret"].abs() > threshold][["carrier", "date", "adj_close_usd", "ret"]].reset_index(
        drop=True
    )
