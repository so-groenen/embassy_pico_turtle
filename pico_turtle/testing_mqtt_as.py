 
from mqtt_as import MQTTClient, config # type: ignore
import asyncio 
from machine import ADC
from utilities import GuardLockValue, WifiCredentials, connect_wifi
from utilities import MQTTAsyncMeasure
 

# ==== hardware =====
sensor_temp = ADC(4)
core_temp   = GuardLockValue(0)

def compute_core_temperature():
    reading = sensor_temp.read_u16() * 3.3 / 65535
    temp = 27 - (reading - 0.706) / 0.001721
    return round(temp, 2)

def universe_measure():
    print("Measuring ... the answer is 42!")
    return 42


# ==== MQTT ==== 
TOPIC_TEMP_RES   = "api/temp/result"
TOPIC_TEMP_QUERY = "api/temp/?"
TOPIC_UNIVERSE   = "api/universe"


# ==== MQTT_as CONFIG ==== 
credentials = WifiCredentials("credentials.txt")
credentials.load()
config['client_id'] = 'Molly'
config['ssid']      = credentials.ssid()  # Optional on ESP8266
config['wifi_pw']   = credentials.password()
config['server']    = '192.168.178.52'    # Change to suit e.g. 'iot.eclipse.org'
config['port']      = 1883
config["queue_len"] = 1  # Use event interface with default queue size

# ==== MQTT measures & publication loops ====
core_temp_mqtt = MQTTAsyncMeasure(TOPIC_TEMP_RES)   #we will publish temps to result! (publish & subscribe on different channel to avoid infinite loop)
core_temp_mqtt.config["callback"]    = compute_core_temperature
core_temp_mqtt.config["measure_ms"]  = 1000
core_temp_mqtt.config["publish_ms"]  = 2000

answer_mqtt = MQTTAsyncMeasure(TOPIC_UNIVERSE)  
answer_mqtt.config["callback"]    = universe_measure
answer_mqtt.config["measure_ms"]  = 2000
answer_mqtt.config["publish_ms"]  = 2000


# NOTE: async for uses generators, and awaits while the queue is empty!
async def message_reception(client: MQTTClient):  # Respond to incoming messages
    async for topic, msg, _ in client.queue: # type: ignore
        print(f"topic: {topic.decode()} => {msg.decode()}")

        if topic.decode() == TOPIC_TEMP_QUERY:
            print("Measuring & Publishing core temperature in the background for 10 secs!")

            core_temp_mqtt.launch_measure_publish_task(client, total_time_s = 10, stop_msg = "finished")
 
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
    answer_mqtt.launch_measure_publish_task(client, total_time_s = MQTTAsyncMeasure.INFINITE, units=" spam and eggs" )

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