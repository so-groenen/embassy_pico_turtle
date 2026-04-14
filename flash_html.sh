#!/bin/bash

index_html=$1
if [ -z $index_html ]; then 
    echo "usage: ./flash_html.sh file.html"
    exit 1
fi 

echo "flashing: ${index_html}"
ampy --port /dev/ttyACM0/ put $index_html 