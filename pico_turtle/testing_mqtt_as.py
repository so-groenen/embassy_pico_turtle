 
from mqtt_as import MQTTClient, config # type: ignore
import asyncio 
from machine import ADC
from utilities import WifiCredentials, connect_wifi
from utilities import MQTTAsyncMeasure
import json

# ==== hardware =====
sensor_temp = ADC(4)
 


# ==== MQTT ==== 
TOPIC_TEMP_RES   = "api/temp/result"
TOPIC_TEMP_QUERY = "api/temp/?"
TOPIC_UNIVERSE   = "api/universe"

# ==== WIFI =====
credentials = WifiCredentials("credentials.txt") # file must be on pico!
credentials.load()

# ==== mqtt_as CONFIG ==== 
config['client_id'] = 'Molly'
config['ssid']      = credentials.ssid()  # Optional on ESP8266
config['wifi_pw']   = credentials.password()
config['server']    = '192.168.178.52'    # Change to suit e.g. 'iot.eclipse.org'
config['port']      = 1883
config["queue_len"] = 1  # Use event interface with default queue size





# Continous background measure: published on "api/universe"
async def measure_universe(args):
    if args:
        print(args)

    print("Measuring ... the answer is 42!")
    data = {
        "type" : "sensor data",
        "value1": 42,
        "value2": 1337,
    }
    return json.dumps(data)

# Background measure: Only when queried on "api/temp/?" topic, result published on "api/temp/result"
async def measure_core_temperature(args):
    if args:
        print(args)

    reading = sensor_temp.read_u16() * 3.3 / 65535
    temp = 27 - (reading - 0.706) / 0.001721
    return round(temp, 2)

# ==== MQTT measures & publication loops ====
core_temp_mqtt = MQTTAsyncMeasure(TOPIC_TEMP_RES)   #we will publish temps to result! (publish & subscribe on different channel to avoid infinite loop)
core_temp_mqtt.config["callback"]     = measure_core_temperature #default callback returns -1
core_temp_mqtt.config["measure_ms"]   = 1000#ms                  #default:  1000ms
core_temp_mqtt.config["publish_ms"]   = 2000#ms                  #default:  1000ms
core_temp_mqtt.config["total_time_s"] = 10#s                     #default:  0 => Infinity
core_temp_mqtt.config["stop_msg"]     = "finished"               #optional


answer_mqtt = MQTTAsyncMeasure(TOPIC_UNIVERSE)  
answer_mqtt.config["callback"]     = measure_universe
answer_mqtt.config["measure_ms"]   = 2000#ms
answer_mqtt.config["publish_ms"]   = 2000#ms
answer_mqtt.config["total_time_s"] =  MQTTAsyncMeasure.INFINITE # == 0


# NOTE: async for uses generators, and awaits while the queue is empty!
async def message_reception(client: MQTTClient):  # Respond to incoming messages
    async for topic, msg, _ in client.queue: # type: ignore
        print(f"topic: {topic.decode()} => {msg.decode()}")

        if topic.decode() == TOPIC_TEMP_QUERY:
            print("Measuring & Publishing core temperature in the background for 10 secs!")

            core_temp_mqtt.launch_measure_publish_task(client, "got message")
 
async def startup(client: MQTTClient):  # Respond to connectivity being (re)established
    while True:
        await client.up.wait()  # Wait on an Event
        client.up.clear()
        await client.subscribe(TOPIC_TEMP_QUERY, qos=1)  # renew subscriptions


async def main(client: MQTTClient):
    try:
        await client.connect()
    except Exception as e:
        print(f"Error: {e}")
        return
    
    for mqtt_tasks in (startup, message_reception):
        asyncio.create_task(mqtt_tasks(client))

    answer_mqtt.launch_measure_publish_task(client)
    print("Running!")
    while True:
        await asyncio.sleep(5)
 


connect_wifi(credentials)

client = MQTTClient(config)

try:
    asyncio.run(main(client))
except KeyboardInterrupt:
    print("Goodbye")

finally:
    client.close()  # Prevent LmacRxBlk:1 errors