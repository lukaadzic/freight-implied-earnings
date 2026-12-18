import pandas as pd
import pytest

from nowcast.freight import DEFAULT_SERIES
from nowcast.panel import build_panel

SERIES = DEFAULT_SERIES[0]
# a carrier with no closes falls back to weekdays; the calendar tests pass their own prices
NO_PRICES = pd.DataFrame(
    {"carrier": pd.Series(dtype=str), "date": pd.Series(dtype="datetime64[ns]")}
)


def freight_frame() -> pd.DataFrame:
    # monthly values 100, 101, ... each published 20 days after the month starts
    obs = pd.date_range("2019-01-01", "2021-12-01", freq="MS")
    return pd.DataFrame(
        {
            "index_id": SERIES,
            "obs_date": obs,
            "pub_date": obs + pd.Timedelta(days=20),
            "value": [100.0 + i for i in range(len(obs))],
        }
    )


def fundamentals_frame(rows: list[tuple]) -> pd.DataFrame:
    """rows: (carrier, fiscal_period_end, report_date, revenue_usd, volume_teu)"""
    df = pd.DataFrame(
        rows, columns=["carrier", "fiscal_period_end", "report_date", "revenue_usd", "volume_teu"]
    )
    for column in ["fiscal_period_end", "report_date"]:
        df[column] = pd.to_datetime(df[column])
    return df


MAERSK = ("maersk", "2020-06-30", "2020-08-06", 1000.0, 100.0)


def test_row_has_rate_targets_and_lags_known_at_cutoff():
    panel = build_panel(
        5, 3, fundamentals=fundamentals_frame([MAERSK]), freight=freight_frame(), prices=NO_PRICES
    )
    row = panel.iloc[0]
    # cutoff is 2020-07-30; June's obs (index 17) is published 2020-06-21, July's on 2020-07-21
    assert row["cutoff_date"] == pd.Timestamp("2020-07-30")
    assert row["rate_per_teu_usd"] == 10.0
    assert (row["revenue_usd"], row["volume_teu"]) == (1000.0, 100.0)
    assert [row[f"freight_lag_{i}"] for i in range(3)] == [118.0, 117.0, 116.0]


def test_cutoff_counts_business_days():
    monday = ("maersk", "2020-06-30", "2020-08-10", 1000.0, 100.0)
    panel = build_panel(
        1, 1, fundamentals=fundamentals_frame([monday]), freight=freight_frame(), prices=NO_PRICES
    )
    assert panel.iloc[0]["cutoff_date"] == pd.Timestamp("2020-08-07")


def test_observation_published_after_cutoff_never_reaches_features():
    fundamentals = fundamentals_frame([MAERSK])
    freight = freight_frame()
    before = build_panel(5, 2, fundamentals=fundamentals, freight=freight, prices=NO_PRICES).iloc[0]
    latest = freight[freight["pub_date"] <= before["cutoff_date"]].iloc[-1]
    late = freight.assign(
        pub_date=freight["pub_date"]
        + (before["cutoff_date"] + pd.Timedelta(days=1) - latest["pub_date"])
    )
    after = build_panel(5, 2, fundamentals=fundamentals, freight=late, prices=NO_PRICES).iloc[0]
    assert before["freight_lag_0"] == latest["value"]
    assert after["freight_lag_0"] == before["freight_lag_1"]
    assert latest["value"] not in [after["freight_lag_0"], after["freight_lag_1"]]


def test_every_lag_comes_from_an_observation_published_by_the_cutoff():
    freight = freight_frame()
    fundamentals = fundamentals_frame(
        [MAERSK, ("maersk", "2020-09-30", "2020-11-05", 1100.0, 100.0)]
    )
    panel = build_panel(5, 4, fundamentals=fundamentals, freight=freight, prices=NO_PRICES)
    assert len(panel) == 2
    for _, row in panel.iterrows():
        used = freight[freight["value"].isin([row[f"freight_lag_{i}"] for i in range(4)])]
        assert len(used) == 4
        assert (used["pub_date"] <= row["cutoff_date"]).all()


def test_rows_without_enough_published_history_are_dropped():
    early = ("maersk", "2019-03-31", "2019-04-30", 1000.0, 100.0)
    # the 2019-04-23 cutoff sees four observations: Jan to Apr, published on the 21st of each month
    fundamentals = fundamentals_frame([early, MAERSK])
    assert (
        len(build_panel(5, 4, fundamentals=fundamentals, freight=freight_frame(), prices=NO_PRICES))
        == 2
    )
    panel = build_panel(5, 5, fundamentals=fundamentals, freight=freight_frame(), prices=NO_PRICES)
    assert panel["fiscal_period_end"].tolist() == [pd.Timestamp("2020-06-30")]


