import { useState } from "react";
import { Chart, type Series } from "./Chart";
import { LagExplorer } from "./LagExplorer";
import raw from "./data.json";
import {
  carrierName,
  configLabel,
  day,
  frac,
  month,
  num,
  pct,
  pText,
  pval,
  sentence,
} from "./format";
import type {
  Backtest,
  Mechanism,
  Data,
  Metric,
  Model,
  MetricAccuracy,
  Placebo,
  Robustness,
} from "./types";

const REPO = "https://github.com/lukaadzic/freight-implied-earnings";
const MODELS: Model[] = ["naive", "seasonal", "dl"];
const MODEL_LABEL: Record<Model, string> = {
  naive: "naive",
  seasonal: "seasonal",
  dl: "dl",
};
const SERIES_NAME: Record<Model, string> = {
  dl: "dl nowcast",
  naive: "naive (last quarter)",
  seasonal: "seasonal (same quarter last year)",
};

const lowest = (values: number[]) => Math.min(...values);

/** Lead or lag, in quarters, where the pooled index-to-carrier correlation peaks. */
const pooledPeak = (d: Data) => {
  const pooled = d.mechanism.lead_lag.by_k.pooled;
  return Number(
    Object.keys(pooled).reduce((x, y) => (pooled[y].corr > pooled[x].corr ? y : x)),
  );
};

/** An interval kept on one line. A nowrap span, since Charter has no no-break space glyph. */
const between = (low: string, high: string) => <span className="nowrap">{low} to {high}</span>;

const WORDS = ["zero", "one", "two", "three", "four", "five", "six", "seven", "eight", "nine"];
/** Small counts spelled out in running text, the way a person writes them. */
const count = (n: number) => WORDS[n] ?? String(n);

const quarters = (n: number) => (n === 1 ? "a quarter" : `${n} quarters`);

/** The headline is the lead-lag finding, worded from the data so it can't drift from it. */
const headline = (k: number) =>
  k < 0
    ? `The freight index runs ${quarters(-k)} behind the carriers.`
    : k > 0
      ? `The freight index leads the carriers by ${quarters(k)}.`
      : "The freight index moves with the carriers.";

/* ---------- opening ---------- */

function Argument({ d }: { d: Data }) {
  const rev = d.accuracy.revenue;
  const m = (k: Model) => rev.models[k].pooled.mape;
  const dm = rev.dm.naive.pooled;
  const bt = d.backtest;
  const peak = pooledPeak(d);
  const p = d.mechanism.lead_lag.by_k.pooled[peak];
  const span = quarters(Math.abs(peak));
  // Same sign logic as the headline, so the two never contradict each other.
  const [match, when] =
    peak < 0
      ? ["lines up best with what they reported", `${span} earlier`]
      : peak > 0
        ? ["lines up best with what they report", `${span} later`]
        : ["moves with them", "in the same quarter"];
  const ci = bt.boot_ci95_net_ret;
  return (
    <div className="short">
      <h2>The short version</h2>
      <p>
        My nowcast misses revenue by {pct(m("dl"))} on average. Just repeating
        last quarter misses by {pct(m("naive"))}. That gap holds up under a
        Diebold-Mariano test ({pText(dm.p_value)}, {dm.n} quarters).
      </p>
      <p>
        The problem is timing. Across all {count(d.carriers.length)} carriers, the
        index {match} {when} (r = {num(p.corr, 2)}, 95% interval {between(num(p.low, 2), num(p.high, 2))}).
        {peak < 0 && " By the time it moves, the quarter is already in the filings."}
      </p>
      <p>
        So there was nothing to trade. I ran {bt.n_trades} pre-earnings trades
        and they made {frac(bt.mean_net_ret.value)} each after costs, with a 95%
        interval of {between(frac(ci.low), frac(ci.high))}
        {ci.low < 0 && ci.high > 0 ? ", which includes zero." : "."}
      </p>
    </div>
  );
}

/* ---------- carrier charts ---------- */

