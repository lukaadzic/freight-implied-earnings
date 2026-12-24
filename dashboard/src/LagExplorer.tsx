import { useEffect, useId, useRef, useState } from "react";
import * as Slider from "@radix-ui/react-slider";
import { area, curveMonotoneX, line } from "d3-shape";
import { carrierName, num } from "./format";
import type { Data } from "./types";

const W = 1000;
const H = 380;
// The right pad is a margin for the line labels, so no line can run through them.
const PAD = { l: 8, r: 160, t: 40, b: 32 };

// What moved container rates, marked on the timeline so the big swings have a cause attached.
const EVENTS = [
  { from: "2020-10-01", to: "2022-09-30", label: "Covid port congestion" },
  { from: "2024-01-01", to: null, label: "Red Sea reroutes" },
];

type Pt = { q: number; z: number };

// Quarter number since year 0, so series from different sources line up.
const qIndex = (iso: string) =>
  Number(iso.slice(0, 4)) * 4 + Math.floor((Number(iso.slice(5, 7)) - 1) / 3);

// Log, then standardize over the carrier's own quarters, so both series share one scale.
const standardize = (pts: { q: number; v: number }[], q0: number, q1: number): Pt[] => {
  const l = pts.map((p) => Math.log(p.v));
  const win = l.filter((_, i) => pts[i].q >= q0 && pts[i].q <= q1);
  const m = win.reduce((a, b) => a + b, 0) / win.length;
  const sd = Math.sqrt(win.reduce((a, b) => a + (b - m) ** 2, 0) / win.length);
  return pts.map((p, i) => ({ q: p.q, z: (l[i] - m) / sd }));
};

/** r counts to its new value over a quarter second instead of jumping; instant under reduced motion. */
function Corr({ value }: { value: number }) {
  const [shown, setShown] = useState(value);
  const from = useRef(value);
  useEffect(() => {
    if (matchMedia("(prefers-reduced-motion: reduce)").matches) {
      from.current = value;
      setShown(value);
      return;
    }
    const a = from.current;
    const start = performance.now();
    let raf = 0;
    const tick = (t: number) => {
      const p = Math.min(1, (t - start) / 260);
      from.current = a + (value - a) * (1 - (1 - p) ** 3);
      setShown(from.current);
      if (p < 1) raf = requestAnimationFrame(tick);
    };
    raf = requestAnimationFrame(tick);
    return () => cancelAnimationFrame(raf);
  }, [value]);
  return <span className="r">r = {num(shown, 2)}</span>;
}

const shiftLabel = (k: number) =>
  k === 0
    ? "Index as published"
    : `Index shifted ${Math.abs(k)} quarter${Math.abs(k) === 1 ? "" : "s"} ${k < 0 ? "earlier" : "later"}`;

