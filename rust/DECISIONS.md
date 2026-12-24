# Decisions

## ADR-001: Waive 53 obligations
Status: accepted (2026-12-24)
Context: no recorded case exercises 53 obligations: `export:research/src/nowcast/__main__.py#STAGES`, `export:research/src/nowcast/backtest.py#summarize`, `export:research/src/nowcast/backtest.py#trades`, `export:research/src/nowcast/config.py#COST_BPS_PER_SIDE`, `export:research/src/nowcast/config.py#CUTOFF_DAYS`, `export:research/src/nowcast/config.py#DERIVED_DIR`, `export:research/src/nowcast/config.py#MAX_LAG_PERIODS`, `export:research/src/nowcast/config.py#MIN_TRAIN_QUARTERS`, `export:research/src/nowcast/config.py#RIDGE_ALPHA`, `export:research/src/nowcast/evaluate.py#evaluate` and 43 more, listed in rust/obligations-decisions.toml
Decision: waived, because module functions are internals of a one-argument CLI, not a public API; every stage they serve is a recorded case and the functions are covered by the cargo tests ported from research/tests
Consequences: `app lift` no longer stops on them, and nothing proves the lifted program reproduces them; delete the entry from the decisions file to make them block again, which a change in the code of the function one names does too, for that one

## ADR-002: Waive 1 obligation
Status: accepted (2026-12-24)
Context: no recorded case exercises 1 obligation: `error:research/src/nowcast/__main__.py#(module):sys.exit(f"usage: nowcast {{{','.join(STAGES)}}}")`
Decision: waived, because the usage error is recorded by the no-stage and bad-stage cases, which exit 1 so the evidence reader skips them
Consequences: `app lift` no longer stops on it, and nothing proves the lifted program reproduces it; delete the entry from the decisions file to make it block again, which a change in the code of the function it names does too

## ADR-003: Waive 8 obligations
Status: accepted (2026-12-24)
Context: no recorded case exercises 8 obligations: `env:FRED_API_KEY`, `error:research/src/nowcast/freight.py#_get:raise`, `error:research/src/nowcast/freight.py#_get:raise AssertionError("unreachable")`, `error:research/src/nowcast/freight.py#fetch_freight:raise SystemExit( "FRED_API_KEY is not set. Get a free key a`, `error:research/src/nowcast/freight.py#fetch_freight:raise SystemExit(f"{series_id}: FRED returned HTTP {err.code`, `error:research/src/nowcast/freight.py#fetch_freight:raise SystemExit(f"{series_id}: request failed ({type(err)._`, `error:research/src/nowcast/market.py#_get:raise`, `error:research/src/nowcast/market.py#_get:raise AssertionError("unreachable")`
Decision: waived, because downloads moved to curl in the Makefile data target, which keeps the missing-key message and reports only the HTTP status; checked by hand with no key and a bad key
Consequences: `app lift` no longer stops on them, and nothing proves the lifted program reproduces them; delete the entry from the decisions file to make them block again, which a change in the code of the function one names does too, for that one

## ADR-004: Waive 6 obligations
Status: accepted (2026-12-24)
Context: no recorded case exercises 6 obligations: `error:research/src/nowcast/schemas.py#_check:raise SchemaError(f"{name}: column {column!r} must be {kind}`, `error:research/src/nowcast/schemas.py#_check:raise SchemaError(f"{name}: missing columns {missing}")`, `error:research/src/nowcast/schemas.py#_check:raise SchemaError(f"{name}: unexpected columns {extra}")`, `error:research/src/nowcast/schemas.py#_check:raise SchemaError(f"{name}: {int(dupes.sum())} duplicate row`, `error:research/src/nowcast/schemas.py#validate_fundamentals:raise SchemaError(f"fundamentals: revenue_basis must be segm`, `error:research/src/nowcast/schemas.py#validate_panel:raise SchemaError(f"panel: freight_lag columns must run frei`
Decision: waived, because pandas dtype and column checks were dropped; the Rust structs and loaders fix column layout and types at parse time
Consequences: `app lift` no longer stops on them, and nothing proves the lifted program reproduces them; delete the entry from the decisions file to make them block again, which a change in the code of the function one names does too, for that one

## ADR-005: Waive 9 obligations
Status: accepted (2026-12-24)
Context: no recorded case exercises 9 obligations: `error:research/src/nowcast/evaluate.py#evaluate:raise ValueError(f"nowcasts without actuals:\n{missing.to_st`, `error:research/src/nowcast/freight.py#load_freight:raise SystemExit(f"no freight vintages in {raw_dir}; run `ma`, `error:research/src/nowcast/fundamentals.py#_check:raise ValueError(f"{path.name} row {row}: {message}")`, `error:research/src/nowcast/fundamentals.py#_load_file:raise ValueError(f"{path.name}: columns must be {_RAW_COLUMN`, `error:research/src/nowcast/fundamentals.py#_load_file:raise ValueError(f"{path.name}: {err}") from err`, `error:research/src/nowcast/fundamentals.py#_quarter_average:raise ValueError(f"no {currency} fx rates in the quarter end`, `error:research/src/nowcast/fundamentals.py#load_fundamentals:raise ValueError(f"no fundamentals CSVs in {path}")`, `error:research/src/nowcast/model.py#fit_predict:raise ValueError(f"max_lag_periods must be a multiple of {GR`, `error:research/src/nowcast/robustness.py#check_headline:raise AssertionError(f"headline differs from committed outpu`
Decision: waived, because input guards the Rust port keeps with equivalent messages (data.rs, evaluate.rs, model.rs, robustness.rs) and the ported cargo tests exercise; recording them as cases would mean corrupting the committed data
Consequences: `app lift` no longer stops on them, and nothing proves the lifted program reproduces them; delete the entry from the decisions file to make them block again, which a change in the code of the function one names does too, for that one

## ADR-006: Attest 6 families: export, command, flag, route, env, error-path
Status: accepted (2026-12-24)
Context: the ledger cannot prove these families complete (`export`: partial, 53 listed, 1 not listed; `command`: unknown, 0 listed, 7 not listed; `flag`: unknown, 0 listed, 7 not listed; `route`: unknown, 0 listed, 5 not listed; `env`: partial, 1 listed, 5 not listed; `error-path`: partial, 23 listed, 1 not listed)
Decision: attested by a person, because the ledger also scanned dashboard/src, the React app, which is not part of the pipeline; the Python CLI is one positional stage read in __main__.py with no flags or routes, and FRED_API_KEY is its only environment variable
Consequences: `app lift` accepts the families as they are listed today; the attestation stops holding as soon as the ledger of any of them changes, and a new one is then needed
