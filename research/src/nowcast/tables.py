"""Read and write the CSV tables passed between pipeline stages."""

import pandas as pd

from nowcast import config

DATE_COLUMNS = {
    "panel": ["fiscal_period_end", "report_date", "cutoff_date"],
    "nowcasts": ["fiscal_period_end", "cutoff_date"],
    "backtest": ["fiscal_period_end", "entry_date", "exit_date"],
}


def write(frame: pd.DataFrame, name: str) -> None:
    config.DERIVED_DIR.mkdir(parents=True, exist_ok=True)
    frame.to_csv(config.DERIVED_DIR / f"{name}.csv", index=False, date_format="%Y-%m-%d")


def read(name: str) -> pd.DataFrame:
    return pd.read_csv(config.DERIVED_DIR / f"{name}.csv", parse_dates=DATE_COLUMNS[name])
