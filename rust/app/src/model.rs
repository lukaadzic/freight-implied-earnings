//! Expanding-window nowcasts of revenue and rate per TEU, using only data public at each cutoff.
//! Mirrors `model.py`.

use crate::date::Date;
use crate::num;
use crate::panel::PanelRow;
use crate::table::{self, Table};

/// Monthly lags averaged into one feature, about one quarter.
pub const GROUP: usize = 3;

pub struct Nowcast {
    pub carrier: String,
    pub fiscal_period_end: Date,
    pub cutoff_date: Date,
    pub model: &'static str,
    pub revenue_pred_usd: f64,
    pub rate_per_teu_pred_usd: f64,
}

/// Positions of the carrier's rows already reported by the cutoff: the only data a model may
/// see.
pub fn information_set(panel: &[PanelRow], carrier: &str, cutoff: Date) -> Vec<usize> {
    (0..panel.len())
        .filter(|&i| panel[i].carrier == carrier && panel[i].report_date <= cutoff)
        .collect()
}

/// Each row's freight lags averaged in groups of `GROUP`.
pub fn features(row: &PanelRow) -> Vec<f64> {
    row.freight_lags
        .chunks(GROUP)
        .map(|g| num::sum(g) / GROUP as f64)
        .collect()
}

/// Standardize the columns of `x` (population std, 1 where it is 0), fit ridge on demeaned `y`
/// and predict at `x_new`.
pub fn ridge_predict(x: &[Vec<f64>], y: &[f64], x_new: &[f64], alpha: f64) -> f64 {
    let k = x_new.len();
    let column = |j: usize| x.iter().map(|row| row[j]).collect::<Vec<f64>>();
    let mut mean = vec![0.0; k];
    let mut std = vec![0.0; k];
    for j in 0..k {
        let col = column(j);
        mean[j] = num::mean(&col);
        let squares: Vec<f64> = col.iter().map(|v| (v - mean[j]) * (v - mean[j])).collect();
        std[j] = num::mean(&squares).sqrt();
        if std[j] == 0.0 {
            std[j] = 1.0;
        }
    }
    let z: Vec<Vec<f64>> = x
        .iter()
        .map(|row| (0..k).map(|j| (row[j] - mean[j]) / std[j]).collect())
        .collect();
    let y_mean = num::mean(y);
    let mut a = vec![vec![0.0; k]; k];
    let mut b = vec![0.0; k];
    for r in 0..k {
        for c in 0..k {
            a[r][c] = z.iter().map(|row| row[r] * row[c]).sum::<f64>();
        }
        a[r][r] += alpha;
        b[r] = z
            .iter()
            .zip(y)
            .map(|(row, yi)| row[r] * (yi - y_mean))
            .sum();
    }
    let beta = solve(a, b);
    y_mean
        + (0..k)
            .map(|j| (x_new[j] - mean[j]) / std[j] * beta[j])
            .sum::<f64>()
}

/// Gaussian elimination with partial pivoting, LAPACK `gesv` style, for the small ridge system.
fn solve(mut a: Vec<Vec<f64>>, mut b: Vec<f64>) -> Vec<f64> {
    let n = b.len();
    for col in 0..n {
        let pivot = (col..n)
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap_or(col);
        a.swap(col, pivot);
        b.swap(col, pivot);
        for row in col + 1..n {
            let factor = a[row][col] / a[col][col];
            for c in col..n {
                a[row][c] -= factor * a[col][c];
            }
            b[row] -= factor * b[col];
        }
    }
    let mut x = vec![0.0; n];
    for row in (0..n).rev() {
        let tail: f64 = (row + 1..n).map(|c| a[row][c] * x[c]).sum();
        x[row] = (b[row] - tail) / a[row][row];
    }
    x
}

/// pandas `date - DateOffset(years=1)`: the same day a year earlier, Feb 29 becoming Feb 28.
pub fn year_before(d: Date) -> Date {
    let (y, m, day) = d.ymd();
    let leap = |y: i32| (y % 4 == 0 && y % 100 != 0) || y % 400 == 0;
    let day = if m == 2 && day == 29 && !leap(y - 1) {
        28
    } else {
        day
    };
    Date::from_ymd(y - 1, m, day)
}

