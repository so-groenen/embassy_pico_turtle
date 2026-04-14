import network
import uasyncio as asyncio
import utime
import json
from machine import Pin, ADC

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
DASHBOARD_FILE          = "dashboard.html"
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
    global TEMPERATURE 
    async with lock:
        return TEMPERATURE  


# # ===== ROUTES =====
async def handle_status():
    data = {
        "temperature": await read_temperatue(),
        "uptime": get_uptime(),
        "led": led.value()
    }
    return make_http_response(json.dumps(data), content_type="application/json")


async def handle_dashboard():
    return make_http_response(HTML_DASHBOARD_EXTERNAL)

# async def handle_dashboard_():
#     html = """<!DOCTYPE html>
# <html>
# <head>
#     <title>Pico Dashboard</title>
#     <meta name="viewport" content="width=device-width, initial-scale=1">

#     <style>
#         body {
#             font-family: Arial, sans-serif;
#             background: #0f172a;
#             color: #e2e8f0;
#             margin: 0;
#             padding: 20px;
#             text-align: center;
#         }

#         h1 {
#             margin-bottom: 20px;
#         }

#         .card {
#             background: #1e293b;
#             padding: 15px;
#             margin: 10px auto;
#             border-radius: 10px;
#             max-width: 300px;
#             box-shadow: 0 4px 10px rgba(0,0,0,0.3);
#         }

#         .value {
#             font-size: 1.5em;
#             margin-top: 5px;
#         }

#         button {
#             margin-top: 20px;
#             padding: 10px 20px;
#             border: none;
#             border-radius: 8px;
#             background: #38bdf8;
#             color: black;
#             font-size: 1em;
#             cursor: pointer;
#         }

#         button:active {
#             transform: scale(0.98);
#         }
#     </style>
# </head>

# <body>
#     <h1> Pico Dashboard</h1>

#     <div class="card">
#         <div> Temperature</div>
#         <div class="value" id="temp">-- °C</div>
#     </div>

#     <div class="card">
#         <div> Uptime</div>
#         <div class="value" id="uptime">--</div>
#     </div>

#     <div class="card">
#         <div> LED</div>
#         <div class="value" id="led">--</div>
#     </div>

#     <button onclick="toggleLED()">Toggle LED</button>

#     <script>
#         async function fetchData() 
#         {
#             const res = await fetch('/api/status');
#             const data = await res.json();

#             document.getElementById('temp').textContent =
#                 data.temperature + " °C";
#             document.getElementById('uptime').textContent =
#                 data.uptime;

#             const ledEl = document.getElementById('led');
#             ledEl.textContent = data.led ? "ON" : "OFF";
#             ledEl.style.color = data.led ? "#22c55e" : "#ef4444";
#         }

#         async function toggleLED() 
#         {
#             const current = document.getElementById('led').textContent === "ON";

#             await fetch('/api/led', {
#                 method: 'POST',
#                 headers: { 'Content-Type': 'application/json' },
#                 body: JSON.stringify({ state: current ? 0 : 1 })
#             });

#             fetchData();
#         }

#         setInterval(fetchData, 2000);
#         fetchData();
#     </script>
# </body>
# </html>
# """
#     return make_http_response(html)


# async def handle_led_get():
#     led_val = {"led": led.value()}
#     return make_http_response(json.dumps(led_val), content_type="application/json")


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
