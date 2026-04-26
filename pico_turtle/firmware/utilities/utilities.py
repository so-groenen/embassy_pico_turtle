import utime
import uasyncio as asyncio
import network
import machine, onewire, ds18x20, utime
from mqtt_as import MQTTClient 
import json

# ==== Data Structures ====

class GuardLockValue:
    def __init__(self, value) -> None:
        self.value = value 
        self.lock  = asyncio.Lock()

    async def read(self):
        async with self.lock:
            return self.value

    async def write(self, value):
        async with self.lock:
            self.value = value



# Copyright (c) 2018-2020 Peter Hinch
# Released under the MIT License (MIT) - see LICENSE file
# https://github.com/peterhinch/micropython-async/blob/master/v3/primitives/semaphore.py
class BinarySemaphore:
    def __init__(self, value=1):
        self._count = value
        self._event = asyncio.Event()

    async def __aenter__(self):
        await self.acquire()
        return self

    async def __aexit__(self, *args):
        self.release()
        await asyncio.sleep(0)

    async def acquire(self):
        self._event.clear()
        while self._count == 0:  # Multiple tasks may be waiting for
            await self._event.wait()  # a release
            self._event.clear()
            # When we yield, another task may succeed. In this case
            await asyncio.sleep(0)  # the loop repeats
        self._count -= 1

    def release(self):
        self._event.set()
        if not self._count:
            self._count += 1

# ==== MQTT Measure & Publish ===== 

async def default_callback(args):
    return -1

class MQTTAsyncMeasure:

    INFINITE = 0

    def __init__(self, pub_topic: str, default_measure = 0) -> None:
        self.topic            = pub_topic
        self.measure          = GuardLockValue(default_measure)
        self.config           = {
            "measure_ms"  : 1000,
            "publish_ms"  : 1000,
            "callback"    : default_callback,
            "total_time_s": MQTTAsyncMeasure.INFINITE,
            "qos"         : 0,
            "units"       : "",
            "start_msg"   : "",
            "stop_msg"    : ""
        }
        self.semaphore  = BinarySemaphore(value=0)


    async def data_ready(self):
        await self.semaphore.acquire()
        return await self.measure.read()

    async def make_measure(self, measure_coro, delay_ms: int, args = None):
        while True:
            result = await measure_coro(args)
            await self.measure.write(result)
            self.semaphore.release()
            await asyncio.sleep_ms(delay_ms)

    async def publish_measure(self, client: MQTTClient, delay_ms: int, units: str, qos: int):
        while True:
            data_dict = await self.measure.read()
 
            await client.publish(self.topic, json.dumps(data_dict), qos=qos)
            await asyncio.sleep_ms(delay_ms)
    
    async def measure_and_send(self, client: MQTTClient, total_time_s, args = None):
        if self.config["callback"] is None:
            raise OSError("config[\"Callback\"] not set")

        if self.config["start_msg"]:
            await client.publish(self.topic, self.config["start_msg"], self.config["qos"])

        task1 = asyncio.create_task(self.make_measure(self.config["callback"], self.config["measure_ms"], args))
        task2 = asyncio.create_task(self.publish_measure(client, self.config["publish_ms"], self.config["units"], self.config["qos"]))

        if total_time_s:
            await asyncio.sleep(total_time_s)
            task1.cancel()
            task2.cancel() 
            if self.config["stop_msg"]:
                await client.publish(self.topic, self.config["stop_msg"], qos = 0)
    
    def launch_measure_publish_task(self, client: MQTTClient, measure_args = None):
        return asyncio.create_task(self.measure_and_send(client, self.config["total_time_s"], measure_args))
 



# ==== Wifi Helpers ====

class WifiCredentials:
    def __init__(self, filename: str) -> None:
        self.filename = filename
        self._ssid     = ""
        self._password = ""
    
    def ssid(self) -> str:
        if not self._ssid:
            raise FileNotFoundError("SSID is empty")
        return self._ssid
    
    def password(self) -> str:
        if not self._password:
            raise FileNotFoundError("password is empty")
        return self._password

    def load(self) -> None: 
        try:
            with open(self.filename) as fd:
                lines = fd.readlines()
                if len(lines):
                    self._ssid     = lines[0].strip()
                    self._password = lines[1].strip()
                    print(f"Password loaded: File {self.filename} found and loaded successfuly!")
                else:
                    print("Could not find")
        except OSError:
            print(f"Could not find file {self.filename}  on the Pico filesystem.")


def connect_wifi(credentials: WifiCredentials, led_ok = None, led_bad = None):
    wlan = network.WLAN(network.STA_IF)
    wlan.active(True)
    wlan.connect(credentials.ssid(), credentials.password())
    utime.sleep(5)
    print("Connecting to WiFi...")
    while not wlan.isconnected():
        if led_bad:
            led_bad.toggle()
        utime.sleep(1)
        print("Reconnecting ...")
        # wlan.disconnect()
        # wlan.connect(credentials.ssid(), credentials.password())
    print("Connected:", wlan.ifconfig()[0])
    if led_ok:
        led_ok.toggle()


# ===== SENSORS ====== 

class OneWire:
    def __init__(self, ds_pin: machine.Pin) -> None:
        self.ds_sensor  = ds18x20.DS18X20(onewire.OneWire(ds_pin))
        self.roms: list = []      
        self.rom0       = None

    def scan(self):
        self.roms = self.ds_sensor.scan()
        if self.roms:  
            self.rom0 = self.roms[0]
            print("Found DS devices: ", self.roms)
            return True
        else:
            return False
        
    def read(self, sleep_ms = 750):
        if not self.roms:
            raise OSError("no rom found!")
        
        self.ds_sensor.convert_temp()
        utime.sleep_ms(sleep_ms)
        return self.ds_sensor.read_temp(self.rom0)
    
    async def read_async(self, sleep_ms = 750):
        if len(self.roms) == 0:
            raise OSError("no rom found!")
        
        self.ds_sensor.convert_temp()
        await asyncio.sleep_ms(sleep_ms)
        return self.ds_sensor.read_temp(self.rom0)
