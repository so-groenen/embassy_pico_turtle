from fastapi import FastAPI, WebSocket
from fastapi.responses import HTMLResponse
import paho.mqtt.client as mqtt
import asyncio
from collections import deque
import json

class PopPushDeque:
    def __init__(self, length) -> None:
        self._queue = deque([0 for _ in range(length)])

    def data(self):
        return list(self._queue)  # type: ignore

    def insert(self, point):
        self._queue.popleft()
        self._queue.append(point)


temp_deque = PopPushDeque(10)
app  = FastAPI()

html_dashboard_external = ""
dashboard_file          = "dashboard_graph.html"
temperature_topic       = "api/temperature"

# Store connected websocket ws_clients
ws_clients: list[WebSocket] = []
loop                        = asyncio.get_event_loop()

 

#async wrapper
async def async_ws_router(payload):
    for ws in ws_clients:
        # asyncio.create_task(ws.send_text(payload))
        asyncio.create_task(ws.send_json(payload))

# MQTT callback (is run on separate thread, need to threadsafe)
def on_message(client: mqtt.Client, usertemp_deque, msg):
    try:
        payload: str = msg.payload.decode()
        print("Received:", payload)
        _, temp = payload.split()
        temp    = temp.split("°")[0]
        print(f"parsed: ({temp})")
        temp_deque.insert(float(temp))
        data =  {
            "temps" : temp_deque.data()
        }

        asyncio.run_coroutine_threadsafe(async_ws_router(json.dumps(data)), loop)

    except Exception as e:
        print(f"on_message error: {e}")

def on_connect(client, usertemp_deque, flags, rc, properties):
    if rc == 0:
        print("Connected to MQTT")
        client.subscribe(temperature_topic)
    else:
        print("Failed to connect")


def load_html(filename):
    global html_dashboard_external 
    try:
        with open(filename) as fd:
            html_dashboard_external = fd.read()
        print(f"File {filename} found and loaded successfully!")
    except OSError:
        print(f"Could not find {filename}.")

@app.websocket("/ws")
async def websocket_endpoint(websocket: WebSocket):
    await websocket.accept()
    ws_clients.append(websocket)
    try:
        while True:
            await websocket.receive_text()  # keep alive
    except:
        ws_clients.remove(websocket)

@app.get("/")
def get():
    return HTMLResponse(html_dashboard_external)

# if __name__ == "__main__":

load_html(dashboard_file)
mqtt_client = mqtt.Client(callback_api_version=mqtt.CallbackAPIVersion.VERSION2)
mqtt_client.on_connect = on_connect
mqtt_client.on_message = on_message
mqtt_client.connect("localhost", 1883, 60)
mqtt_client.loop_start()