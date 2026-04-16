from fastapi import FastAPI, WebSocket
from typing import Any
from fastapi.responses import HTMLResponse
from contextlib import asynccontextmanager
from paho.mqtt.enums import CallbackAPIVersion
import asyncio
import json
import aiomqtt
from .pop_push_deque import PopPushDeque

html_dashboard_external = ""
dashboard_file          = "dashboard_graph.html"
temperature_topic       = "api/temperature"


# Store connected websocket ws_clients
ws_clients: list[WebSocket] = []
temp_deque                  = PopPushDeque(10)





# class PopPushDeque:
#     def __init__(self, length) -> None:
#         self._queue = deque([0 for _ in range(length)])

#     def data(self):
#         return list(self._queue)  # type: ignore

#     def insert(self, point):
#         self._queue.popleft()
#         self._queue.append(point)

 
def parse_temp(payload: str) -> float:
    _, temp = payload.split()
    temp = temp.split("°")[0]
    return float(temp)

async def mqtt_to_websocket_router(message: aiomqtt.PublishPacket):
    payload: str = message.payload.decode()
    if message.topic != temperature_topic:
        print("different topic")
        return 
    
    temp = parse_temp(payload)
    temp_deque.insert(temp)  
    temps_data =  {
        "temps" : temp_deque.data()
        }
    
    print("forwarding via websockets")
    for ws in ws_clients:
        asyncio.create_task(ws.send_json(temps_data))


async def mqtt_subscriber():
    """Background task to handle MQTT messages."""
    reconnect_interval = 5  # seconds
    while True:
        try:
            async with aiomqtt.Client(hostname="localhost", port = 1883, keep_alive=60) as client:
                await client.subscribe(temperature_topic, max_qos=aiomqtt.QoS.AT_MOST_ONCE)
                print(f"sucessfully subscribed to {temperature_topic}")
                async for message in client.messages():
                    print("Received:", message.payload.decode())    # type: ignore
                    await mqtt_to_websocket_router(message)         # type: ignore
        except Exception as e:
            print(f"Connection lost: {e}. Reconnecting in {reconnect_interval}s...")
            await asyncio.sleep(reconnect_interval)

 

@asynccontextmanager
async def lifespan(app: FastAPI):
    # Start the subscriber on the FastAPI event loop
    task = asyncio.create_task(mqtt_subscriber())
    yield
    task.cancel()
    try:
        await task
    except asyncio.CancelledError:
        print("MQTT subscriber stopped.")


 
 

 
app = FastAPI(lifespan=lifespan)

 

# def on_connect(
#     client: mqtt.Client, 
#     userdata: Any, 
#     flags: dict[str, int], 
#     reason_code: mqtt.ReasonCode, 
#     properties: mqtt.Properties | None = None) -> None:

#     if reason_code == 0:
#         print("Connected to MQTT")
#         client.subscribe(temperature_topic)
#     else:
#         print("Failed to connect")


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
            received_data = await websocket.receive_text()  # keep alive
            print(received_data)
    except:
        ws_clients.remove(websocket)

@app.get("/")
async def get():
    return HTMLResponse(html_dashboard_external)
 

load_html(dashboard_file)
# mqtt_client = mqtt.Client(callback_api_version=CallbackAPIVersion.VERSION2)
# mqtt_client.on_connect = on_connect
# mqtt_client.on_message = on_message
# mqtt_client.connect("localhost", 1883, 60)
# mqtt_client.loop_start()