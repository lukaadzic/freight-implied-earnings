//! Static figures for the README, hand-written SVG from research/data/derived only. Same layouts,
//! colors and wording as the matplotlib figures they replace; not byte-identical to them.

use std::collections::BTreeMap;
use std::fmt::Write as _;
use std::path::Path;

use serde_json::Value;

use crate::data::Result;
use crate::date::Date;
use crate::model::{self, Nowcast};
use crate::rng::Rng;
use crate::{json, stats, table};

const OUT_DIR: &str = "docs/figures";
const N_BOOT: usize = 2000;
const SEED: u32 = 0;
const LEFT: f64 = 0.07; // axes margins as figure fractions
const RIGHT: f64 = 0.86;
const DPI: f64 = 72.0; // sizes are in points, the unit matplotlib wrote
const FONT: &str = "Inter, Helvetica, Arial, sans-serif";
const TICK_SIZE: f64 = 8.0;

/// Only the nowcast (dl) series gets the accent, the same signal orange as the dashboard. The
/// dark orange is a lighter step of the same hue, since #C2410C is too dim as text on #0D1117.
struct Theme {
    name: &'static str,
    bg: Option<&'static str>, // the dark figures are transparent
    ink: &'static str,
    muted: &'static str,
    grid: &'static str,
    accent: &'static str,
    seasonal: &'static str,
    naive: &'static str,
    band: &'static str,
}

const THEMES: [Theme; 2] = [
    Theme {
        name: "light",
        bg: Some("#FFFFFF"),
        ink: "#17150F",
        muted: "#7A756B",
        grid: "#E6E1D5",
        accent: "#C2410C",
        seasonal: "#A29C8F",
        naive: "#7A756B",
        band: "#D8D2C4",
    },
    Theme {
        name: "dark",
        bg: None,
        ink: "#EBE6DA",
        muted: "#8B8579",
        grid: "#2C2A24",
        accent: "#F97341",
        seasonal: "#6B665C",
        naive: "#8B8579",
        band: "#3D3A33",
    },
];

fn name(carrier: &str) -> &str {
    match carrier {
        "cosco" => "COSCO",
        "hapag-lloyd" => "Hapag-Lloyd",
        "maersk" => "Maersk",
        "zim" => "ZIM",
        other => other,
    }
}

fn label(model: &str) -> &str {
    match model {
        "dl" => "DL nowcast",
        "seasonal" => "Seasonal",
        _ => "Naive",
    }
}

