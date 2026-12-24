.DEFAULT_GOAL := help
.PHONY: help install lint format test data all figures export clean

NOWCAST := cargo run --quiet --release --manifest-path rust/app/Cargo.toml --
RAW := research/data/raw
CURL := curl -fsS --retry 1 --retry-delay 2 --max-time 30 --create-dirs
# Yahoo symbols: the four listings plus COSCO's Shanghai A share
SYMBOLS := MAERSK-B.CO HLAG.DE ZIM 1919.HK 601919.SS
FX := DEXDNUS DEXUSEU DEXCHUS DEXHKUS
FREIGHT := PCU483111483111

help:
	@echo "install  sync the environment"
	@echo "lint     ruff check and format check"
	@echo "format   apply ruff fixes and formatting"
	@echo "test     run the test suite"
	@echo "data     fetch raw data"
	@echo "all      rebuild every derived output"
	@echo "figures  render docs/figures from the derived outputs"
	@echo "export   write dashboard/src/data.json from the derived outputs"
	@echo "clean    remove caches"

install:
	uv sync

lint:
	uv run ruff check .
	uv run ruff format --check .

format:
	uv run ruff check --fix .
	uv run ruff format .

test:
	uv run pytest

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
	uv run python -m nowcast panel
	uv run python -m nowcast model
	uv run python -m nowcast evaluate
	uv run python -m nowcast backtest
	uv run python -m nowcast robustness
	uv run python -m nowcast mechanism

figures:
	uv run python -m nowcast figures

export:
	uv run python -m nowcast export

clean:
	rm -rf .pytest_cache .ruff_cache
	find . -name __pycache__ -type d -not -path "./.venv/*" -prune -exec rm -rf {} +