def test_cosco_rows_before_2018q3_are_dropped():
    freight = freight_frame()
    cosco = [
        ("cosco", "2018-06-30", "2020-08-06", 1000.0, 100.0),
        ("cosco", "2018-09-30", "2020-08-06", 1000.0, 100.0),
        ("maersk", "2018-06-30", "2020-08-06", 1000.0, 100.0),
    ]
    panel = build_panel(
        5, 2, fundamentals=fundamentals_frame(cosco), freight=freight, prices=NO_PRICES
    )
    assert panel["carrier"].tolist() == ["cosco", "maersk"]
    assert panel["fiscal_period_end"].tolist() == [
        pd.Timestamp("2018-09-30"),
        pd.Timestamp("2018-06-30"),
    ]


@pytest.mark.parametrize("revenue, volume", [(1000.0, None), (None, 100.0), (1000.0, 0.0)])
def test_rows_with_missing_revenue_or_volume_are_dropped(revenue, volume):
    bad = ("maersk", "2020-03-31", "2020-05-07", revenue, volume)
    panel = build_panel(
        5,
        2,
        fundamentals=fundamentals_frame([bad, MAERSK]),
        freight=freight_frame(),
        prices=NO_PRICES,
    )
    assert panel["fiscal_period_end"].tolist() == [pd.Timestamp("2020-06-30")]


def closes(carrier: str, start: str, end: str, holidays: tuple[str, ...] = ()) -> pd.DataFrame:
    """One close per weekday from start to end, except the given exchange holidays."""
    days = pd.bdate_range(start, end)
    days = days[~days.isin(pd.to_datetime(list(holidays)))]
    return pd.DataFrame({"carrier": carrier, "date": days, "adj_close_usd": 1.0, "volume": 1.0})


def freight_published_on(day: str) -> pd.DataFrame:
    """freight_frame, except July 2020's print (value 118) is published on `day`."""
    freight = freight_frame()
    july = freight["obs_date"] == pd.Timestamp("2020-07-01")
    freight.loc[july, "pub_date"] = pd.Timestamp(day)
    return freight


# MAERSK reports Thu 2020-08-06; five weekdays back is Thu 2020-07-30
@pytest.mark.parametrize(
    ("holidays", "cutoff", "lag_0"),
    [
        ((), "2020-07-30", 118.0),
        (("2020-08-03",), "2020-07-29", 117.0),  # holiday inside the window: one day earlier
        (("2020-07-27",), "2020-07-30", 118.0),  # holiday before the window: no change
    ],
)
def test_cutoff_counts_the_listings_own_trading_days(holidays, cutoff, lag_0):
    prices = closes("maersk", "2020-06-01", "2020-08-31", holidays)
    panel = build_panel(
        5,
        2,
        fundamentals=fundamentals_frame([MAERSK]),
        freight=freight_published_on("2020-07-30"),
        prices=prices,
    )
    row = panel.iloc[0]
    assert row["cutoff_date"] == pd.Timestamp(cutoff)
    # a print published on the weekday cutoff only counts when that day is still the cutoff
    assert row["freight_lag_0"] == lag_0


def test_each_carrier_uses_its_own_exchange():
    hapag = ("hapag-lloyd", "2020-06-30", "2020-08-06", 1000.0, 100.0)
    prices = pd.concat(
        [
            closes("maersk", "2020-06-01", "2020-08-31", ("2020-08-03",)),
            closes("hapag-lloyd", "2020-06-01", "2020-08-31"),
        ]
    )
    panel = build_panel(
        5,
        1,
        fundamentals=fundamentals_frame([MAERSK, hapag]),
        freight=freight_frame(),
        prices=prices,
    )
    cutoffs = dict(zip(panel["carrier"], panel["cutoff_date"], strict=True))
    assert cutoffs == {
        "hapag-lloyd": pd.Timestamp("2020-07-30"),
        "maersk": pd.Timestamp("2020-07-29"),
    }


@pytest.mark.parametrize(
    ("start", "end"),
    [
        ("2020-08-03", "2020-08-31"),  # listed after the window opened
        ("2020-06-01", "2020-08-05"),  # closes fetched only up to the day before results
    ],
)
def test_weekdays_stand_in_where_closes_dont_cover_the_window(start, end):
    prices = closes("maersk", start, end, ("2020-07-31",))
    panel = build_panel(
        5, 1, fundamentals=fundamentals_frame([MAERSK]), freight=freight_frame(), prices=prices
    )
    assert panel.iloc[0]["cutoff_date"] == pd.Timestamp("2020-07-30")