fn escape(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[derive(Clone, Copy)]
enum Anchor {
    Start,
    Middle,
    End,
}

/// A figure in points, y down from the top, like the SVG it writes.
struct Svg {
    w: f64,
    h: f64,
    body: String,
    clips: usize,
}

impl Svg {
    fn new(w_in: f64, h_in: f64, bg: Option<&str>) -> Svg {
        let mut svg = Svg {
            w: w_in * DPI,
            h: h_in * DPI,
            body: String::new(),
            clips: 0,
        };
        if let Some(bg) = bg {
            let (w, h) = (svg.w, svg.h);
            svg.rect(0.0, 0.0, w, h, bg, 1.0);
        }
        svg
    }

    /// `y` is the baseline.
    #[allow(clippy::too_many_arguments)]
    fn text(
        &mut self,
        x: f64,
        y: f64,
        s: &str,
        size: f64,
        color: &str,
        anchor: Anchor,
        bold: bool,
    ) {
        let anchor = match anchor {
            Anchor::Start => "",
            Anchor::Middle => r#" text-anchor="middle""#,
            Anchor::End => r#" text-anchor="end""#,
        };
        let weight = if bold { r#" font-weight="bold""# } else { "" };
        let _ = writeln!(
            self.body,
            r#"<text x="{x:.2}" y="{y:.2}" font-size="{size}" fill="{color}"{anchor}{weight}>{}</text>"#,
            escape(s)
        );
    }

    /// Text whose vertical center is `y`.
    #[allow(clippy::too_many_arguments)]
    fn text_mid(
        &mut self,
        x: f64,
        y: f64,
        s: &str,
        size: f64,
        color: &str,
        anchor: Anchor,
        bold: bool,
    ) {
        self.text(x, y + 0.35 * size, s, size, color, anchor, bold);
    }

    /// Text whose top is `y`, one line per `\n`.
    fn text_top(&mut self, x: f64, y: f64, s: &str, size: f64, color: &str, bold: bool) {
        for (i, line) in s.lines().enumerate() {
            // matplotlib spaces lines 1.2 x the "lp" box height, about one font size.
            let baseline = y + 0.78 * size + i as f64 * size;
            self.text(x, baseline, line, size, color, Anchor::Start, bold);
        }
    }

    fn line(&mut self, a: (f64, f64), b: (f64, f64), color: &str, width: f64) {
        let _ = writeln!(
            self.body,
            r#"<line x1="{:.2}" y1="{:.2}" x2="{:.2}" y2="{:.2}" stroke="{color}" stroke-width="{width}"/>"#,
            a.0, a.1, b.0, b.1
        );
    }

    fn rect(&mut self, x: f64, y: f64, w: f64, h: f64, color: &str, opacity: f64) {
        let opacity = if opacity < 1.0 {
            format!(r#" fill-opacity="{opacity}""#)
        } else {
            String::new()
        };
        let _ = writeln!(
            self.body,
            r#"<rect x="{x:.2}" y="{y:.2}" width="{w:.2}" height="{h:.2}" fill="{color}"{opacity}/>"#
        );
    }

    fn points(pts: &[(f64, f64)]) -> String {
        pts.iter()
            .map(|(x, y)| format!("{x:.2},{y:.2}"))
            .collect::<Vec<_>>()
            .join(" ")
    }

    fn polyline(&mut self, pts: &[(f64, f64)], color: &str, width: f64, clip: &str) {
        let _ = writeln!(
            self.body,
            r#"<polyline points="{}" fill="none" stroke="{color}" stroke-width="{width}" stroke-linecap="round" stroke-linejoin="round" clip-path="url(#{clip})"/>"#,
            Svg::points(pts)
        );
    }

    fn polygon(&mut self, pts: &[(f64, f64)], color: &str, opacity: f64, clip: &str) {
        let _ = writeln!(
            self.body,
            r#"<polygon points="{}" fill="{color}" fill-opacity="{opacity}" clip-path="url(#{clip})"/>"#,
            Svg::points(pts)
        );
    }

    /// A clip path for an axes box, returning its id.
    fn clip(&mut self, ax: &Axes) -> String {
        self.clips += 1;
        let id = format!("clip{}", self.clips);
        let _ = writeln!(
            self.body,
            r#"<clipPath id="{id}"><rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}"/></clipPath>"#,
            ax.x0, ax.y0, ax.w, ax.h
        );
        id
    }

    fn finish(self) -> String {
        format!(
            "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{w}pt\" height=\"{h}pt\" \
             viewBox=\"0 0 {w} {h}\" font-family=\"{FONT}\">\n{}</svg>\n",
            self.body,
            w = self.w,
            h = self.h
        )
    }
}

/// An axes box in points and the data limits it maps.
struct Axes {
    x0: f64,
    y0: f64,
    w: f64,
    h: f64,
    xlim: (f64, f64),
    ylim: (f64, f64),
}

impl Axes {
    /// `rect` is matplotlib's [left, bottom, width, height] in figure fractions.
    fn new(fig: &Svg, rect: [f64; 4], xlim: (f64, f64), ylim: (f64, f64)) -> Axes {
        let [l, b, w, h] = rect;
        Axes {
            x0: l * fig.w,
            y0: (1.0 - b - h) * fig.h,
            w: w * fig.w,
            h: h * fig.h,
            xlim,
            ylim,
        }
    }

    fn px(&self, x: f64) -> f64 {
        self.x0 + (x - self.xlim.0) / (self.xlim.1 - self.xlim.0) * self.w
    }

    fn py(&self, y: f64) -> f64 {
        self.y0 + self.h - (y - self.ylim.0) / (self.ylim.1 - self.ylim.0) * self.h
    }

    fn bottom(&self) -> f64 {
        self.y0 + self.h
    }

    /// matplotlib's default y locator: the smallest step of 1, 2, 2.5, 5 or 10 times a power of
    /// ten that fits the axis in at most one tick label per two label heights.
    fn y_ticks(&self) -> Vec<f64> {
        let (lo, hi) = (self.ylim.0.min(self.ylim.1), self.ylim.0.max(self.ylim.1));
        let bins = (self.h / (2.0 * TICK_SIZE)).floor().max(1.0);
        let raw = (hi - lo) / bins;
        let scale = 10f64.powf(raw.log10().floor());
        let step = [1.0, 2.0, 2.5, 5.0, 10.0]
            .iter()
            .map(|s| s * scale)
            .find(|s| *s >= raw * (1.0 - 1e-9))
            .unwrap_or(10.0 * scale);
        let first = (lo / step - 1e-9).ceil() as i64;
        let last = (hi / step + 1e-9).floor() as i64;
        (first..=last).map(|i| i as f64 * step).collect()
    }

    /// Horizontal grid lines and right-aligned y tick labels.
    fn y_axis(&self, svg: &mut Svg, c: &Theme, format: impl Fn(f64) -> String) {
        for y in self.y_ticks() {
            let py = self.py(y);
            svg.line((self.x0, py), (self.x0 + self.w, py), c.grid, 0.6);
            svg.text_mid(
                self.x0 - 3.5,
                py,
                &format(y),
                TICK_SIZE,
                c.muted,
                Anchor::End,
                false,
            );
        }
    }

    fn spine(&self, svg: &mut Svg, c: &Theme) {
        let b = self.bottom();
        svg.line((self.x0, b), (self.x0 + self.w, b), c.muted, 0.8);
    }

    /// Tick marks below the axis with centered labels; returns the labels' bottom edge.
    fn x_ticks(&self, svg: &mut Svg, c: &Theme, ticks: &[(f64, String)]) -> f64 {
        let b = self.bottom();
        for (x, text) in ticks {
            let px = self.px(*x);
            svg.line((px, b), (px, b + 3.0), c.muted, 0.8);
            svg.text(
                px,
                b + 6.5 + 0.78 * TICK_SIZE,
                text,
                TICK_SIZE,
                c.muted,
                Anchor::Middle,
                false,
            );
        }
        b + 6.5 + TICK_SIZE
    }

    /// Title above the axes, left-aligned, as `set_title(loc="left", pad=8)`.
    fn title(&self, svg: &mut Svg, c: &Theme, text: &str) {
        svg.text(
            self.x0,
            self.y0 - 8.0,
            text,
            9.0,
            c.ink,
            Anchor::Start,
            true,
        );
    }
}

/// Year ticks inside the limits, every `step` years, as `YearLocator(step)` with "%Y".
fn year_ticks(xlim: (f64, f64), step: i32) -> Vec<(f64, String)> {
    let first = Date(xlim.0 as i32).ymd().0;
    let last = Date(xlim.1 as i32).ymd().0;
    (first..=last + 1)
        .filter(|y| y % step == 0)
        .map(|y| (f64::from(Date::from_ymd(y, 1, 1).0), y.to_string()))
        .filter(|(x, _)| *x >= xlim.0 && *x <= xlim.1)
        .collect()
}

/// `f"{v:,.0f}"`.
fn thousands(v: f64) -> String {
    let s = format!("{:.0}", v.abs());
    let mut out = String::new();
    for (i, ch) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(ch);
    }
    if v < 0.0 && s != "0" {
        out.insert(0, '-');
    }
    out
}

fn frame(svg: &mut Svg, c: &Theme, title: &str, subtitle: &str) {
    let (x, h) = (0.04 * svg.w, svg.h);
    svg.text_top(x, 0.045 * h, title, 12.0, c.ink, true);
    svg.text_top(x, 0.1 * h, subtitle, 8.5, c.muted, false);
}

/// Nudge label positions apart, top to bottom, so end labels never overlap.
fn spread(ys: &[f64], gap: f64) -> Vec<f64> {
    let mut order: Vec<usize> = (0..ys.len()).collect();
    order.sort_by(|&a, &b| ys[b].total_cmp(&ys[a]));
    let mut out = ys.to_vec();
    for w in order.windows(2) {
        out[w[1]] = out[w[1]].min(out[w[0]] - gap);
    }
    out
}

/// (y, text, color, bold), drawn to the right of the axes at the line ends.
fn end_labels(svg: &mut Svg, ax: &Axes, labels: &[(f64, String, &str, bool)], gap: f64, size: f64) {
    let ys: Vec<f64> = labels.iter().map(|l| l.0).collect();
    let x = ax.x0 + 1.015 * ax.w;
    for (y, (_, text, color, bold)) in spread(&ys, gap).into_iter().zip(labels) {
        svg.text_mid(x, ax.py(y), text, size, color, Anchor::Start, *bold);
    }
}

struct PanelPoint {
    end: Date,
    rate: f64,
}

struct Data {
    panel: BTreeMap<String, Vec<PanelPoint>>,
    nowcasts: Vec<Nowcast>,
    book: Vec<Trade>,
    accuracy: Value,
    summary: Value,
    mechanism: Value,
}

struct Trade {
    carrier: String,
    end: Date,
    entry: Date,
    net: f64,
}

fn read() -> Result<Data> {
    let mut panel: BTreeMap<String, Vec<PanelPoint>> = BTreeMap::new();
    for row in table::read("panel")? {
        let point = PanelPoint {
            end: table::date(&row, "fiscal_period_end")?,
            rate: table::cell(&row, "rate_per_teu_usd")?,
        };
        let carrier: String = table::cell(&row, "carrier")?;
        panel.entry(carrier).or_default().push(point);
    }
    for points in panel.values_mut() {
        points.sort_by_key(|p| p.end);
    }
    let book = table::read("backtest")?
        .iter()
        .map(|r| {
            Ok(Trade {
                carrier: table::cell(r, "carrier")?,
                end: table::date(r, "fiscal_period_end")?,
                entry: table::date(r, "entry_date")?,
                net: table::cell(r, "net_ret")?,
            })
        })
        .collect::<Result<_>>()?;
    let derived = Path::new(table::DERIVED_DIR);
    Ok(Data {
        panel,
        nowcasts: model::read_table()?,
        book,
        accuracy: json::read_file(&derived.join("accuracy.json"))?,
        summary: json::read_file(&derived.join("backtest_summary.json"))?,
        mechanism: json::read_file(&derived.join("mechanism.json"))?,
    })
}

/// Figure 1 carrier, fixed before looking at results: the one with the most nowcast quarters.
fn featured(data: &Data) -> &str {
    let mut counts: BTreeMap<&str, usize> = BTreeMap::new();
    for n in &data.nowcasts {
        *counts.entry(&n.carrier).or_default() += 1;
    }
    // idxmax: the first carrier, in sorted order, with the largest count
    let best = counts.values().copied().max().unwrap_or(0);
    counts
        .into_iter()
        .find(|(_, n)| *n == best)
        .map_or("", |(c, _)| c)
}

fn n_oos(data: &Data, carrier: &str) -> usize {
    data.nowcasts
        .iter()
        .filter(|n| n.carrier == carrier && n.model == "dl")
        .count()
}

struct RateStyle {
    lw: f64,
    label_size: f64,
    year_step: i32,
}

fn rate_panel(
    svg: &mut Svg,
    c: &Theme,
    rect: [f64; 4],
    carrier: &str,
    data: &Data,
    s: &RateStyle,
) -> Axes {
    let actual = &data.panel[carrier];
    let now: Vec<&Nowcast> = data
        .nowcasts
        .iter()
        .filter(|n| n.carrier == carrier)
        .collect();
    let top = actual
        .iter()
        .map(|p| p.rate)
        .chain(now.iter().map(|n| n.rate_per_teu_pred_usd))
        .fold(f64::NEG_INFINITY, f64::max);
    let day = |d: Date| f64::from(d.0);
    let xlim = (day(actual[0].end), day(actual[actual.len() - 1].end));
    let ax = Axes::new(svg, rect, xlim, (0.0, top * 1.08)); // zero baseline, no truncated axis
    ax.y_axis(svg, c, thousands);
    let clip = svg.clip(&ax);
    let pts: Vec<(f64, f64)> = actual
        .iter()
        .map(|p| (ax.px(day(p.end)), ax.py(p.rate)))
        .collect();
    svg.polyline(&pts, c.ink, s.lw, &clip);
    let mut last = vec![(
        actual[actual.len() - 1].rate,
        "Actual".to_string(),
        c.ink,
        true,
    )];
    for (model, color) in [
        ("naive", c.naive),
        ("seasonal", c.seasonal),
        ("dl", c.accent),
    ] {
        let mut m: Vec<&&Nowcast> = now.iter().filter(|n| n.model == model).collect();
        m.sort_by_key(|n| n.fiscal_period_end);
        let pts: Vec<(f64, f64)> = m
            .iter()
            .map(|n| {
                (
                    ax.px(day(n.fiscal_period_end)),
                    ax.py(n.rate_per_teu_pred_usd),
                )
            })
            .collect();
        svg.polyline(&pts, color, s.lw, &clip);
        if let Some(n) = m.last() {
            last.push((
                n.rate_per_teu_pred_usd,
                label(model).to_string(),
                color,
                model == "dl",
            ));
        }
    }
    ax.spine(svg, c);
    ax.x_ticks(svg, c, &year_ticks(xlim, s.year_step));
    end_labels(svg, &ax, &last, top * 0.09, s.label_size);
    ax
}

fn nowcast_vs_actual(data: &Data, c: &Theme) -> Svg {
    let carrier = featured(data);
    let mut svg = Svg::new(7.2, 4.2, c.bg);
    let subtitle = format!(
        "Revenue per TEU, USD. Nowcasts are out of sample, n = {} quarters.",
        n_oos(data, carrier)
    );
    frame(
        &mut svg,
        c,
        &format!("{}: the nowcast does not beat last quarter", name(carrier)),
        &subtitle,
    );
    let style = RateStyle {
        lw: 1.4,
        label_size: 8.0,
        year_step: 1,
    };
    rate_panel(
        &mut svg,
        c,
        [LEFT, 0.1, RIGHT - LEFT, 0.68],
        carrier,
        data,
        &style,
    );
    svg
}

fn nowcast_grid(data: &Data, c: &Theme) -> Svg {
    let mut svg = Svg::new(7.2, 5.4, c.bg);
    let n = data.nowcasts.iter().filter(|n| n.model == "dl").count();
    let subtitle =
        format!("Revenue per TEU, USD. Nowcasts are out of sample, n = {n} carrier-quarters.");
    frame(&mut svg, c, "Nowcast against actual, by carrier", &subtitle);
    let style = RateStyle {
        lw: 1.2,
        label_size: 7.0,
        year_step: 2,
    };
    for (i, carrier) in data.panel.keys().enumerate() {
        let (row, col) = ((i / 2) as f64, (i % 2) as f64);
        let rect = [0.07 + col * 0.47, 0.54 - row * 0.4, 0.28, 0.27];
        let ax = rate_panel(&mut svg, c, rect, carrier, data, &style);
        ax.title(
            &mut svg,
            c,
            &format!("{}  (n = {})", name(carrier), n_oos(data, carrier)),
        );
    }
    svg
}

fn mape(target: &Value, model: &str) -> f64 {
    target["models"][model]["pooled"]["mape"]
        .as_f64()
        .unwrap_or(f64::NAN)
}

fn error_by_model(data: &Data, c: &Theme) -> Svg {
    let acc = &data.accuracy;
    let mut svg = Svg::new(7.2, 3.6, c.bg);
    let n = &acc["revenue"]["models"]["dl"]["pooled"]["n"];
    let subtitle = format!(
        "Mean absolute percentage error, pooled over {n} carrier-quarters, out of sample. Lower is better."
    );
    frame(&mut svg, c, "Out-of-sample error, by model", &subtitle);
    let targets = [("rate_per_teu", "Revenue per TEU"), ("revenue", "Revenue")];
    let models = ["dl", "naive", "seasonal"];
    let top = targets
        .iter()
        .flat_map(|(t, _)| models.iter().map(|m| mape(&acc[*t], m)))
        .fold(f64::NEG_INFINITY, f64::max);
    for (k, (target, title)) in targets.iter().enumerate() {
        let mut rows: Vec<(f64, &str)> = models
            .iter()
            .map(|m| (mape(&acc[*target], m), *m))
            .collect();
        rows.sort_by(|a, b| a.0.total_cmp(&b.0));
        let n = rows.len() as f64;
        let rect = [0.16 + k as f64 * 0.45, 0.14, 0.27, 0.62];
        let ax = Axes::new(&svg, rect, (0.0, top * 1.22), (n - 0.4, -0.6));
        for (j, (value, model)) in rows.iter().enumerate() {
            let j = j as f64;
            let color = match *model {
                "dl" => c.accent,
                "naive" => c.naive,
                _ => c.seasonal,
            };
            let (y_top, y_bottom) = (ax.py(j - 0.275), ax.py(j + 0.275));
            svg.rect(
                ax.px(0.0),
                y_top,
                ax.px(*value) - ax.px(0.0),
                y_bottom - y_top,
                color,
                1.0,
            );
            let text = format!("{value:.1}%");
            let bold = *model == "dl";
            svg.text_mid(
                ax.px(value + top * 0.02),
                ax.py(j),
                &text,
                8.5,
                c.ink,
                Anchor::Start,
                bold,
            );
            svg.text_mid(
                ax.x0 - 3.5,
                ax.py(j),
                label(model),
                8.5,
                c.ink,
                Anchor::End,
                false,
            );
        }
        ax.title(&mut svg, c, title);
        ax.spine(&mut svg, c);
    }
    svg
}

fn lead_lag(data: &Data, c: &Theme) -> Result<Svg> {
    let by_k = &data.mechanism["lead_lag"]["by_k"]["pooled"];
    let mut ks: Vec<i32> = by_k
        .as_object()
        .ok_or("mechanism.json: no pooled lead_lag")?
        .keys()
        .filter_map(|k| k.parse().ok())
        .collect();
    ks.sort();
    let get = |k: i32, field: &str| by_k[k.to_string()][field].as_f64().unwrap_or(f64::NAN);
    let peak = ks
        .iter()
        .copied()
        .fold(None, |best: Option<i32>, k| match best {
            Some(b) if get(b, "corr") >= get(k, "corr") => Some(b),
            _ => Some(k),
        })
        .ok_or("mechanism.json: empty lead_lag")?;
    let word = match peak {
        p if p < 0 => "trails",
        p if p > 0 => "leads",
        _ => "moves with",
    };
    let mut svg = Svg::new(7.2, 3.6, c.bg);
    let subtitle = format!(
        "Correlation of the quarterly freight change with carriers' revenue-per-TEU change k \
         quarters later.\nPooled over carriers, 95% bootstrap intervals, n = {} at the peak.",
        by_k[peak.to_string()]["n"]
    );
    frame(
        &mut svg,
        c,
        &format!("The freight index {word} the carriers"),
        &subtitle,
    );
    // bars span k ± 0.3, plus matplotlib's 5% margins
    let (lo, hi) = (f64::from(ks[0]) - 0.3, f64::from(ks[ks.len() - 1]) + 0.3);
    let pad = 0.05 * (hi - lo);
    let ax = Axes::new(
        &svg,
        [LEFT, 0.2, RIGHT - LEFT + 0.06, 0.58],
        (lo - pad, hi + pad),
        (-1.0, 1.0),
    );
    ax.y_axis(&mut svg, c, |v| format!("{v:.2}").replace('-', "\u{2212}"));
    for &k in &ks {
        let (x, corr) = (f64::from(k), get(k, "corr"));
        let (a, b) = (ax.py(corr.max(0.0)), ax.py(corr.min(0.0)));
        let color = if k == peak { c.accent } else { c.band };
        svg.rect(
            ax.px(x - 0.3),
            a,
            ax.px(x + 0.3) - ax.px(x - 0.3),
            b - a,
            color,
            1.0,
        );
        svg.line(
            (ax.px(x), ax.py(get(k, "low"))),
            (ax.px(x), ax.py(get(k, "high"))),
            c.muted,
            1.0,
        );
    }
    svg.line(
        (ax.x0, ax.py(0.0)),
        (ax.x0 + ax.w, ax.py(0.0)),
        c.muted,
        0.8,
    );
    ax.spine(&mut svg, c);
    let ticks: Vec<(f64, String)> = ks
        .iter()
        .map(|&k| {
            (
                f64::from(k),
                if k == 0 { "0".into() } else { format!("{k:+}") },
            )
        })
        .collect();
    let below = ax.x_ticks(&mut svg, c, &ticks);
    let xlabel = "k, quarters.  Negative: carriers move first.  Positive: freight moves first.";
    svg.text(
        ax.x0 + ax.w / 2.0,
        below + 4.0 + 0.78 * 8.0,
        xlabel,
        8.0,
        c.muted,
        Anchor::Middle,
        false,
    );
    Ok(svg)
}

/// Cumulative net return by trade, plus a quarter-block bootstrap band of the same path.
///
/// Each draw resamples fiscal_period_end blocks with replacement and re-sorts them in time; the
/// band at quarter slot j is the spread of cumulative return after the j-th drawn quarter, drawn
/// at the date of the j-th real quarter's last entry.
struct Paths {
    book: Vec<(Date, f64)>, // (entry_date, cumulative net return), in entry order
    dates: Vec<Date>,
    lo: Vec<f64>,
    hi: Vec<f64>,
}

fn cum_paths(book: &[Trade]) -> Paths {
    let mut sorted: Vec<&Trade> = book.iter().collect();
    sorted.sort_by(|a, b| (a.entry, &a.carrier).cmp(&(b.entry, &b.carrier)));
    let mut quarters: BTreeMap<Date, (Vec<f64>, Date)> = BTreeMap::new();
    for t in &sorted {
        let q = quarters.entry(t.end).or_insert((Vec::new(), t.entry));
        q.0.push(t.net);
        q.1 = q.1.max(t.entry);
    }
    let mut quarters: Vec<(f64, Date)> = quarters
        .into_values()
        .map(|(nets, last)| (stats::kahan_sum(&nets), last))
        .collect();
    quarters.sort_by_key(|q| q.1);
    let nq = quarters.len();
    let draws = Rng::new(SEED).integers(nq, N_BOOT * nq);
    let paths: Vec<Vec<f64>> = draws
        .chunks(nq)
        .map(|d| {
            let mut d = d.to_vec();
            d.sort_unstable();
            let mut total = 0.0;
            d.iter()
                .map(|&i| {
                    total += quarters[i].0;
                    total
                })
                .collect()
        })
        .collect();
    let column = |j: usize| paths.iter().map(|p| p[j]).collect::<Vec<_>>();
    let mut total = 0.0;
    Paths {
        book: sorted
            .iter()
            .map(|t| {
                total += t.net;
                (t.entry, total)
            })
            .collect(),
        dates: quarters.iter().map(|q| q.1).collect(),
        lo: (0..nq)
            .map(|j| stats::percentile(&column(j), 2.5))
            .collect(),
        hi: (0..nq)
            .map(|j| stats::percentile(&column(j), 97.5))
            .collect(),
    }
}

fn backtest(data: &Data, c: &Theme) -> Svg {
    let p = cum_paths(&data.book);
    let s = &data.summary;
    let mut svg = Svg::new(7.2, 4.2, c.bg);
    let subtitle = format!(
        "Net return summed over {} out-of-sample trades, equal size, {} bps cost per side.",
        s["n_trades"], s["assumptions"]["cost_bps_per_side"]
    );
    frame(
        &mut svg,
        c,
        "Backtest: cumulative return is not distinguishable from zero",
        &subtitle,
    );
    let day = |d: Date| f64::from(d.0);
    let cum: Vec<f64> = p.book.iter().map(|b| b.1 * 100.0).collect();
    // autoscaled to the band, the path and the zero line, with matplotlib's 5% margins
    let band_pct = p.lo.iter().chain(&p.hi).map(|v| v * 100.0);
    let (lo, hi) = cum
        .iter()
        .copied()
        .chain(band_pct)
        .fold((0.0f64, 0.0f64), |(a, b), v| (a.min(v), b.max(v)));
    let pad = 0.05 * (hi - lo);
    let ylim = (lo - pad, hi + pad);
    let xlim = (day(p.book[0].0), day(p.book[p.book.len() - 1].0));
    let ax = Axes::new(&svg, [LEFT, 0.12, RIGHT - LEFT, 0.66], xlim, ylim);
    ax.y_axis(&mut svg, c, |v| format!("{v:.0}%"));
    let clip = svg.clip(&ax);
    let mut band: Vec<(f64, f64)> = p
        .dates
        .iter()
        .zip(&p.hi)
        .map(|(d, v)| (ax.px(day(*d)), ax.py(v * 100.0)))
        .collect();
    band.extend(
        p.dates
            .iter()
            .zip(&p.lo)
            .rev()
            .map(|(d, v)| (ax.px(day(*d)), ax.py(v * 100.0))),
    );
    svg.polygon(&band, c.band, 0.7, &clip);
    svg.line(
        (ax.x0, ax.py(0.0)),
        (ax.x0 + ax.w, ax.py(0.0)),
        c.muted,
        0.8,
    );
    let pts: Vec<(f64, f64)> = p
        .book
        .iter()
        .zip(&cum)
        .map(|(b, v)| (ax.px(day(b.0)), ax.py(*v)))
        .collect();
    svg.polyline(&pts, c.accent, 1.6, &clip);
    ax.spine(&mut svg, c);
    ax.x_ticks(&mut svg, c, &year_ticks(xlim, 1));
    let last = cum[cum.len() - 1];
    let labels = [
        (last, format!("{last:.1}%"), c.accent, true),
        (
            p.hi[p.hi.len() - 1] * 100.0,
            "95% band".to_string(),
            c.muted,
            false,
        ),
    ];
    end_labels(&mut svg, &ax, &labels, (ylim.1 - ylim.0) * 0.06, 8.0);
    let note =
        format!("Band: quarter-block bootstrap of the cumulative path, 2,000 draws, seed {SEED}.");
    let (x, y) = (0.04 * svg.w, 0.97 * svg.h);
    svg.text(x, y, &note, 7.5, c.muted, Anchor::Start, false);
    svg
}

pub fn run() -> Result<()> {
    let data = read()?;
    std::fs::create_dir_all(OUT_DIR).map_err(|e| format!("{OUT_DIR}: {e}"))?;
    for c in &THEMES {
        let figures = [
            ("nowcast-vs-actual", nowcast_vs_actual(&data, c)),
            ("nowcast-grid", nowcast_grid(&data, c)),
            ("error-by-model", error_by_model(&data, c)),
            ("backtest", backtest(&data, c)),
            ("lead-lag", lead_lag(&data, c)?),
        ];
        for (name, svg) in figures {
            let path = Path::new(OUT_DIR).join(format!("{name}-{}.svg", c.name));
            std::fs::write(&path, svg.finish()).map_err(|e| format!("{}: {e}", path.display()))?;
        }
    }
    println!("wrote {OUT_DIR}");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn helpers_match_matplotlib() {
        assert_eq!(thousands(3500.0), "3,500");
        assert_eq!(thousands(500.0), "500");
        assert_eq!(thousands(1234567.0), "1,234,567");
        assert_eq!(spread(&[10.0, 9.5, 3.0], 1.0), vec![10.0, 9.0, 3.0]);
        let fig = Svg::new(7.2, 4.2, None);
        let ax = Axes::new(
            &fig,
            [LEFT, 0.1, RIGHT - LEFT, 0.68],
            (0.0, 1.0),
            (0.0, 3780.0),
        );
        assert_eq!(
            ax.y_ticks(),
            (0..=7).map(|i| f64::from(i) * 500.0).collect::<Vec<_>>()
        );
    }
}