export function LagExplorer({ d }: { d: Data }) {
  const byK = d.mechanism.lead_lag.by_k;
  const ids = d.carriers.map((c) => c.id).filter((id) => byK[id]);
  const [id, setId] = useState(
    ids.reduce((a, b) =>
      d.carriers.find((c) => c.id === b)!.actual.period.length >
      d.carriers.find((c) => c.id === a)!.actual.period.length
        ? b
        : a,
    ),
  );
  const [k, setK] = useState(0);
  const uid = useId();

  const carrier = d.carriers.find((c) => c.id === id)!;
  const raw = carrier.actual.period.map((p, i) => ({ q: qIndex(p), v: carrier.actual.rate[i] }));
  const q0 = raw[0].q;
  const q1 = raw[raw.length - 1].q;
  const rate = standardize(raw, q0, q1);
  const freight = standardize(
    Object.entries(d.mechanism.freight_by_quarter)
      .map(([p, v]) => ({ q: qIndex(p), v }))
      .filter((f) => f.q >= q0 - 4 && f.q <= q1 + 4),
    q0,
    q1,
  );

  const ks = Object.keys(byK[id]).map(Number).sort((a, b) => a - b);
  const peak = ks.reduce((b, x) => (byK[id][x].corr > byK[id][b].corr ? x : b), ks[0]);
  const r = byK[id][k];

  const x = (q: number) => PAD.l + ((q - q0) / (q1 - q0)) * (W - PAD.l - PAD.r);
  const y = (z: number) => PAD.t + ((2.6 - z) / 5.2) * (H - PAD.t - PAD.b);
  const curve = line<Pt>().x((p) => x(p.q)).y((p) => y(p.z)).curve(curveMonotoneX);
  const fill = area<Pt>().x((p) => x(p.q)).y0(H - PAD.b).y1((p) => y(p.z)).curve(curveMonotoneX);
  const step = x(q0 + 1) - x(q0);

  // Where each line meets the right side of the frame, after the shift.
  const rateEnd = { x: x(q1), y: y(rate[rate.length - 1].z) };
  const last = freight.reduce((e, f, i) => (f.q + k <= q1 ? i : e), 0);
  const indexEnd = { x: x(freight[last].q + k), y: y(freight[last].z) };
  // Labels sit in the margin level with their line ends, pushed apart when the ends are close.
  const rateOnTop = rateEnd.y <= indexEnd.y;
  const close = Math.abs(rateEnd.y - indexEnd.y) < 40;
  const dy = (onTop: boolean) => (close ? (onTop ? "-0.3em" : "1em") : "0.35em");
  const labelX = W - PAD.r + 16;

  const years = [...new Set(raw.map((p) => Math.floor(p.q / 4)))].filter(
    (yr) => yr * 4 >= q0 && yr * 4 <= q1,
  );
  const bands = EVENTS.map((e) => ({
    ...e,
    a: Math.max(q0, qIndex(e.from)),
    b: Math.min(q1, e.to ? qIndex(e.to) : q1),
  })).filter((e) => e.a < e.b);

  return (
    <figure className="explorer">
      <div className="explorer-top">
        <div className="picker" role="group" aria-label="Carrier">
          {ids.map((c) => (
            <button key={c} type="button" aria-pressed={c === id} onClick={() => setId(c)}>
              {carrierName(c)}
            </button>
          ))}
        </div>
      </div>

      <svg
        viewBox={`0 0 ${W} ${H}`}
        role="img"
        aria-label={`${carrierName(id)} revenue per TEU and the freight index, both on a log scale and standardized, with the index shifted ${k} quarters.`}
      >
        <defs>
          <clipPath id={`${uid}-clip`}>
            <rect x={PAD.l} y={0} width={W - PAD.l - PAD.r} height={H} />
          </clipPath>
          <linearGradient id={`${uid}-fade`} x1="0" x2="0" y1="0" y2="1">
            <stop offset="0" stopColor="var(--accent)" stopOpacity="0.12" />
            <stop offset="1" stopColor="var(--accent)" stopOpacity="0" />
          </linearGradient>
        </defs>
        {bands.map((e) => (
          <g key={e.label}>
            <rect className="band" x={x(e.a)} y={PAD.t} width={x(e.b) - x(e.a)} height={H - PAD.t - PAD.b} rx={6} />
            <text className="band-label" x={x(e.a) + 8} y={PAD.t - 14}>
              {e.label}
            </text>
          </g>
        ))}
        {years.map((yr) => (
          <text key={yr} className={yr % 2 ? "year odd" : "year"} x={x(yr * 4)} y={H - 8} textAnchor="middle">
            {yr}
          </text>
        ))}
        {/* keyed on the carrier, so a new carrier's lines fade up instead of snapping in */}
        <g key={id} className="lines" clipPath={`url(#${uid}-clip)`}>
          <g className="glide" style={{ transform: `translateX(${k * step}px)` }}>
            <path d={fill(freight) ?? ""} fill={`url(#${uid}-fade)`} />
            <path className="line index" d={curve(freight) ?? ""} />
          </g>
          <path className="line rate" d={curve(rate) ?? ""} />
        </g>
        <circle className="end-dot index glide" r={4.5} style={{ transform: `translate(${indexEnd.x}px, ${indexEnd.y}px)` }} />
        <circle className="end-dot rate glide" r={4.5} style={{ transform: `translate(${rateEnd.x}px, ${rateEnd.y}px)` }} />
        <text className="end-label index glide" dy={dy(!rateOnTop)} style={{ transform: `translate(${labelX}px, ${indexEnd.y}px)` }}>
          Freight index
        </text>
        <text className="end-label rate glide" dy={dy(rateOnTop)} style={{ transform: `translate(${labelX}px, ${rateEnd.y}px)` }}>
          {carrierName(id)}
        </text>
      </svg>

      <div className="control">
        <div className="readout">
          <span className="shift-label" id={`${uid}-label`}>
            {shiftLabel(k)}
          </span>
          <output htmlFor={`${uid}-k`} className={k === peak ? "fit" : undefined}>
            <Corr value={r.corr} />
            <span className="hint">
              {k === peak ? "Best fit" : `Best fit at ${peak > 0 ? "+" : ""}${num(peak, 0)}`}
            </span>
          </output>
        </div>
        <Slider.Root
          id={`${uid}-k`}
          className="slider"
          min={ks[0]}
          max={ks[ks.length - 1]}
          step={1}
          value={[k]}
          onValueChange={([v]) => setK(v)}
          aria-labelledby={`${uid}-label`}
        >
          <Slider.Track className="slider-track">
            <span
              className="slider-fill"
              style={{
                left: `${(Math.min(0, k) - ks[0]) / (ks[ks.length - 1] - ks[0]) * 100}%`,
                right: `${(ks[ks.length - 1] - Math.max(0, k)) / (ks[ks.length - 1] - ks[0]) * 100}%`,
              }}
            />
          </Slider.Track>
          <Slider.Thumb className="slider-thumb" aria-valuetext={shiftLabel(k)} />
        </Slider.Root>
        {/* each step is also a click target; the slider itself carries keyboard and screen reader use */}
        <div className="slider-ticks" aria-hidden="true">
          {ks.map((t) => (
            <button
              key={t}
              type="button"
              tabIndex={-1}
              className={[t === k && "on", t === peak && "best"].filter(Boolean).join(" ") || undefined}
              onClick={() => setK(t)}
            >
              {t > 0 ? `+${t}` : num(t, 0)}
            </button>
          ))}
        </div>
      </div>
      <figcaption>
        r is the correlation of quarterly changes in the index and in {carrierName(id)}'s revenue
        per TEU at this shift, n = {r.n}. Both lines are logged and standardized so their shapes can
        be compared. The shaded spans mark what moved container rates.
      </figcaption>
    </figure>
  );
}
