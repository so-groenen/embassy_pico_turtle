from mqtt_as import MQTTClient, config # type: ignore
import asyncio 
import network
import utime
from machine import ADC
from utilities import GuardLockValue, WifiCredentials, connect_wifi
 
 

# ==== hardware =====
sensor_temp = ADC(4)
core_temp   = GuardLockValue(0)

# ==== MQTT ==== 

TOPIC_RESULT = "api/result"
TOPIC_CLICK  = "api/click"



def compute_core_temperature():
    reading = sensor_temp.read_u16() * 3.3 / 65535
    temp = 27 - (reading - 0.706) / 0.001721
    return round(temp, 2)

async def measure_temp(temp: GuardLockValue, measure_delay_ms: int):
    while True:
        await temp.write(compute_core_temperature())
        await asyncio.sleep_ms(measure_delay_ms)
        print("measure ok")

async def send_core_temp(client: MQTTClient, temp: GuardLockValue, delay_ms: int):
    while True:
        result = await temp.read()
        await client.publish(TOPIC_RESULT, f"temperatur: {result}°C", qos = 0)
        await asyncio.sleep_ms(delay_ms)
        

async def measure_and_send(client, total_time_s: int):
    await client.publish(TOPIC_RESULT, f"START TAKING CORE TEMP", qos = 0)

    task1 = asyncio.create_task(measure_temp(core_temp, measure_delay_ms=2000))
    task2 = asyncio.create_task(send_core_temp(client, core_temp, 1000))

    print("Background tasks started. Waiting for 10 seconds...")
    await asyncio.sleep(total_time_s)
    task1.cancel()
    task2.cancel()
    await client.publish(TOPIC_RESULT, f"FINISH", qos = 0)
    print("Finito")


class MQTTAsyncMeasure:
    def __init__(self, topic: str) -> None:
        self.topic            = topic
        self.measure          = GuardLockValue(0)
        # self.callback         = measure_callback
        self.config           = {
            "measure_ms" : 1000,
            "publish_ms" : 1000,
            "callback": None,
        }
        self.measure_delay_ms = 0
        self.publish_delay_ms = 0

    async def make_measure(self, measure_cb, delay_ms: int):
        while True:
            await self.measure.write(measure_cb())
            await asyncio.sleep_ms(delay_ms)
    
    async def publish_measure(self, delay_ms: int, units: str = "", qos: int = 0, ):
        while True:
            value = await self.measure.read()
            await client.publish(self.topic, f"{value}{units}", qos=qos)
            await asyncio.sleep_ms(delay_ms)
    
    async def measure_and_send(self, client: MQTTClient, total_time_s: int = 0, units: str = "", stop_msg: str = ""):
        if self.config["callback"] is None:
            raise ValueError("config[\"Callback\"] not set")

        await client.publish(self.topic, f"START TAKING CORE TEMP", qos = 0)

        task1 = asyncio.create_task(self.make_measure(self.config["callback"], self.config["measure_ms"]))
        task2 = asyncio.create_task(self.publish_measure(self.config["publish_ms"], units))

        if total_time_s:
            await asyncio.sleep(total_time_s)
            task1.cancel()
            task2.cancel() 
            await client.publish(self.topic, stop_msg, qos = 0)
    
    def launch_measure_publish_task(self, client: MQTTClient, total_time_s: int = 0, units: str = "", stop_msg: str = ""):
        asyncio.create_task(temp_mqtt.measure_and_send(client, total_time_s, units, stop_msg))



temp_mqtt = MQTTAsyncMeasure(TOPIC_RESULT)
temp_mqtt.config["callback"]    = compute_core_temperature
temp_mqtt.config["measure_ms"]  = 1000
temp_mqtt.config["publish_ms"]  = 2000



# NOTE: async for uses generators, and awaits while the queue is empty!
async def get_messages(client: MQTTClient):  # Respond to incoming messages
    async for topic, msg, _ in client.queue: # type: ignore
        print(f"topic: {topic.decode()} => {msg.decode()}")

        if topic.decode() == TOPIC_CLICK:
            print("Measuring & Publishing core temperature in the background for 10 secs!")
            temp_mqtt.launch_measure_publish_task(client, total_time_s = 10, stop_msg="finished")
            # print("Measuring core_temp")
            # # asyncio.create_task(measure_and_send(client, total_time_s=10))
            # asyncio.create_task(temp_mqtt.measure_and_send(client, total_time_s=10))

        
async def startup(client: MQTTClient):  # Respond to connectivity being (re)established
    while True:
        await client.up.wait()  # Wait on an Event
        client.up.clear()
        await client.subscribe(TOPIC_CLICK, qos=1)  # renew subscriptions


async def main(client: MQTTClient):
    try:
        await client.connect()
    except Exception as e:
        print(f"Error: {e}")
        return
    
    for mqtt_tasks in (startup, get_messages):
        asyncio.create_task(mqtt_tasks(client))
    print("Running!")
    while True:
        await asyncio.sleep(5)
        # print('publish', n)
        # If WiFi is down the following will pause for the duration.
        # await client.publish(TOPIC_RESULT, f'{n}', qos = 1)
        # n += 1


credentials = WifiCredentials("credentials.txt")
credentials.load()
config['client_id'] = 'Molly'
config['ssid']      = credentials.ssid()  # Optional on ESP8266
config['wifi_pw']   = credentials.password()
config['server']    = '192.168.178.52'    # Change to suit e.g. 'iot.eclipse.org'
config['port']      = 1883
config["queue_len"] = 1  # Use event interface with default queue size
client = MQTTClient(config)

connect_wifi(credentials)
try:
    asyncio.run(main(client))
except KeyboardInterrupt:
    print("Goodbye")

finally:
    client.close()  # Prevent LmacRxBlk:1 errors