pub fn fit_predict(panel: &[PanelRow], min_train_quarters: usize, alpha: f64) -> Vec<Nowcast> {
    assert!(
        panel
            .first()
            .is_none_or(|r| r.freight_lags.len() % GROUP == 0),
        "max_lag_periods must be a multiple of {GROUP}"
    );
    let features: Vec<Vec<f64>> = panel.iter().map(features).collect();
    let mut out = Vec::new();
    for (t, row) in panel.iter().enumerate() {
        let known = information_set(panel, &row.carrier, row.cutoff_date);
        let year_ago_end = year_before(row.fiscal_period_end);
        let Some(&seasonal) = known
            .iter()
            .find(|&&i| panel[i].fiscal_period_end == year_ago_end)
        else {
            continue;
        };
        if known.len() < min_train_quarters {
            continue;
        }
        // np.argmax: the first row with the latest period end
        let latest = known.iter().copied().fold(known[0], |best, i| {
            if panel[i].fiscal_period_end > panel[best].fiscal_period_end {
                i
            } else {
                best
            }
        });
        let x: Vec<Vec<f64>> = known.iter().map(|&i| features[i].clone()).collect();
        let y: Vec<f64> = known.iter().map(|&i| panel[i].rate_per_teu_usd).collect();
        let dl_rate = ridge_predict(&x, &y, &features[t], alpha);
        for (model, rate, revenue) in [
            (
                "naive",
                panel[latest].rate_per_teu_usd,
                panel[latest].revenue_usd,
            ),
            (
                "seasonal",
                panel[seasonal].rate_per_teu_usd,
                panel[seasonal].revenue_usd,
            ),
            ("dl", dl_rate, dl_rate * panel[seasonal].volume_teu),
        ] {
            out.push(Nowcast {
                carrier: row.carrier.clone(),
                fiscal_period_end: row.fiscal_period_end,
                cutoff_date: row.cutoff_date,
                model,
                revenue_pred_usd: revenue,
                rate_per_teu_pred_usd: rate,
            });
        }
    }
    out
}

pub fn table(nowcasts: &[Nowcast]) -> Table {
    let header = [
        "carrier",
        "fiscal_period_end",
        "cutoff_date",
        "model",
        "revenue_pred_usd",
        "rate_per_teu_pred_usd",
    ];
    let mut t = Table::new(header.map(String::from).to_vec());
    for n in nowcasts {
        t.push(vec![
            n.carrier.clone(),
            n.fiscal_period_end.to_string(),
            n.cutoff_date.to_string(),
            n.model.to_string(),
            table::float(n.revenue_pred_usd),
            table::float(n.rate_per_teu_pred_usd),
        ]);
    }
    t
}

/// The `groupby(["model", "carrier"]).size().unstack("model")` table `model.py` prints.
pub fn counts(nowcasts: &[Nowcast]) -> String {
    let mut carriers: Vec<&str> = nowcasts.iter().map(|n| n.carrier.as_str()).collect();
    carriers.sort();
    carriers.dedup();
    let models = ["dl", "naive", "seasonal"];
    let count = |c: &str, m: &str| {
        nowcasts
            .iter()
            .filter(|n| n.carrier == c && n.model == m)
            .count()
            .to_string()
    };
    let label = carriers
        .iter()
        .map(|c| c.len())
        .max()
        .unwrap_or(0)
        .max("carrier".len());
    let widths: Vec<usize> = models
        .iter()
        .map(|m| {
            carriers
                .iter()
                .map(|c| count(c, m).len())
                .max()
                .unwrap_or(0)
                .max(m.len())
        })
        .collect();
    let mut lines = vec![format!("{:<label$}", "model")];
    for (m, w) in models.iter().zip(&widths) {
        lines[0].push_str(&format!("  {m:>w$}"));
    }
    lines.push(format!(
        "{:<label$}{}",
        "carrier",
        " ".repeat(widths.iter().map(|w| w + 2).sum())
    ));
    for c in &carriers {
        let mut line = format!("{c:<label$}");
        for (m, w) in models.iter().zip(&widths) {
            line.push_str(&format!("  {:>w$}", count(c, m)));
        }
        lines.push(line);
    }
    lines.join("\n")
}

/// `tables.read("nowcasts")`.
pub fn read_table() -> crate::data::Result<Vec<Nowcast>> {
    let path = std::path::Path::new(table::DERIVED_DIR).join("nowcasts.csv");
    let err = |e: &dyn std::fmt::Display| format!("{}: {e}", path.display());
    let mut reader = csv::Reader::from_path(&path).map_err(|e| err(&e))?;
    let mut out = Vec::new();
    for record in reader.records() {
        let r = record.map_err(|e| err(&e))?;
        let date =
            |i: usize| Date::parse(&r[i]).ok_or_else(|| err(&format!("bad date {:?}", &r[i])));
        let number = |i: usize| r[i].parse::<f64>().map_err(|e| err(&e));
        let model = ["dl", "naive", "seasonal"]
            .into_iter()
            .find(|m| *m == &r[3])
            .ok_or_else(|| err(&format!("unknown model {:?}", &r[3])))?;
        out.push(Nowcast {
            carrier: r[0].to_string(),
            fiscal_period_end: date(1)?,
            cutoff_date: date(2)?,
            model,
            revenue_pred_usd: number(4)?,
            rate_per_teu_pred_usd: number(5)?,
        });
    }
    Ok(out)
}
