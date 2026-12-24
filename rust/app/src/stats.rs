//! The few statistics the pipeline needs from scipy and pandas, accurate to ~1e-14 relative.

/// ln Γ(x) for x > 0, Lanczos (g = 7, n = 9).
fn ln_gamma(x: f64) -> f64 {
    const G: [f64; 9] = [
        0.999_999_999_999_809_9,
        676.520_368_121_885_1,
        -1_259.139_216_722_402_8,
        771.323_428_777_653_1,
        -176.615_029_162_140_6,
        12.507_343_278_686_905,
        -0.138_571_095_265_720_12,
        9.984_369_578_019_572e-6,
        1.505_632_735_149_311_6e-7,
    ];
    if x < 0.5 {
        let pi = std::f64::consts::PI;
        return (pi / (pi * x).sin()).ln() - ln_gamma(1.0 - x);
    }
    let x = x - 1.0;
    let mut a = G[0];
    let t = x + 7.5;
    for (i, g) in G.iter().enumerate().skip(1) {
        a += g / (x + i as f64);
    }
    0.5 * (2.0 * std::f64::consts::PI).ln() + (x + 0.5) * t.ln() - t + a.ln()
}

/// Continued fraction for the incomplete beta (modified Lentz).
fn beta_cf(a: f64, b: f64, x: f64) -> f64 {
    const TINY: f64 = 1e-300;
    let (qab, qap, qam) = (a + b, a + 1.0, a - 1.0);
    let mut c = 1.0;
    let mut d = 1.0 - qab * x / qap;
    d = 1.0 / if d.abs() < TINY { TINY } else { d };
    let mut h = d;
    for m in 1..=1000 {
        let m = f64::from(m);
        let m2 = 2.0 * m;
        for aa in [
            m * (b - m) * x / ((qam + m2) * (a + m2)),
            -(a + m) * (qab + m) * x / ((a + m2) * (qap + m2)),
        ] {
            d = 1.0 + aa * d;
            d = 1.0 / if d.abs() < TINY { TINY } else { d };
            c = 1.0 + aa / c;
            if c.abs() < TINY {
                c = TINY;
            }
            h *= d * c;
            if (d * c - 1.0).abs() < 1e-16 {
                return h;
            }
        }
    }
    h
}

/// Regularized incomplete beta I_x(a, b), taking 1 - x as well so callers avoid cancellation.
fn beta_reg(a: f64, b: f64, x: f64, one_minus_x: f64) -> f64 {
    if x <= 0.0 {
        return 0.0;
    }
    if one_minus_x <= 0.0 {
        return 1.0;
    }
    let front =
        (ln_gamma(a + b) - ln_gamma(a) - ln_gamma(b) + a * x.ln() + b * one_minus_x.ln()).exp();
    if x < (a + 1.0) / (a + b + 2.0) {
        front * beta_cf(a, b, x) / a
    } else {
        1.0 - front * beta_cf(b, a, one_minus_x) / b
    }
}

/// scipy `stats.t.sf(t, df)`: P(T > t) for Student's t with `df` degrees of freedom.
pub fn t_sf(t: f64, df: f64) -> f64 {
    let t2 = t * t;
    let tail = 0.5 * beta_reg(df / 2.0, 0.5, df / (df + t2), t2 / (df + t2));
    if t >= 0.0 { tail } else { 1.0 - tail }
}

/// pandas groupby `sum`: Kahan-compensated, in row order.
pub fn kahan_sum(values: &[f64]) -> f64 {
    let (mut sum, mut compensation) = (0.0, 0.0);
    for &v in values {
        let y = v - compensation;
        let t = sum + y;
        compensation = t - sum - y;
        if compensation.is_nan() {
            compensation = 0.0;
        }
        sum = t;
    }
    sum
}

/// pandas groupby `mean`: the Kahan sum, then divide.
pub fn kahan_mean(values: &[f64]) -> f64 {
    kahan_sum(values) / values.len() as f64
}

