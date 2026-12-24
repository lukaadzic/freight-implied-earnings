//! Pre-earnings long/short backtest: trade the dl-vs-seasonal revenue surprise against peers.
//! Mirrors `backtest.py`.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::data::Price;
use crate::date::Date;
use crate::json::float;
use crate::model::Nowcast;
use crate::ols::{self, Cov};
use crate::panel::PanelRow;
use crate::rng::Rng;
use crate::table::{self, Table};
use crate::{config, num, stats};

/// docs/decisions.md: ZIM trades on or after 2026-02-16 are excluded (Hapag-Lloyd cash offer),
/// as trades and as a benchmark peer.
fn zim_deal_date() -> Date {
    Date::from_ymd(2026, 2, 16)
}

pub struct Trade {
    pub carrier: String,
    pub fiscal_period_end: Date,
    pub signal: f64,
    pub position: i32,
    pub entry_date: Date,
    pub exit_date: Date,
    pub gross_ret: f64,
    pub net_ret: f64,
}

/// One carrier's closes, in date order.
fn quotes<'a>(prices: &'a [Price], carrier: &str) -> Vec<&'a Price> {
    prices.iter().filter(|p| p.carrier == carrier).collect()
}

/// The first close strictly after `day`.
fn first_after<'a>(quotes: &[&'a Price], day: Date) -> Option<&'a Price> {
    quotes
        .get(quotes.partition_point(|p| p.date <= day))
        .copied()
}

/// The last close on or before `day`.
fn last_on_or_before<'a>(quotes: &[&'a Price], day: Date) -> Option<&'a Price> {
    quotes
        .partition_point(|p| p.date <= day)
        .checked_sub(1)
        .map(|i| quotes[i])
}

pub fn trades(nowcasts: &[Nowcast], panel: &[PanelRow], prices: &[Price]) -> Vec<Trade> {
    let mut carriers: Vec<&str> = prices.iter().map(|p| p.carrier).collect();
    carriers.dedup(); // prices are sorted by carrier, so this is `unique()` order
    let by_carrier: BTreeMap<&str, Vec<&Price>> =
        carriers.iter().map(|&c| (c, quotes(prices, c))).collect();
    let none = Vec::new();
    let closes = |c: &str| by_carrier.get(c).unwrap_or(&none);

    let mut pred: BTreeMap<(&str, Date), BTreeMap<&str, f64>> = BTreeMap::new();
    for n in nowcasts {
        pred.entry((&n.carrier, n.fiscal_period_end))
            .or_default()
            .insert(n.model, n.revenue_pred_usd);
    }
    let deal = zim_deal_date();
    let cost = 2.0 * f64::from(config::COST_BPS_PER_SIDE) / 10_000.0;
    let mut out = Vec::new();
    for ((carrier, end), models) in pred {
        let (Some(dl), Some(seasonal)) = (models.get("dl"), models.get("seasonal")) else {
            continue;
        };
        let Some(row) = panel
            .iter()
            .find(|p| p.carrier == carrier && p.fiscal_period_end == end)
        else {
            continue;
        };
        let signal = (dl - seasonal) / seasonal;
        if signal == 0.0 || signal.is_nan() {
            continue;
        }
        let position = if signal > 0.0 { 1 } else { -1 };
        let own = closes(carrier);
        let (Some(entry), Some(exit)) = (
            first_after(own, row.cutoff_date),
            first_after(own, row.report_date),
        ) else {
            continue;
        };
        if carrier == "zim" && entry.date >= deal {
            continue;
        }
        // equal-weight mean return of the other carriers, each at its last close on or before
        let peer_rets: Vec<f64> = carriers
            .iter()
            .filter(|&&peer| peer != carrier && (peer != "zim" || entry.date < deal))
            .filter_map(|&peer| {
                let q = closes(peer);
                let a = last_on_or_before(q, entry.date)?;
                let b = last_on_or_before(q, exit.date)?;
                Some(b.adj_close_usd / a.adj_close_usd - 1.0)
            })
            .collect();
        if peer_rets.is_empty() {
            continue;
        }
        let bench = stats::kahan_mean(&peer_rets);
        let excess = exit.adj_close_usd / entry.adj_close_usd - 1.0 - bench;
        let gross = f64::from(position) * excess;
        out.push(Trade {
            carrier: carrier.to_string(),
            fiscal_period_end: end,
            signal,
            position,
            entry_date: entry.date,
            exit_date: exit.date,
            gross_ret: gross,
            net_ret: gross - cost,
        });
    }
    out
}

