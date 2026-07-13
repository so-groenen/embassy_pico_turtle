#! /bin/bash

VALID_ITEMS=("hello" "lcd" "sensors" "all")
MATCH=0

usage() {
    echo "args: "hello", "lcd", "sensors", "all" "
    echo "Usage: $0 "arg" "
}

 
for item in "${VALID_ITEMS[@]}"; do
    if [[ "$1" == "$item" ]]; then
        MATCH=1
        break
    fi
done

if [[ $MATCH -eq 0 ]]; then
    usage
    exit 1
fi


option="--features"
feature=""

case "$1" in
    hello)
        echo "Hello: Testing debug probe"
        option=""
        feature=""
        ;;
    sensors)
        echo "Testing i2c, on chip adc and onewire sensors"
        feature="test_sensors"
        ;;
    lcd)
        echo "Testing st7789 lcd"
        feature="test_lcd"
        ;;
    all)
        echo "Testing debug, st7789 lcd and sensors"
        feature="test_sensors test_lcd"
        ;;
    *)
        usage
        exit 1
        ;;
esac

 
cargo run --release --bin hello_pcb --no-default-features $option "$feature"