/// pandas `Series.var(ddof=ddof)`: pairwise-summed mean, then pairwise sum of squares.
pub fn var(values: &[f64], ddof: f64) -> f64 {
    let n = values.len() as f64;
    let avg = crate::num::sum(values) / n;
    let squares: Vec<f64> = values.iter().map(|v| (avg - v) * (avg - v)).collect();
    crate::num::sum(&squares) / (n - ddof)
}

/// erfc(z), series below 2 and a continued fraction (modified Lentz) above.
fn erfc(z: f64) -> f64 {
    if z < 0.0 {
        return 2.0 - erfc(-z);
    }
    let front = (-z * z).exp() / std::f64::consts::PI.sqrt();
    if z < 2.0 {
        // erf(z) = 2/sqrt(pi) e^(-z^2) sum z^(2n+1) 2^n / (2n+1)!!, every term positive
        let (mut term, mut total) = (z, z);
        for n in 1..200 {
            term *= 2.0 * z * z / f64::from(2 * n + 1);
            total += term;
            if term < total * 1e-17 {
                break;
            }
        }
        return 1.0 - 2.0 * front * total;
    }
    // erfc(z) = e^(-z^2)/sqrt(pi) / (z + (1/2)/(z + 1/(z + (3/2)/(z + ...))))
    let (mut f, mut c, mut d) = (z, z, 0.0);
    for k in 1..200 {
        let a = f64::from(k) / 2.0;
        d = 1.0 / (z + a * d);
        c = z + a / c;
        f *= c * d;
        if (c * d - 1.0).abs() < 1e-16 {
            break;
        }
    }
    front / f
}

/// scipy `stats.norm.sf`.
pub fn norm_sf(x: f64) -> f64 {
    0.5 * erfc(x / std::f64::consts::SQRT_2)
}

/// numpy `percentile(values, pct)`, the default linear method. NaN if any value is NaN.
pub fn percentile(values: &[f64], pct: f64) -> f64 {
    if values.is_empty() || values.iter().any(|v| v.is_nan()) {
        return f64::NAN;
    }
    let mut v = values.to_vec();
    v.sort_by(f64::total_cmp);
    let n = v.len();
    let index = (n - 1) as f64 * (pct / 100.0);
    let below = index.floor();
    let (a, b) = (v[below as usize], v[(below as usize + 1).min(n - 1)]);
    let (gamma, diff) = (index - below, b - a);
    // numpy's _lerp interpolates from whichever end is nearer
    if gamma >= 0.5 {
        b - diff * (1.0 - gamma)
    } else {
        a + diff * gamma
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn close(a: f64, b: f64) -> bool {
        (a - b).abs() <= 1e-12 * b.abs()
    }

    #[test]
    fn t_sf_matches_scipy() {
        // values from scipy.stats.t.sf, which accuracy.json was built with
        assert!(close(
            2.0 * t_sf(4.863020261691157, 21.0),
            8.287954315577996e-05
        ));
        assert!(close(
            2.0 * t_sf(3.6698580377565277, 15.0),
            0.0022753390965862645
        ));
        assert!(close(t_sf(0.0, 10.0), 0.5));
        assert!(close(t_sf(-1.0, 3.0) + t_sf(1.0, 3.0), 1.0));
    }

    #[test]
    fn norm_and_percentile_match_scipy_and_numpy() {
        // backtest_summary.json: excess_on_signal t and p
        assert!(close(2.0 * norm_sf(0.9761419374963415), 0.3289941315399175));
        assert!(close(norm_sf(0.0), 0.5));
        assert!(close(norm_sf(3.0), 0.0013498980316300946));
        assert!(close(norm_sf(-1.0) + norm_sf(1.0), 1.0));
        let v = [3.0, 1.0, 4.0, 1.0, 5.0];
        assert_eq!(percentile(&v, 50.0), 3.0);
        assert_eq!(percentile(&v, 2.5), 1.0);
        assert!(close(percentile(&v, 97.5), 4.9));
    }
}