pub fn table(book: &[Trade]) -> Table {
    let header = [
        "carrier",
        "fiscal_period_end",
        "signal",
        "position",
        "entry_date",
        "exit_date",
        "gross_ret",
        "net_ret",
    ];
    let mut t = Table::new(header.map(String::from).to_vec());
    for b in book {
        t.push(vec![
            b.carrier.clone(),
            b.fiscal_period_end.to_string(),
            table::float(b.signal),
            b.position.to_string(),
            b.entry_date.to_string(),
            b.exit_date.to_string(),
            table::float(b.gross_ret),
            table::float(b.net_ret),
        ]);
    }
    t
}

/// Standard errors cluster on fiscal_period_end; the bootstrap resamples whole quarters.
pub fn summarize(book: &[Trade], n_boot: usize, seed: u32) -> Value {
    let n = book.len();
    // `factorize`: codes in order of first appearance
    let mut seen: Vec<Date> = Vec::new();
    let groups: Vec<usize> = book
        .iter()
        .map(|b| {
            seen.iter()
                .position(|d| *d == b.fiscal_period_end)
                .unwrap_or_else(|| {
                    seen.push(b.fiscal_period_end);
                    seen.len() - 1
                })
        })
        .collect();
    let net: Vec<f64> = book.iter().map(|b| b.net_ret).collect();
    let gross: Vec<f64> = book.iter().map(|b| b.gross_ret).collect();
    let ones = vec![vec![1.0]; n];
    let mean_fit = ols::fit(&net, &ones, Cov::Cluster(&groups));

    // groupby(fiscal_period_end) sum and count: sorted keys, Kahan sums in row order
    let mut blocks: BTreeMap<Date, Vec<f64>> = BTreeMap::new();
    for b in book {
        blocks
            .entry(b.fiscal_period_end)
            .or_default()
            .push(b.net_ret);
    }
    let sums: Vec<f64> = blocks.values().map(|v| stats::kahan_sum(v)).collect();
    let counts: Vec<usize> = blocks.values().map(Vec::len).collect();
    let nb = blocks.len();
    let draws = Rng::new(seed).integers(nb, n_boot * nb);
    let means: Vec<f64> = draws
        .chunks(nb)
        .map(|d| {
            let s: Vec<f64> = d.iter().map(|&i| sums[i]).collect();
            num::sum(&s) / d.iter().map(|&i| counts[i]).sum::<usize>() as f64
        })
        .collect();

    // gross_ret = position * excess, so dividing by position recovers the unsigned excess return
    let excess: Vec<f64> = book
        .iter()
        .map(|b| b.gross_ret / f64::from(b.position))
        .collect();
    let x: Vec<Vec<f64>> = book.iter().map(|b| vec![1.0, b.signal]).collect();
    let slope_fit = ols::fit(&excess, &x, Cov::Cluster(&groups));
    let hits = net.iter().filter(|&&r| r > 0.0).count();
    json!({
        "assumptions": {
            "cost_bps_per_side": config::COST_BPS_PER_SIDE,
            "window": "enter at first close after cutoff_date, exit at first close after \
                report_date, vs equal-weight mean of the other carriers",
            "sample": "out of sample",
        },
        "n_trades": n,
        "n_quarters": nb,
        "hit_rate": {"value": float(hits as f64 / n as f64), "n": n},
        "mean_net_ret": {"value": float(num::mean(&net)), "n": n},
        "mean_gross_ret": {"value": float(num::mean(&gross)), "n": n},
        "t_stat_net_ret": {"value": float(mean_fit.t(0)), "n": n},
        "boot_ci95_net_ret": {
            "low": float(stats::percentile(&means, 2.5)),
            "high": float(stats::percentile(&means, 97.5)),
            "n": n,
            "n_boot": n_boot,
            "seed": seed,
        },
        "excess_on_signal": {
            "slope": float(slope_fit.params[1]),
            "t": float(slope_fit.t(1)),
            "p": float(slope_fit.p(1)),
            "n": n,
        },
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12
    }

    fn fpe() -> Date {
        Date::from_ymd(2025, 3, 31)
    }

    fn day(s: &str) -> Date {
        Date::parse(s).unwrap()
    }

    /// rows: (carrier, seasonal, dl, cutoff, report) -> nowcasts and panel rows.
    fn make_inputs(rows: &[(&str, f64, f64, &str, &str)]) -> (Vec<Nowcast>, Vec<PanelRow>) {
        let (mut nowcasts, mut panel) = (Vec::new(), Vec::new());
        for &(carrier, seasonal, dl, cutoff, report) in rows {
            for (model, pred) in [("seasonal", seasonal), ("dl", dl)] {
                nowcasts.push(Nowcast {
                    carrier: carrier.into(),
                    fiscal_period_end: fpe(),
                    cutoff_date: day(cutoff),
                    model,
                    revenue_pred_usd: pred,
                    rate_per_teu_pred_usd: 1.0,
                });
            }
            panel.push(PanelRow {
                carrier: carrier.into(),
                fiscal_period_end: fpe(),
                report_date: day(report),
                cutoff_date: day(cutoff),
                rate_per_teu_usd: 0.0,
                revenue_usd: 0.0,
                volume_teu: 0.0,
                freight_lags: Vec::new(),
            });
        }
        (nowcasts, panel)
    }

    /// series: carrier -> [(date, close)], each in date order.
    fn make_prices(series: &[(&'static str, Vec<(String, f64)>)]) -> Vec<Price> {
        series
            .iter()
            .flat_map(|(carrier, s)| {
                s.iter().map(|(d, px)| Price {
                    carrier,
                    date: day(d),
                    adj_close_usd: *px,
                })
            })
            .collect()
    }

    // 2025-03-03 is a Monday; cutoff Wed 03-05 (trading day), report Mon 03-10
    const DAYS: [&str; 6] = [
        "2025-03-04",
        "2025-03-05",
        "2025-03-06",
        "2025-03-07",
        "2025-03-10",
        "2025-03-11",
    ];

    fn on_days(closes: [f64; 6]) -> Vec<(String, f64)> {
        DAYS.iter().map(|d| d.to_string()).zip(closes).collect()
    }

    /// pandas `bdate_range(start, end)`, inclusive.
    fn weekdays(start: &str, end: &str) -> Vec<String> {
        (day(start).0..=day(end).0)
            .map(Date)
            .filter(|d| d.is_weekday())
            .map(|d| d.to_string())
            .collect()
    }

    fn two_carriers() -> Vec<Trade> {
        let (nowcasts, panel) = make_inputs(&[
            ("a", 100.0, 110.0, "2025-03-05", "2025-03-10"),
            ("b", 100.0, 90.0, "2025-03-05", "2025-03-10"),
        ]);
        let prices = make_prices(&[
            ("a", on_days([10.0, 10.0, 10.0, 10.0, 10.0, 11.0])),
            ("b", on_days([20.0, 20.0, 20.0, 20.0, 20.0, 19.0])),
        ]);
        trades(&nowcasts, &panel, &prices)
    }

    #[test]
    fn toy_return_math() {
        let out = two_carriers();
        let (a, b) = (&out[0], &out[1]);
        assert_eq!((a.carrier.as_str(), b.carrier.as_str()), ("a", "b"));
        // a: entry 03-06 close 10, exit 03-11 close 11 -> +10%; b: 20 -> 19 -> -5%
        assert!(close(a.signal, 0.10));
        assert!(close(b.signal, -0.10));
        assert_eq!(a.position, 1);
        assert_eq!(b.position, -1);
        assert!(close(a.gross_ret, 0.10 - (-0.05)));
        assert!(close(b.gross_ret, -(-0.05 - 0.10)));
        assert_eq!(a.entry_date, day("2025-03-06"));
        assert_eq!(a.exit_date, day("2025-03-11"));
    }

    #[test]
    fn costs_subtract_two_sides() {
        // COST_BPS_PER_SIDE is 25: 25 bps on entry plus 25 on exit
        for t in two_carriers() {
            assert!(close(t.gross_ret - t.net_ret, 0.005));
        }
    }

    #[test]
    fn trade_dates_strictly_after_cutoff_and_report() {
        // a trading day, then a Saturday
        for (cutoff, entry) in [("2025-03-05", "2025-03-06"), ("2025-03-08", "2025-03-10")] {
            let (nowcasts, panel) = make_inputs(&[
                ("a", 100.0, 110.0, cutoff, "2025-03-10"),
                ("b", 100.0, 90.0, cutoff, "2025-03-10"),
            ]);
            let prices = make_prices(&[("a", on_days([10.0; 6])), ("b", on_days([20.0; 6]))]);
            let out = trades(&nowcasts, &panel, &prices);
            assert_eq!(out.len(), 2);
            for t in &out {
                assert!(t.entry_date > day(cutoff));
                assert!(t.exit_date > day("2025-03-10"));
                assert_eq!(t.entry_date, day(entry));
            }
        }
    }

    #[test]
    fn benchmark_uses_last_close_on_or_before_for_holiday_peer() {
        let (nowcasts, panel) = make_inputs(&[
            ("a", 100.0, 110.0, "2025-03-05", "2025-03-10"),
            ("b", 100.0, 100.0, "2025-03-05", "2025-03-10"),
        ]);
        // b is closed on the entry day 03-06 and trades 03-05 at 20; exit 03-11 at 22
        let b = [
            ("2025-03-04", 18.0),
            ("2025-03-05", 20.0),
            ("2025-03-07", 21.0),
            ("2025-03-10", 21.0),
            ("2025-03-11", 22.0),
        ];
        let prices = make_prices(&[
            ("a", on_days([10.0; 6])),
            ("b", b.iter().map(|&(d, px)| (d.to_string(), px)).collect()),
        ]);
        let out = trades(&nowcasts, &panel, &prices);
        // b has zero signal so only a trades; benchmark = b from 03-05 close (20) to 03-11 (22) = +10%
        assert_eq!(out.len(), 1);
        assert!(close(out[0].gross_ret, 0.0 - 0.10));
    }

    #[test]
    fn zero_signal_makes_no_trade() {
        let (nowcasts, panel) = make_inputs(&[
            ("a", 100.0, 100.0, "2025-03-05", "2025-03-10"),
            ("b", 100.0, 90.0, "2025-03-05", "2025-03-10"),
        ]);
        let prices = make_prices(&[("a", on_days([10.0; 6])), ("b", on_days([20.0; 6]))]);
        let carriers: Vec<String> = trades(&nowcasts, &panel, &prices)
            .into_iter()
            .map(|t| t.carrier)
            .collect();
        assert_eq!(carriers, ["b"]);
    }

    #[test]
    fn zim_excluded_from_deal_date() {
        // entry Fri 02-13 is kept, entry Mon 02-16 is not
        for (cutoff, kept) in [("2026-02-12", true), ("2026-02-13", false)] {
            let (nowcasts, panel) = make_inputs(&[("zim", 100.0, 110.0, cutoff, "2026-02-19")]);
            let days = weekdays("2026-02-09", "2026-02-24");
            let flat = |px: f64| days.iter().map(|d| (d.clone(), px)).collect();
            let prices = make_prices(&[("zim", flat(10.0)), ("a", flat(20.0))]);
            assert_eq!(!trades(&nowcasts, &panel, &prices).is_empty(), kept);
        }
    }

    #[test]
    fn zim_not_a_peer_after_deal_date() {
        // entry 02-16
        let (nowcasts, panel) = make_inputs(&[("a", 100.0, 110.0, "2026-02-13", "2026-02-19")]);
        let days = weekdays("2026-02-09", "2026-02-24");
        let exit_day = "2026-02-20";
        let flat = |px: f64| days.iter().map(|d| (d.clone(), px)).collect();
        let b = days
            .iter()
            .map(|d| (d.clone(), if d.as_str() >= exit_day { 22.0 } else { 20.0 }))
            .collect();
        let prices = make_prices(&[("a", flat(10.0)), ("b", b), ("zim", flat(10.0))]);
        // b +10%; zim 0% would pull the basket to +5%
        assert!(close(
            trades(&nowcasts, &panel, &prices)[0].gross_ret,
            -0.10
        ));
    }

    #[test]
    fn bootstrap_deterministic_for_fixed_seed() {
        // fixed stand-ins for the Python test's rng.normal draws
        let signal = [
            0.35, -1.2, 0.8, 0.05, -0.4, 1.6, -0.9, 0.2, 1.1, -0.3, 0.6, -1.5,
        ];
        let gross = [
            0.04, -0.03, 0.07, 0.01, -0.06, 0.09, 0.02, -0.01, 0.05, 0.03, -0.04, 0.06,
        ];
        let quarters =
            [(3, 31), (6, 30), (9, 30), (12, 31)].map(|(m, d)| Date::from_ymd(2024, m, d));
        let book: Vec<Trade> = (0..12)
            .map(|i| Trade {
                carrier: ["a", "b", "c"][i / 4].into(),
                fiscal_period_end: quarters[i % 4],
                signal: signal[i],
                position: 1,
                entry_date: quarters[i % 4],
                exit_date: quarters[i % 4],
                gross_ret: gross[i],
                net_ret: gross[i] - 0.005,
            })
            .collect();
        let first = summarize(&book, 200, 3);
        let again = summarize(&book, 200, 3);
        assert_eq!(first, again);
        assert_eq!(first["n_trades"], 12);
        assert_eq!(first["n_quarters"], 4);
        let mean = first["mean_net_ret"]["value"].as_f64().unwrap();
        assert!(first["boot_ci95_net_ret"]["low"].as_f64().unwrap() < mean);
        assert!(first["boot_ci95_net_ret"]["high"].as_f64().unwrap() > mean);
    }
}