function CarrierSection({ d }: { d: Data }) {
  const [id, setId] = useState(d.carriers[0].id);
  const c = d.carriers.find((x) => x.id === id) ?? d.carriers[0];
  const name = carrierName(c.id);
  const n = c.oos.period.length;
  const range = `${month(c.oos.period[0])} to ${month(c.oos.period[n - 1])}`;

  const build = (metric: "revenue" | "rate"): Series[] => [
    {
      kind: "actual",
      name: "actual (reported)",
      x: c.actual.period,
      y: c.actual[metric],
    },
    ...(["naive", "seasonal", "dl"] as Model[]).map((m) => ({
      kind: m,
      name: SERIES_NAME[m],
      x: c.oos.period,
      y: c.oos[`${metric}_${m}` as const],
    })),
  ];
  const mapes = (metric: Metric) =>
    MODELS.map(
      (m) => `${MODEL_LABEL[m]} ${pct(d.accuracy[metric].models[m].carriers[c.id].mape)}`,
    ).join(", ");

  return (
    <section className="wide-section" aria-labelledby="carriers-h">
      <h2 id="carriers-h">Carrier by carrier</h2>
      <div className="tabs" role="group" aria-label="Carrier">
        {d.carriers.map((x) => (
          <button
            key={x.id}
            type="button"
            aria-pressed={x.id === c.id}
            onClick={() => setId(x.id)}
          >
            {carrierName(x.id)}
          </button>
        ))}
      </div>
      <p className="note">
        {name}: {n} out-of-sample nowcasts, fiscal periods {range}. The actual
        line covers all {c.actual.period.length} quarters {name} reported. The
        forecasts start once the model has enough history to fit.
      </p>

      <div className="pair">
      <figure>
        <figcaption>
          Revenue per TEU, USD, {name} (n = {n}, out of sample)
        </figcaption>
        <Chart
          series={build("rate")}
          prefix="$"
          label={`Line chart of ${name} revenue per TEU in US dollars, reported against the dl, naive and seasonal nowcasts, ${n} out-of-sample quarters.`}
        />
        <p className="summary">
          Mean absolute percentage error, revenue per TEU: {mapes("rate_per_teu")}.
        </p>
      </figure>

      <figure>
        <figcaption>
          Revenue, USD billions, {name} (n = {n}, out of sample)
        </figcaption>
        <Chart
          series={build("revenue")}
          divisor={1e9}
          prefix="$"
          suffix="bn"
          label={`Line chart of ${name} revenue in billions of US dollars, reported against the dl, naive and seasonal nowcasts, ${n} out-of-sample quarters.`}
        />
        <p className="summary">
          Mean absolute percentage error, revenue: {mapes("revenue")}.
        </p>
      </figure>
      </div>
    </section>
  );
}

/* ---------- accuracy ---------- */

function MapeRow({
  label,
  rev,
  rate,
  n,
  id,
}: {
  label: string;
  rev: MetricAccuracy["models"];
  rate: MetricAccuracy["models"];
  n: number;
  id: string | null;
}) {
  const get = (a: MetricAccuracy["models"], m: Model) =>
    id ? a[m].carriers[id].mape : a[m].pooled.mape;
  const cells = (a: MetricAccuracy["models"], key: string) => {
    const vals = MODELS.map((m) => get(a, m));
    const best = lowest(vals);
    return vals.map((v, i) => (
      <td key={key + i} className={v === best ? "best" : undefined}>
        {num(v, 1)}
      </td>
    ));
  };
  return (
    <tr>
      <th scope="row">{label}</th>
      {cells(rev, "r")}
      {cells(rate, "t")}
      <td>{n}</td>
    </tr>
  );
}

