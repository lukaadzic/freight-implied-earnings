import { useEffect, useRef, useState, type PointerEvent } from "react";
import { month } from "./format";

export type SeriesKind = "actual" | "dl" | "naive" | "seasonal";

export interface Series {
  kind: SeriesKind;
  name: string;
  x: string[];
  y: number[];
}

interface Props {
  series: Series[];
  label: string;
  /** Divide values by this before plotting. */
  divisor?: number;
  prefix?: string;
  suffix?: string;
}

const PAD = { l: 64, r: 8, t: 12, b: 32 };

const time = (iso: string) => Date.UTC(+iso.slice(0, 4), +iso.slice(5, 7) - 1, +iso.slice(8, 10));

/** Round tick step: 1, 2 or 5 times a power of ten, about four ticks over the range. */
function ticks(lo: number, hi: number) {
  const raw = (hi - lo) / 4;
  if (!(raw > 0)) return { step: 1, values: [lo] };
  const mag = 10 ** Math.floor(Math.log10(raw));
  const step = [1, 2, 5, 10].map((m) => m * mag).find((s) => s >= raw)!;
  const out: number[] = [];
  for (let v = Math.ceil(lo / step) * step; v <= hi; v += step) out.push(v);
  return { step, values: out };
}

export function Chart({ series, label, divisor = 1, prefix = "", suffix = "" }: Props) {
  const [hover, setHover] = useState<string | null>(null);
  // Draw in real pixels so text and stroke stay the same size on any screen.
  const ref = useRef<SVGSVGElement>(null);
  const [W, setW] = useState(1000);
  useEffect(() => {
    const ro = new ResizeObserver(([e]) => setW(Math.round(e.contentRect.width)));
    ro.observe(ref.current!);
    return () => ro.disconnect();
  }, []);
  const H = W < 600 ? 240 : 300;

  const pts = series.map((s) => s.x.map((d, i) => ({ d, t: time(d), v: s.y[i] / divisor })));
  const all = pts.flat();
  const t0 = Math.min(...all.map((p) => p.t));
  const t1 = Math.max(...all.map((p) => p.t));
  const v0 = Math.min(...all.map((p) => p.v));
  const v1 = Math.max(...all.map((p) => p.v));
  const pad = (v1 - v0) * 0.06 || 1;
  const lo = v0 - pad;
  const hi = v1 + pad;

  const x = (t: number) => PAD.l + ((t - t0) / (t1 - t0 || 1)) * (W - PAD.l - PAD.r);
  const y = (v: number) => PAD.t + ((hi - v) / (hi - lo)) * (H - PAD.t - PAD.b);
  const fmt = (v: number, digits = divisor > 1 ? 1 : 0) =>
    prefix + v.toLocaleString("en-US", { maximumFractionDigits: digits }) + suffix;
  const grid = ticks(lo, hi);
  // Enough decimals that neighbouring tick labels never round to the same text.
  const tickDigits = Math.max(0, -Math.floor(Math.log10(grid.step)));

  const years: number[] = [];
  const every = W < 600 ? 2 : 1;
  for (let yr = new Date(t0).getUTCFullYear() + 1; Date.UTC(yr, 0, 1) <= t1; yr += every) years.push(yr);
  const dates = [...new Set(all.map((p) => p.d))].sort();

  const select = (e: PointerEvent<SVGSVGElement>) => {
    const r = e.currentTarget.getBoundingClientRect();
    const vx = ((e.clientX - r.left) / r.width) * W;
    setHover(dates.reduce((a, b) => (Math.abs(x(time(b)) - vx) < Math.abs(x(time(a)) - vx) ? b : a)));
  };
  const at = (i: number) => (hover ? pts[i].find((p) => p.d === hover) : undefined);

  return (
    <div className="chart">
      <div className="legend" aria-hidden="true">
        {series.map((s, i) => {
          // A one-point path draws nothing, so its point always gets a dot.
          const p = at(i) ?? (pts[i].length === 1 ? pts[i][0] : undefined);
          return (
            <span key={s.kind} className={`key ${s.kind}`}>
              {s.name}
              {hover && <b>{p ? fmt(p.v) : "none"}</b>}
            </span>
          );
        })}
        {hover && <span className="when">{month(hover)}</span>}
      </div>
      <svg
        ref={ref}
        viewBox={`0 0 ${W} ${H}`}
        role="img"
        aria-label={label}
        onPointerDown={select}
        onPointerMove={select}
        // Touch fires pointerleave on release; keep a tapped readout until the next tap.
        onPointerLeave={(e) => e.pointerType === "mouse" && setHover(null)}
      >
        {grid.values.map((v) => (
          <g key={v}>
            <line className="grid" x1={PAD.l} x2={W - PAD.r} y1={y(v)} y2={y(v)} />
            <text className="axis" x={PAD.l - 10} y={y(v) + 4} textAnchor="end">
              {fmt(v, tickDigits)}
            </text>
          </g>
        ))}
        {years.map((yr) => (
          <text key={yr} className="axis" x={x(Date.UTC(yr, 0, 1))} y={H - 8} textAnchor="middle">
            {yr}
          </text>
        ))}
        {hover && (
          <line className="cursor" x1={x(time(hover))} x2={x(time(hover))} y1={PAD.t} y2={H - PAD.b} />
        )}
        {series.map((s, i) => (
          <path
            key={s.kind}
            className={`line ${s.kind}`}
            d={pts[i].map((p, j) => `${j ? "L" : "M"}${x(p.t).toFixed(1)},${y(p.v).toFixed(1)}`).join("")}
          />
        ))}
        {series.map((s, i) => {
          const p = at(i);
          return p && <circle key={s.kind} className={`dot ${s.kind}`} cx={x(p.t)} cy={y(p.v)} r={3.5} />;
        })}
      </svg>
    </div>
  );
}
