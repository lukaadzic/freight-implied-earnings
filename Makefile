.DEFAULT_GOAL := help
.PHONY: help install lint format test data all figures export clean

MANIFEST := --manifest-path rust/app/Cargo.toml
NOWCAST := cargo run --quiet --release --locked $(MANIFEST) --
RAW := research/data/raw
CURL := curl -fsS --retry 1 --retry-delay 2 --max-time 30 --create-dirs
# Yahoo symbols: the four listings plus COSCO's Shanghai A share
SYMBOLS := MAERSK-B.CO HLAG.DE ZIM 1919.HK 601919.SS
FX := DEXDNUS DEXUSEU DEXCHUS DEXHKUS
FREIGHT := PCU483111483111

help:
	@echo "install  build the release binary"
	@echo "lint     rustfmt check and clippy"
	@echo "format   apply rustfmt"
	@echo "test     run the test suite"
	@echo "data     fetch raw data"
	@echo "all      rebuild every derived output"
	@echo "figures  render docs/figures from the derived outputs"
	@echo "export   write dashboard/src/data.json from the derived outputs"
	@echo "clean    remove build output"

install:
	cargo build --release --locked $(MANIFEST)

lint:
	cargo fmt --check $(MANIFEST)
	cargo clippy --locked --all-targets $(MANIFEST) -- -D warnings

format:
	cargo fmt $(MANIFEST)

test:
	cargo test --locked $(MANIFEST)

data:
	@test -n "$$FRED_API_KEY" || { echo "FRED_API_KEY is not set. Get a free key at https://fred.stlouisfed.org/docs/api/api_key.html" >&2; exit 1; }
	@end=$$(date +%s); for s in $(SYMBOLS); do \
		$(CURL) -A freight-implied-earnings-research/0.1 -o $(RAW)/prices/$$s.json \
			"https://query1.finance.yahoo.com/v8/finance/chart/$$s?period1=0&period2=$$end&interval=1d&events=div,split" || exit 1; \
	done
	@# FRED drops connections from custom User-Agents, so these keep curl's default
	@for s in $(FX); do \
		echo "fetching $$s from FRED"; \
		$(CURL) -o $(RAW)/fx/$$s.csv "https://fred.stlouisfed.org/graph/fredgraph.csv?id=$$s" || exit 1; \
	done
	@# the key goes in as data and is never echoed; on failure curl reports only the HTTP status
	@$(CURL) -G -o $(RAW)/freight/$(FREIGHT).json https://api.stlouisfed.org/fred/series/observations \
		-d series_id=$(FREIGHT) -d "api_key=$$FRED_API_KEY" -d file_type=json \
		-d realtime_start=1776-07-04 -d realtime_end=9999-12-31
	$(NOWCAST) freight

all:
	$(NOWCAST) panel
	$(NOWCAST) model
	$(NOWCAST) evaluate
	$(NOWCAST) backtest
	$(NOWCAST) robustness
	$(NOWCAST) mechanism

figures:
	$(NOWCAST) figures

export:
	$(NOWCAST) export

clean:
	cargo clean $(MANIFEST)
