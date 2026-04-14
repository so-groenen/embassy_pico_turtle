import network
import uasyncio as asyncio
import utime
import json
from machine import Pin, ADC
 
from collections import deque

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

DEBUG = True
def debug_print(line):
    if DEBUG:
        print("DEBUG: " + line) 

# Loaded from credentials.txt, need to be uploaded to pico
# ===== WIFI CONFIG =====
CONFIG_FILE = "credentials.txt"
SSID        = ""
PASSWORD    = ""

# ===== ASSETS ====== 
DASHBOARD_FILE          = "dashboard_graph.html"
HTML_DASHBOARD_EXTERNAL = ""


# ===== HARDWARE =====
led            = Pin(2, Pin.OUT)
sensor_temp    = ADC(4)
start_time     = utime.ticks_ms()
temp_update_ms = 500

# ===== WIFI CONNECT =====
def load_password(file):
    global SSID 
    global PASSWORD 
    try:
        with open(file) as fd:
            lines = fd.readlines()
            if(len(lines)>1):
                SSID     = lines[0].strip()
                PASSWORD = lines[1].strip()
                print(f"Password loaded: File {file} found and loaded successfully!")
            else:
                print("Could not find")
    except OSError:
        print("Could not find credentials on the Pico filesystem.")

def connect_wifi():
    wlan = network.WLAN(network.STA_IF)
    wlan.active(True)
    wlan.connect(SSID, PASSWORD)

    print("Connecting to WiFi...")
    while not wlan.isconnected():
        utime.sleep(1)

    print("Connected:", wlan.ifconfig()[0])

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

TEMPERATURE = 0
lock        = asyncio.Lock()

def compute_temperature():
    reading = sensor_temp.read_u16() * 3.3 / 65535
    temp = 27 - (reading - 0.706) / 0.001721
    return round(temp, 2)

async def update_temperatue():
    global TEMPERATURE 
    while True:
        async with lock:
            TEMPERATURE = compute_temperature()
            debug_print(f"temperature updated: {TEMPERATURE}")
        await asyncio.sleep_ms(temp_update_ms)

async def read_temperatue():
    async with lock:
        return TEMPERATURE  


RANDOM_TEMPS = TempQueue(10)
rand_lock = asyncio.Lock()

async def get_temp_array():
    global RANDOM_TEMPS
    print("get")
    RANDOM_TEMPS.insert(await read_temperatue())
    return RANDOM_TEMPS.data()


 

# # ===== ROUTES =====
async def handle_status():
    temps = await get_temp_array()
    print(temps)
    data = {
        "temperature": temps,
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

    load_html(DASHBOARD_FILE)
    load_password(CONFIG_FILE)
    connect_wifi()

    print("Starting server...")
    try:
        await asyncio.start_server(handle_client, "0.0.0.0", 80)
        asyncio.create_task(update_temperatue())

        while True:
            await asyncio.sleep(3600)
    except KeyboardInterrupt as e:
        print("exiting")

# ===== RUN =====
asyncio.run(main())
