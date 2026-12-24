//! The CSV tables passed between stages, written the way pandas `to_csv(index=False)` writes them.

use std::fs;
use std::path::Path;

use crate::data::Result;
use crate::num;

pub const DERIVED_DIR: &str = "research/data/derived";

pub struct Table {
    header: Vec<String>,
    rows: Vec<Vec<String>>,
}

impl Table {
    pub fn new(header: Vec<String>) -> Table {
        Table {
            header,
            rows: Vec::new(),
        }
    }

    pub fn push(&mut self, cells: Vec<String>) {
        debug_assert_eq!(cells.len(), self.header.len());
        self.rows.push(cells);
    }

    pub fn write(&self, name: &str) -> Result<()> {
        let dir = Path::new(DERIVED_DIR);
        fs::create_dir_all(dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let mut text = String::new();
        for line in std::iter::once(&self.header).chain(&self.rows) {
            let cells: Vec<String> = line.iter().map(|c| quote(c)).collect();
            text.push_str(&cells.join(","));
            text.push('\n');
        }
        let path = dir.join(format!("{name}.csv"));
        fs::write(&path, text).map_err(|e| format!("{}: {e}", path.display()))
    }
}

/// A float cell: Python's repr, and an empty cell for NaN.
pub fn float(x: f64) -> String {
    if x.is_nan() {
        String::new()
    } else {
        num::repr(x)
    }
}

fn quote(cell: &str) -> String {
    if cell.contains([',', '"', '\n', '\r']) {
        format!("\"{}\"", cell.replace('"', "\"\""))
    } else {
        cell.to_string()
    }
}

/// One row of a derived CSV, keyed by column name.
pub type Row = std::collections::HashMap<String, String>;

pub fn read(name: &str) -> Result<Vec<Row>> {
    let path = Path::new(DERIVED_DIR).join(format!("{name}.csv"));
    let err = |e: csv::Error| format!("{}: {e}", path.display());
    let mut reader = csv::Reader::from_path(&path).map_err(err)?;
    reader.deserialize().map(|r| r.map_err(err)).collect()
}

pub fn cell<T: std::str::FromStr>(row: &Row, column: &str) -> Result<T> {
    row.get(column)
        .and_then(|v| v.parse().ok())
        .ok_or_else(|| format!("bad or missing {column} in {row:?}"))
}

pub fn date(row: &Row, column: &str) -> Result<crate::date::Date> {
    row.get(column)
        .and_then(|v| crate::date::Date::parse(v))
        .ok_or_else(|| format!("bad or missing {column} in {row:?}"))
}
