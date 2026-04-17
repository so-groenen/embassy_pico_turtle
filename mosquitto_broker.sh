#!/bin/bash

acton=$1
#args: start | stop | status

is_actif()
{
    output=$(sudo systemctl status mosquitto)
    echo "$output" | awk '/Active:/ {print $2}'
}

status=$(is_actif)

if [[ "$acton" == "start" ]]; then 
    echo "starting"
    sudo systemctl enable mosquitto
    sudo systemctl start mosquitto
elif [[ "$acton" == "stop" ]]; then 
    echo "try stopping"
    if [[ "$status" == "inactive" ]]; then 
        echo "broker inactive, nothing to do"
    else 
        sudo systemctl stop mosquitto
        echo "stopped!"
    fi
elif [[ "$acton" == "ip" ]]; then 
    echo "looking for IP containing 192.x.x.x:" 
    ifconfig | awk '/inet/ {print $2}' | grep '192'
elif [[ "$acton" == "status" ]]; then 
    status=$(is_actif)
    echo "status: $status"
    sudo systemctl status mosquitto
fi 