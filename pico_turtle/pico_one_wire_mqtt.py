 
import network
import uasyncio as asyncio
import utime
import json
from machine import Pin, ADC
from collections import deque
import machine, onewire, ds18x20, utime
from umqtt.simple import MQTTClient

# THIS IS STILL MY OLD REST_API!!! WORK IN PROGRESS TO REPLACE SENDING HTML WITH MQTT

# ===== WIFI CONFIG =====
CONFIG_FILE = "credentials.txt"
NUMPOINTS   = 20

# ===== ASSETS ====== 
DASHBOARD_FILE          = "dashboard_graph_onewire.html" 
HTML_DASHBOARD_EXTERNAL = ""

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

    def read(self, sleep_ms = 750):
        if not self.roms:
            raise ModuleNotFoundError("no rom found!")
        
        self.ds_sensor.convert_temp()
        utime.sleep_ms(sleep_ms)
        return self.ds_sensor.read_temp(self.rom0)
    
    async def read_async(self, sleep_ms = 750):
        if len(self.roms) == 0:
            raise ModuleNotFoundError("no rom found!")
        
        self.ds_sensor.convert_temp()
        await asyncio.sleep_ms(sleep_ms)
        return self.ds_sensor.read_temp(self.rom0)

# ===== UTILITY CLASSES ====== 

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

class TempQueue:
    def __init__(self, length) -> None:
        self._queue = deque((), length)
        for _ in range(length):
            self._queue.append(0)

    def data(self):
        return list(self._queue)  # type: ignore

    def insert(self, point):
        self._queue.popleft()
        self._queue.append(point)


# ===== WIFI CONNECT =====
class WifiCredentials:
    def __init__(self, filename: str) -> None:
        self.filename = filename
        self._ssid     = ""
        self._password = ""
    
    def ssid(self):
        if not self._ssid:
            raise FileNotFoundError("SSID is empty")
        return self._ssid
    
    def password(self):
        if not self._password:
            raise FileNotFoundError("password is empty")
        return self._password

    def load(self): 
        try:
            with open(self.filename) as fd:
                lines = fd.readlines()
                if(len(lines)>1):
                    self._ssid     = lines[0].strip()
                    self._password = lines[1].strip()
                    print(f"Password loaded: File {self.filename} found and loaded successfully!")
                else:
                    print("Could not find")
        except OSError:
            print(f"Could not find file {self.filename}  on the Pico filesystem.")


def connect_wifi(credentials: WifiCredentials):
    wlan = network.WLAN(network.STA_IF)
    wlan.active(True)
    wlan.connect(credentials.ssid(), credentials.password())

    print("Connecting to WiFi...")
    while not wlan.isconnected():
        utime.sleep(1)

    print("Connected:", wlan.ifconfig()[0])



DEBUG = True
def debug_print(line):
    if DEBUG:
        print("DEBUG: " + line) 



# ===== HARDWARE =====
led            = Pin(2, Pin.OUT)
sensor_temp    = ADC(4)
start_time     = utime.ticks_ms()
temp_update_ms = 500
one_wire       = OneWire(machine.Pin(3))

# ===== OBSERVABLES =====
core_temperature    = GuardLockValue(0)
onewire_temperature = GuardLockValue(0)
temp_array          = TempQueue(NUMPOINTS)

# ===== UTILITIES =====
def load_html(filename):
    global HTML_DASHBOARD_EXTERNAL 
    try:
        with open(filename) as fd:
            HTML_DASHBOARD_EXTERNAL = fd.read()
        print(f"File {filename} found and loaded successfully!")
    except OSError:
        print("Could not find index.html on the Pico filesystem.")

def get_uptime():
    ms = utime.ticks_diff(utime.ticks_ms(), start_time)
    s = ms // 1000
    m = s // 60
    h = m // 60
    return f"{h}h {m%60}m {s%60}s"

def make_http_response(body, status="200 OK", content_type="text/html"):
    return f"""HTTP/1.1 {status}\r
Content-Type: {content_type}\r
Connection: close\r
\r
{body}"""


# ===== ASYNC TEMP =====

 
def compute_core_temperature():
    reading = sensor_temp.read_u16() * 3.3 / 65535
    temp = 27 - (reading - 0.706) / 0.001721
    return round(temp, 2)

async def update_core_temperatue():
    while True:
        temp = compute_core_temperature()
        await core_temperature.write(temp)
        debug_print(f"core temperature updated: {temp}")
        await asyncio.sleep_ms(temp_update_ms)

async def update_onewire_temperatue():
    while True:
        temp = await one_wire.read_async()
        await onewire_temperature.write(temp)
        debug_print(f"OneWire temperature updated: {temp}")
        await asyncio.sleep_ms(temp_update_ms)

 

 
async def get_temp_array():
    global temp_array
    print("get")
    temp_array.insert(await onewire_temperature.read())
    return temp_array.data()


 

# # ===== ROUTES =====
async def handle_status():
    onewire_temps = await get_temp_array()

    print(onewire_temps)
    data = {
        "core_temeprature" : await core_temperature.read(),
        "onewire_temperature": onewire_temps,
        "uptime": get_uptime(),
        "led": led.value()
    }
    return make_http_response(json.dumps(data), content_type="application/json")

async def handle_dashboard():
    return make_http_response(HTML_DASHBOARD_EXTERNAL)
 
async def skip_headers_get_content_length(reader):
    content_length = 0
    while True:
        line = await reader.readline()
        if line == b"\r\n":
            break
        if b"Content-Length" in line:
            content_length = int(line.split(b":")[1])
    return content_length


async def handle_led_post(body):

    data = json.loads(body)

    if data.get("state") == 1:
        led.on()
    else:
        led.off()
        return make_http_response(json.dumps({"ok": True}), content_type="application/json")

async def route_request(method, path, body):
    if path == "/api/status" and method == "GET":
        return await handle_status()

    elif path == "/api/led" and method == "POST":
        return await handle_led_post(body)

    elif path == "/":
        return await handle_dashboard()

    return make_http_response("404 Not Found", "404 NOT FOUND")



# ===== SERVER =====
async def handle_client(reader: asyncio.StreamReader, writer):
    try:
        request_line = await reader.readline()

        if not request_line:
            await writer.aclose()
            return

        request_line = request_line.decode().strip()
        debug_print(f"requestline = {request_line}")
        method, path, _ = request_line.split()

        # remove query params
        path = path.split("?")[0]

        # skip headers
        body = ""
        content_length = await skip_headers_get_content_length(reader)
        if content_length > 0:
            body = await reader.read(content_length)

        response = await route_request(method, path, body)
        await writer.awrite(response)
        await writer.drain()

    except Exception as e:
        print("Error:", e)

    finally:
        await writer.aclose()

# ===== MAIN =====
async def main():

    credentials = WifiCredentials("credentials.txt")
    credentials.load()
    connect_wifi(credentials)
    one_wire.scan()
 
    print("Starting server...")
    try:
        await asyncio.start_server(handle_client, "0.0.0.0", 80)
        asyncio.create_task(update_core_temperatue())
        asyncio.create_task(update_onewire_temperatue())

        while True:
            await asyncio.sleep(3600)
    except KeyboardInterrupt as e:
        print("exiting")

# ===== RUN =====
asyncio.run(main())
