#!/bin/bash
msg=$1

send()
{
	mosquitto_pub -h localhost -t "api/LED" -m "$1"
}

if [[ "$msg" == "ON" ||  "$msg" == "OFF" ]]; then
	send $msg
else
	echo "bad query: only ON/OFF"
fi

