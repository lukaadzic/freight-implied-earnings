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
