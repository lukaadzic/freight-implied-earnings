//! Fixed parameters, the same as `config.py`. Values and reasons are logged in docs/decisions.md.

pub const CUTOFF_DAYS: u32 = 5;
pub const MAX_LAG_PERIODS: usize = 6;
pub const MIN_TRAIN_QUARTERS: usize = 8;
pub const RIDGE_ALPHA: f64 = 1.0;
pub const COST_BPS_PER_SIDE: i32 = 25;
