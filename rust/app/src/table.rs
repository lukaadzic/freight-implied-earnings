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
