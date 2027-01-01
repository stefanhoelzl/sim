#!/bin/bash
# quick.sh TAG...: every window but sigbench's and dmabench's mixes, against L
cd "$(dirname "$0")"; N=$(sed -n 's/^"\(.*\)" = .*/\1/p' ../../bench/numbers.toml | grep -v '^sigbench$\|^dmabench$' | grep -v "${SKIP:-^none$}")
JOBS=${JOBS:-14} uv run --no-project python windows.py L,$(echo $* | tr ' ' ,) $N
