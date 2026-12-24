const NAMES: Record<string, string> = {
  cosco: "COSCO",
  "hapag-lloyd": "Hapag-Lloyd",
  maersk: "Maersk",
  zim: "ZIM",
};

export const sentence = (s: string) =>
  s.charAt(0).toUpperCase() + s.slice(1).replace(/\.?$/, ".");

export const carrierName = (id: string) => NAMES[id] ?? id;


const MINUS = "−";
const signed = (s: string, x: number) => (x < 0 ? MINUS : "") + s;

export const pct = (x: number, digits = 1) =>
  signed(Math.abs(x).toFixed(digits) + "%", x);

/** Fraction to percent string, e.g. 0.0398 to "3.98%". */
export const frac = (x: number, digits = 2) => pct(x * 100, digits);

export const num = (x: number, digits = 2) =>
  signed(Math.abs(x).toFixed(digits), x);

/** p-value for a table cell. */
export const pval = (p: number) => (p < 0.001 ? "<0.001" : p.toFixed(3));

/** p-value for running text. */
export const pText = (p: number) =>
  p < 0.001 ? "p < 0.001" : "p = " + p.toFixed(3);

const MONTHS = [
  "Jan", "Feb", "Mar", "Apr", "May", "Jun",
  "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/** "2021-06-30" to "Jun 2021" without timezone drift. */
export const month = (iso: string) =>
  `${MONTHS[Number(iso.slice(5, 7)) - 1]} ${iso.slice(0, 4)}`;

export const day = (iso: string) =>
  `${Number(iso.slice(8, 10))} ${MONTHS[Number(iso.slice(5, 7)) - 1]} ${iso.slice(0, 4)}`;

const CONFIG_LABELS: Record<string, string> = {
  headline: "Headline (cutoff 5, lags 6)",
  cutoff_1: "Cutoff 1 day",
  cutoff_2: "Cutoff 2 days",
  cutoff_10: "Cutoff 10 days",
  lags_3: "3 monthly lags",
  lags_9: "9 monthly lags",
  ex_2020_2022: "Scored without 2020-2022",
};

export const configLabel = ({ name }: { name: string }) =>
  name.startsWith("leave_out_")
    ? "Without " + carrierName(name.slice("leave_out_".length))
    : (CONFIG_LABELS[name] ?? name);