function AccuracySection({ d }: { d: Data }) {
  const { revenue, rate_per_teu: rate } = d.accuracy;
  const ids = d.sample.carriers;
  // Carriers where repeating last quarter has the lowest revenue error of the three forecasts.
  const naiveWins = ids.filter(
    (id) => revenue.models.naive.carriers[id].mape === lowest(MODELS.map((m) => revenue.models[m].carriers[id].mape)),
  ).length;
  return (
    <section aria-labelledby="accuracy-h">
      <h2 id="accuracy-h">
        Repeating last quarter beat the model{" "}
        {naiveWins === ids.length ? "for every carrier" : `for ${count(naiveWins)} of ${count(ids.length)} carriers`}
      </h2>
      <div className="scroll" tabIndex={0} role="region" aria-label="Accuracy table">
        <table>
          <caption>
            Mean absolute percentage error (MAPE, %), out of sample, expanding
            window, {revenue.models.dl.pooled.n} carrier-quarters. Lower is
            better; the lowest value in each group is bold.
          </caption>
          <thead>
            <tr>
              <td rowSpan={2} />
              <th scope="colgroup" colSpan={3}>
                Revenue
              </th>
              <th scope="colgroup" colSpan={3}>
                Revenue per TEU
              </th>
              <th scope="col" rowSpan={2}>
                n
              </th>
            </tr>
            <tr>
              {[0, 1].flatMap((g) =>
                MODELS.map((m) => (
                  <th key={`${g}${m}`} scope="col">
                    {MODEL_LABEL[m]}
                  </th>
                )),
              )}
            </tr>
          </thead>
          <tbody>
            {d.sample.carriers.map((id) => (
              <MapeRow
                key={id}
                id={id}
                label={carrierName(id)}
                rev={revenue.models}
                rate={rate.models}
                n={revenue.models.dl.carriers[id].n}
              />
            ))}
            <MapeRow
              id={null}
              label="Pooled"
              rev={revenue.models}
              rate={rate.models}
              n={revenue.models.dl.pooled.n}
            />
          </tbody>
        </table>
      </div>

      <div className="scroll" tabIndex={0} role="region" aria-label="Significance table">
        <table>
          <caption>
            Does dl beat the baselines? Diebold-Mariano test on pooled
            absolute-error differences (a small p-value with dl worse means the
            baseline is better), and the share of carrier-quarters in which dl
            was closer to the reported value. Out of sample.
          </caption>
          <thead>
            <tr>
              <td rowSpan={2} />
              <th scope="colgroup" colSpan={2}>
                DM p-value, dl vs
              </th>
              <th scope="colgroup" colSpan={2}>
                dl closer than
              </th>
            </tr>
            <tr>
              <th scope="col">naive</th>
              <th scope="col">seasonal</th>
              <th scope="col">naive</th>
              <th scope="col">seasonal</th>
            </tr>
          </thead>
          <tbody>
            {(
              [
                ["Revenue", revenue],
                ["Revenue per TEU", rate],
              ] as const
            ).map(([label, a]) => (
              <tr key={label}>
                <th scope="row">{label}</th>
                <td>
                  {pval(a.dm.naive.pooled.p_value)} (n = {a.dm.naive.pooled.n})
                </td>
                <td>
                  {pval(a.dm.seasonal.pooled.p_value)} (n ={" "}
                  {a.dm.seasonal.pooled.n})
                </td>
                <td>
                  {frac(a.beat_share.naive.share, 0)} (n = {a.beat_share.naive.n})
                </td>
                <td>
                  {frac(a.beat_share.seasonal.share, 0)} (n ={" "}
                  {a.beat_share.seasonal.n})
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
    </section>
  );
}

/* ---------- mechanism ---------- */

function MechanismSection({ m, dlMape }: { m: Mechanism; dlMape: number }) {
  const pooled = m.lead_lag.by_k.pooled;
  const ks = Object.keys(pooled).map(Number).sort((a, b) => a - b);
  const peakOf = (by: Record<string, { corr: number }>) =>
    ks.reduce((best, k) => (by[k].corr > by[best].corr ? k : best), ks[0]);
  const peak = peakOf(pooled);
  const carriers = Object.keys(m.lead_lag.by_k).filter((c) => c !== "pooled");
  const allSame = carriers.every((c) => peakOf(m.lead_lag.by_k[c]) === peak);
  const p = pooled[peak];
  const r = m.rematch;
  const pt = m.pass_through.by_carrier;
  const hl = (c: string) => pt[c]?.half_life_quarters;
  return (
    <section aria-labelledby="mechanism-h">
      <h2 id="mechanism-h">Why the index misleads</h2>
      <p>
        This was a second study. I wrote down its tests and the results I
        expected before any of its code ran.
      </p>
      <div className="mech">
      <figure>
      <ol className="bars" aria-label="Correlation by lead or lag">
        {ks.map((k) => {
          const c = pooled[k].corr;
          return (
            <li key={k} className={k === peak ? "peak" : undefined}>
              <span className="k">{k > 0 ? `+${k}` : k}</span>
              <span className="track">
                <span
                  className="bar"
                  style={{
                    left: `${50 + Math.min(c, 0) * 50}%`,
                    width: `${Math.abs(c) * 50}%`,
                  }}
                />
              </span>
              <span className="v">{num(c, 2)}</span>
            </li>
          );
        })}
      </ol>
      <figcaption>
        Correlation of the quarterly freight change with carriers' revenue per
        TEU change k quarters later, pooled, n = {p.n} at the peak. Negative k
        means carriers move first.
      </figcaption>
      </figure>
      <div className="findings">
        <p>
          The index lines up best with what carriers reported{" "}
          {quarters(Math.abs(peak))} {peak < 0 ? "earlier" : "later"}:
          correlation {num(p.corr, 2)}, 95% interval{" "}
          {between(num(p.low, 2), num(p.high, 2))}
          {allSame && ". Every carrier peaks at the same lag"}.
        </p>
        <p>
          I tried fixing the timing by predicting the change from last
          quarter's actual instead. Revenue error drops from {pct(dlMape)} to{" "}
          {pct(r.dl_chg.revenue_mape)}, still worse than{" "}
          {pct(r.naive_same_quarters.revenue_mape)} for repeating last quarter
          (Diebold-Mariano {pText(r.dm_vs_naive.p_value)}, {r.dm_vs_naive.n}{" "}
          quarters).
        </p>
        <p>
          How long a freight move takes to show up, as a half-life: Maersk{" "}
          {hl("maersk") != null ? `${num(hl("maersk")!, 1)} quarters` : "not identified"},
          ZIM {hl("zim") != null ? `${num(hl("zim")!, 1)} quarters` : "not identified"}.
          That ordering fits Maersk's bigger contract book, but the intervals
          are too wide for me to call it.
        </p>
      </div>
      </div>
    </section>
  );
}

/* ---------- backtest ---------- */

function BacktestSection({
  b,
  cutoffDays,
}: {
  b: Backtest;
  cutoffDays: number | null;
}) {
  const rows: [string, string][] = [
    ["Trades", String(b.n_trades)],
    ["Quarters", String(b.n_quarters)],
    ["Hit rate", frac(b.hit_rate.value, 1)],
    ["Mean gross return per trade", frac(b.mean_gross_ret.value)],
    ["Mean net return per trade", frac(b.mean_net_ret.value)],
    ["t-statistic, net return", num(b.t_stat_net_ret.value, 2)],
    [
      `Bootstrap 95% interval, net return (${b.boot_ci95_net_ret.n_boot.toLocaleString("en-US")} resamples)`,
      `${frac(b.boot_ci95_net_ret.low)} to ${frac(b.boot_ci95_net_ret.high)}`,
    ],
    [
      "Excess return on signal: slope, t, p",
      `${num(b.excess_on_signal.slope, 3)}, ${num(b.excess_on_signal.t, 2)}, ${num(b.excess_on_signal.p, 2)}`,
    ],
  ];
  const ci = b.boot_ci95_net_ret;
  return (
    <section aria-labelledby="backtest-h">
      <h2 id="backtest-h">Would it have made money?</h2>
      <p>
        Before each earnings date I went long or short the carrier on the sign
        of its nowcast surprise against the seasonal baseline, measured
        against an equal-weight basket of the other carriers, paying{" "}
        {b.assumptions.cost_bps_per_side} bps per side. Entry was the first
        close after the cutoff
        {cutoffDays !== null && ` (${cutoffDays} trading days before results)`},
        exit the first close after results. Trades ran from {day(b.first_entry)}{" "}
        to {day(b.last_exit)}.
      </p>
      <dl className="stats">
        <div>
          <dt>Trades</dt>
          <dd>{b.n_trades}</dd>
        </div>
        <div>
          <dt>Right direction</dt>
          <dd>{frac(b.hit_rate.value, 1)}</dd>
        </div>
        <div>
          <dt>Average net return</dt>
          <dd>{frac(b.mean_net_ret.value)}</dd>
        </div>
        <div>
          <dt>95% interval</dt>
          <dd>{between(frac(ci.low), frac(ci.high))}</dd>
        </div>
      </dl>
      <details>
        <summary>All backtest numbers</summary>
      <div className="scroll" tabIndex={0} role="region" aria-label="Backtest table">
        <table className="kv">
          <caption>
            Backtest summary, {b.n_trades} trades, {b.assumptions.sample}.
          </caption>
          <tbody>
            {rows.map(([k, v]) => (
              <tr key={k}>
                <th scope="row">{k}</th>
                <td>{v}</td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      </details>
    </section>
  );
}

/* ---------- robustness ---------- */

function PlaceboTable({ p }: { p: Placebo }) {
  const rows: [string, number, number, number, (x: number) => string][] = [
    ["Hit rate", p.hit_rate_p2_5, p.hit_rate_p97_5, p.actual_hit_rate, (x) => frac(x, 1)],
    ["Mean net return per trade", p.mean_net_ret_p2_5, p.mean_net_ret_p97_5, p.actual_mean_net_ret, (x) => frac(x)],
    ["dl revenue MAPE (%)", p.dl_revenue_mape_p2_5, p.dl_revenue_mape_p97_5, p.actual_dl_revenue_mape, (x) => num(x, 1)],
  ];
  return (
    <div className="scroll" tabIndex={0} role="region" aria-label="Placebo table">
      <table>
        <caption>
          Placebo: {p.n_draws.toLocaleString("en-US")} random draws (seed{" "}
          {p.seed}). The 2.5th to 97.5th percentile range of the placebo
          against the actual result.
        </caption>
        <thead>
          <tr>
            <td />
            <th scope="col">2.5th pct</th>
            <th scope="col">97.5th pct</th>
            <th scope="col">Actual</th>
          </tr>
        </thead>
        <tbody>
          {rows.map(([label, lo, hi, actual, f]) => (
            <tr key={label}>
              <th scope="row">{label}</th>
              <td>{f(lo)}</td>
              <td>{f(hi)}</td>
              <td>{f(actual)}</td>
            </tr>
          ))}
        </tbody>
      </table>
    </div>
  );
}

function RobustnessSection({ r }: { r: Robustness }) {
  const mape3 = (key: "revenue_mape" | "rate_mape") => (
    <>
      {MODELS.map((m) => (
        <th key={key + m} scope="col">
          {MODEL_LABEL[m]}
        </th>
      ))}
    </>
  );
  return (
    <details className="appendix">
      <summary>
        Every robustness check: {r.configs.length} specifications and{" "}
        {r.placebo.n_draws.toLocaleString("en-US")} placebo draws
      </summary>
      <p className="note">{sentence(r.note)}</p>
      <div className="scroll" tabIndex={0} role="region" aria-label="Robustness table">
        <table className="wide">
          <caption>
            Alternative specifications, out of sample. MAPE in %. One row per
            configuration; n is the number of quarters and trades in that
            configuration.
          </caption>
          <thead>
            <tr>
              <th scope="col" rowSpan={2}>Configuration</th>
              <th scope="col" rowSpan={2}>Quarters</th>
              <th scope="colgroup" colSpan={3}>Revenue MAPE</th>
              <th scope="colgroup" colSpan={3}>Rate MAPE</th>
              <th scope="colgroup" colSpan={2}>DM p, dl vs</th>
              <th scope="col" rowSpan={2}>Trades</th>
              <th scope="col" rowSpan={2}>Hit rate</th>
              <th scope="col" rowSpan={2}>Mean net</th>
              <th scope="col" rowSpan={2}>t</th>
              <th scope="col" rowSpan={2}>Bootstrap 95%</th>
            </tr>
            <tr>
              {mape3("revenue_mape")}
              {mape3("rate_mape")}
              <th scope="col">naive</th>
              <th scope="col">seasonal</th>
            </tr>
          </thead>
          <tbody>
            {r.configs.map((c) => (
              <tr key={c.name}>
                <th scope="row">{configLabel(c)}</th>
                <td>{c.n_quarters}</td>
                {MODELS.map((m) => (
                  <td key={"v" + m}>{num(c.revenue_mape[m], 1)}</td>
                ))}
                {MODELS.map((m) => (
                  <td key={"t" + m}>{num(c.rate_mape[m], 1)}</td>
                ))}
                <td>{pval(c.dm_p_dl_vs_naive)}</td>
                <td>{pval(c.dm_p_dl_vs_seasonal)}</td>
                <td>{c.n_trades}</td>
                <td>{frac(c.hit_rate, 0)}</td>
                <td>{frac(c.mean_net_ret)}</td>
                <td>{num(c.t_stat_net_ret, 2)}</td>
                <td>
                  {frac(c.boot_low)} to {frac(c.boot_high)}
                </td>
              </tr>
            ))}
          </tbody>
        </table>
      </div>
      <PlaceboTable p={r.placebo} />
    </details>
  );
}

/* ---------- page ---------- */

function Models({ d }: { d: Data }) {
  return (
    <section aria-labelledby="models-h">
      <h2 id="models-h">What I compared</h2>
      <p>
        Three forecasts for every carrier quarter, each using only data that
        was public shortly before the earnings release.
      </p>
      <dl className="models">
        <dt>dl, the model</dt>
        <dd>
          Per-carrier ridge regression of revenue per TEU on lagged monthly
          readings of the BLS deep-sea freight PPI, refit on an expanding
          window. Revenue is the predicted rate times same-quarter-last-year
          volume.
        </dd>
        <dt>naive</dt>
        <dd>The most recent reported quarter, carried forward.</dd>
        <dt>seasonal</dt>
        <dd>The same quarter one year earlier.</dd>
      </dl>
      <p className="note">{sentence(d.sample.note)}</p>
    </section>
  );
}

const data = raw as unknown as Data;
const worseThanNaive =
  data.accuracy.revenue.models.dl.pooled.mape >
  data.accuracy.revenue.models.naive.pooled.mape;
const scrambledBetter =
  data.robustness != null &&
  data.robustness.placebo.dl_revenue_mape_p97_5 <
    data.robustness.placebo.actual_dl_revenue_mape;

export function App() {
  return (
    <>
      <header>
        <p className="byline">
          <a href="https://github.com/lukaadzic">Luka Adzic</a>
          <span>Data through {month(data.sample.last_fiscal_period_end)}</span>
          <a href={REPO}>Code and data</a>
        </p>
        <h1>{headline(pooledPeak(data))}</h1>
        <p className="lede">
          I wanted to know whether a public freight price index could tell you
          what Maersk, Hapag-Lloyd, COSCO and ZIM will report before they report
          it. Using only the data you'd have had at the time, it{" "}
          {worseThanNaive ? "can't. It does worse than just repeating last quarter" : "can. It beats repeating last quarter"}
          {scrambledBetter && ", and scrambling the index makes it better"}.
          Drag the slider to see why.
        </p>
      </header>
      <main>
        <LagExplorer d={data} />
        <Argument d={data} />
        <Models d={data} />
        <CarrierSection d={data} />
        <AccuracySection d={data} />
        <MechanismSection
          m={data.mechanism}
          dlMape={data.accuracy.revenue.models.dl.pooled.mape}
        />
        <BacktestSection
          b={data.backtest}
          cutoffDays={
            data.robustness?.configs.find((c) => c.name === "headline")
              ?.cutoff_days ?? null
          }
        />
        {data.robustness && <RobustnessSection r={data.robustness} />}
      </main>
      <footer>
        <p>
          I'm <a href="https://github.com/lukaadzic">Luka Adzic</a>. The code,
          data and method are at <a href={REPO}>{REPO.replace("https://", "")}</a>,
          and every number on this page is rebuilt from them.
        </p>
        <p>
          Revenue and volume come from company filings, the freight index is the
          BLS producer price index for deep-sea freight (via FRED and ALFRED),
          and prices are from Yahoo Finance. None of this is investment advice.
        </p>
      </footer>
    </>
  );
}
