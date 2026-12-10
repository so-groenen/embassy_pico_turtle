#! /bin/bash
PROJECT="hello_pcb"
FEATURES="use_pcb,test_sensors,uv_sensor"

cmd="cargo run --release --bin $PROJECT --features $FEATURES"

echo "Flashing: $cmd"
$cmd

