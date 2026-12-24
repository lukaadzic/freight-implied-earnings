//! statsmodels `OLS(y, x).fit(cov_type=...)` for the two covariance types the pipeline uses.

use crate::stats;

pub enum Cov<'a> {
    /// `cov_type="cluster"` with its default small-sample correction, `groups` as codes.
    Cluster(&'a [usize]),
    /// `cov_type="HAC"`, Bartlett kernel, no correction (statsmodels' defaults).
    Hac(usize),
}

pub struct Fit {
    pub params: Vec<f64>,
    pub bse: Vec<f64>,
}

impl Fit {
    pub fn t(&self, j: usize) -> f64 {
        self.params[j] / self.bse[j]
    }

    /// Two-sided p-value. statsmodels uses the normal, not t, for robust covariances.
    pub fn p(&self, j: usize) -> f64 {
        2.0 * stats::norm_sf(self.t(j).abs())
    }
}

/// Inverse of a small symmetric positive definite matrix, Gauss-Jordan.
fn inverse(mut a: Vec<Vec<f64>>) -> Vec<Vec<f64>> {
    let k = a.len();
    let mut inv: Vec<Vec<f64>> = (0..k)
        .map(|i| (0..k).map(|j| f64::from(u8::from(i == j))).collect())
        .collect();
    for col in 0..k {
        let pivot = (col..k)
            .max_by(|&i, &j| a[i][col].abs().total_cmp(&a[j][col].abs()))
            .unwrap_or(col);
        a.swap(col, pivot);
        inv.swap(col, pivot);
        let d = a[col][col];
        for c in 0..k {
            a[col][c] /= d;
            inv[col][c] /= d;
        }
        for row in 0..k {
            if row != col {
                let f = a[row][col];
                for c in 0..k {
                    a[row][c] -= f * a[col][c];
                    inv[row][c] -= f * inv[col][c];
                }
            }
        }
    }
    inv
}

fn outer_add(s: &mut [Vec<f64>], a: &[f64], b: &[f64], w: f64) {
    for (r, ar) in a.iter().enumerate() {
        for (c, bc) in b.iter().enumerate() {
            s[r][c] += w * ar * bc;
        }
    }
}

pub fn fit(y: &[f64], x: &[Vec<f64>], cov: Cov) -> Fit {
    let (n, k) = (y.len(), x[0].len());
    let mut xtx = vec![vec![0.0; k]; k];
    let mut xty = vec![0.0; k];
    for (row, yi) in x.iter().zip(y) {
        outer_add(&mut xtx, row, row, 1.0);
        for j in 0..k {
            xty[j] += row[j] * yi;
        }
    }
    let hinv = inverse(xtx);
    let params: Vec<f64> = (0..k)
        .map(|r| (0..k).map(|c| hinv[r][c] * xty[c]).sum())
        .collect();
    let xu: Vec<Vec<f64>> = x
        .iter()
        .zip(y)
        .map(|(row, yi)| {
            let fitted: f64 = row.iter().zip(&params).map(|(a, b)| a * b).sum();
            row.iter().map(|v| v * (yi - fitted)).collect()
        })
        .collect();

    let mut s = vec![vec![0.0; k]; k];
    let scale = match cov {
        Cov::Cluster(groups) => {
            let n_groups = groups.iter().max().map_or(0, |g| g + 1);
            let mut sums = vec![vec![0.0; k]; n_groups];
            for (g, row) in groups.iter().zip(&xu) {
                for j in 0..k {
                    sums[*g][j] += row[j];
                }
            }
            for g in &sums {
                outer_add(&mut s, g, g, 1.0);
            }
            let (g, n, k) = (n_groups as f64, n as f64, k as f64);
            g / (g - 1.0) * ((n - 1.0) / (n - k))
        }
        Cov::Hac(lags) => {
            for row in &xu {
                outer_add(&mut s, row, row, 1.0);
            }
            for lag in 1..=lags {
                let w = 1.0 - lag as f64 / (lags as f64 + 1.0);
                for i in lag..n {
                    outer_add(&mut s, &xu[i], &xu[i - lag], w);
                    outer_add(&mut s, &xu[i - lag], &xu[i], w);
                }
            }
            1.0
        }
    };
    let bse = (0..k)
        .map(|j| {
            let v: f64 = (0..k)
                .flat_map(|a| (0..k).map(move |b| (a, b)))
                .map(|(a, b)| hinv[j][a] * s[a][b] * hinv[j][b])
                .sum();
            (v * scale).sqrt()
        })
        .collect();
    Fit { params, bse }
}
