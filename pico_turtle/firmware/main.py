 
from htu21d.htu21d import HTU21D
from mqtt_as import MQTTClient, config # type: ignore
import asyncio 
import machine 
import utime
from utilities import WifiCredentials, connect_wifi
from utilities import MQTTAsyncMeasure
from utilities import OneWire
import json

# ==== hardware =====
sensor_temp = machine.ADC(4)
one_wire    = OneWire(machine.Pin(3))
led_blue    = machine.Pin(2, machine.Pin.OUT) 
led_red     = machine.Pin(11, machine.Pin.OUT) 
start_time  = utime.ticks_ms()
i2c0_sda    = machine.Pin(16)
i2c0_scl    = machine.Pin(17)
i2c0        = machine.I2C(0, sda=i2c0_sda, scl=i2c0_scl)
htu21d      = HTU21D(0x40, i2c0)

def measure_core_temperature():
    reading = sensor_temp.read_u16() * 3.3 / 65535
    temp = 27 - (reading - 0.706) / 0.001721
    return round(temp, 2)


# ==== MQTT "Measures" ==== 
async def toggle_led(led: machine.Pin):
    led.toggle()
    return led.value()

def get_uptime():
    ms = utime.ticks_diff(utime.ticks_ms(), start_time)
    s = ms // 1000
    m = s // 60
    h = m // 60
    return f"{h}h {m%60}m {s%60}s"

# Continous background measure: published on "api/sensors"
async def measure_sensors(args):

    measurements = htu21d.measurements
    data = {
        "type"   : "sensors",
        "uptime" : get_uptime(),
        "onewire": await one_wire.read_async(),
        "core"   : measure_core_temperature(),
        "temp_ext": measurements['t'],
        "humidity": measurements['h'],
    }
    print(data["humidity"])
    return json.dumps(data)
 
# ==== MQTT Topics ==== 
TOPIC_LED_RES   = "api/led/result"
TOPIC_LED_QUERY = "api/led/?"
TOPIC_SENSORS   = "api/sensors"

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

# ==== MQTT measures & publication loops ====
led_mqtt = MQTTAsyncMeasure(TOPIC_LED_RES)   #we will publish temps to result! (publish & subscribe on different channel to avoid infinite loop)
led_mqtt.config["callback"]     = toggle_led #default callback returns -1
led_mqtt.config["measure_ms"]   = 1000#s     #default:  1000ms
led_mqtt.config["publish_ms"]   = 1000#ms    #default:  1000ms
led_mqtt.config["total_time_s"] = 10#s       #default:  0 => Infinity
led_mqtt.config["stop_msg"]     = "finished" #optional


background_mqtt_sensors = MQTTAsyncMeasure(TOPIC_SENSORS)  
background_mqtt_sensors.config["callback"]     = measure_sensors
background_mqtt_sensors.config["measure_ms"]   = 2000#ms
background_mqtt_sensors.config["publish_ms"]   = 2000#ms
background_mqtt_sensors.config["total_time_s"] = MQTTAsyncMeasure.INFINITE # == 0


# NOTE: async for uses generators, and awaits while the queue is empty!
async def message_reception(client: MQTTClient):  # Respond to incoming messages
    async for topic, msg, _ in client.queue: # type: ignore
        print(f"topic: {topic.decode()} => {msg.decode()}")

        if topic.decode() == TOPIC_LED_QUERY:
            print("Measuring & Publishing core temperature in the background for 10 secs!")
            if msg.decode() == "11":
                led_mqtt.launch_measure_publish_task(client, led_red)
            if msg.decode() == "2":
                led_mqtt.launch_measure_publish_task(client, led_blue)

async def startup(client: MQTTClient):  # Respond to connectivity being (re)established
    while True:
        await client.up.wait()  # Wait on an Event
        client.up.clear()
        await client.subscribe(TOPIC_LED_QUERY, qos=1)  # renew subscriptions


async def main(client: MQTTClient):
    connect_wifi(credentials, led_ok=led_blue, led_bad=led_red)

    try:
        await client.connect()
    except Exception as e:
        print(f"Error: {e}")
        return
    
    led_blue.toggle()
    one_wire.scan()
    for mqtt_tasks in (startup, message_reception):
        asyncio.create_task(mqtt_tasks(client))

    background_mqtt_sensors.launch_measure_publish_task(client)
    print("Running!")
    while True:
        await asyncio.sleep(5)
 



client = MQTTClient(config)
led_red.low()
led_blue.low()

try:
    asyncio.run(main(client))
except KeyboardInterrupt:
    print("Goodbye")
    led_red.low()
    led_blue.low()
finally:
    client.close()  