 
from htu21d.htu21d import HTU21D
from mqtt_as import MQTTClient, config # type: ignore
from fonts import vga2_bold_16x32 as font
from fonts import vga1_8x16 as font_small
import asyncio 
import machine 
import utime
from utilities import WifiCredentials, connect_wifi
from utilities import MQTTAsyncMeasure
from utilities import OneWire

import st7789
import tft_config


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
tft         = tft_config.config(1)
bl          = machine.Pin(4, machine.Pin.OUT)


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
        "onewire": await one_wire.read_async(sleep_ms = 1000),
        "core"   : measure_core_temperature(),
        "temp_ext": measurements['t'],
        "humidity": measurements['h'],
    }
    return data
 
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
background_mqtt_sensors.config["measure_ms"]   = 500#ms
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


def get_text_y(n: int):
    return 10 + n*(10 + font.HEIGHT)

async def main(client: MQTTClient):

    
    if one_wire.scan():
        print("One Wire init!")
        print(f"Testing onewire: {one_wire.read(sleep_ms = 1000)}")
    else:
        raise OSError("One Wire could not be found")

    connect_wifi(credentials, led_ok=led_blue, led_bad=led_red)


    try:
        await client.connect()
    except Exception as e:
        print(f"Error: {e}")
        return


    tft.init()
    tft.fill(st7789.BLACK)
    tft.off()
    
    
    for mqtt_tasks in (startup, message_reception):
        asyncio.create_task(mqtt_tasks(client))

    background_mqtt_sensors.launch_measure_publish_task(client) 
    print("Running!")
    bl.high()
    while True:

        data = await background_mqtt_sensors.data_ready()


        probe = f"Probe: {round(data["onewire"],2)}C"
        ext   = f"Ext.: {round(data["temp_ext"],2)}C"
        humid = f"Hmdty: {round(data["humidity"],1)}%"

        uptime = f"Up: {data['uptime']}"
        core  = f"Core: {data["core"]}C"

        tft.text(font,
                 "Ext. sensors:",
                 10,
                 get_text_y(0),
                 st7789.RED,
                 st7789.BLACK)
        tft.text(font,
                 probe,
                 10,
                 get_text_y(1),
                 st7789.YELLOW,
                 st7789.BLACK)
        tft.text(font,
                 ext,
                 10,
                 get_text_y(2),
                 st7789.YELLOW,
                 st7789.BLACK)
        tft.text(font,
                 humid,
                 10,
                 get_text_y(3),
                 st7789.YELLOW,
                 st7789.BLACK)
        tft.text(font_small,
                 core,
                 10,
                 get_text_y(4),
                 st7789.GREEN,
                 st7789.BLACK)
        tft.text(font_small,
                 uptime,
                 10,
                 get_text_y(4) + font_small.HEIGHT,
                 st7789.GREEN,
                 st7789.BLACK)
        # tft.text(font,
        #          uptime,
        #          10,
        #          get_text_y(6),
        #          st7789.YELLOW,
        #          st7789.BLUE)
        print(f"Got some data: {data}")
        await asyncio.sleep_ms(100)


client = MQTTClient(config)
led_red.low()
led_blue.low()

try:
    asyncio.run(main(client))
except KeyboardInterrupt:
    print("Goodbye")
    tft.fill(st7789.BLACK)
    led_red.low()
    led_blue.low()
finally:
    client.close()  