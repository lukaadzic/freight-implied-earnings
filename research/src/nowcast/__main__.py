"""One entry point for every stage: `python -m nowcast <stage>`."""

import runpy
import sys

STAGES = (
    "panel",
    "model",
    "evaluate",
    "backtest",
    "robustness",
    "mechanism",
    "figures",
    "export",
    "freight",
)

if len(sys.argv) != 2 or sys.argv[1] not in STAGES:
    sys.exit(f"usage: nowcast {{{','.join(STAGES)}}}")
runpy.run_module(f"nowcast.{sys.argv[1]}", run_name="__main__", alter_sys=True)
