#! /bin/bash
PROJECT="embassy-pico-turtle"
FEATURES="use_pcb"

cmd="cargo run --release --bin $PROJECT --features $FEATURES"

echo "Flashing: $cmd"
$cmd

