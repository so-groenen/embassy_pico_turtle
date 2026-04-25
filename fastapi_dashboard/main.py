import socket
import json
import sqlite3
from datetime import datetime

from fastapi import FastAPI, WebSocket
from typing import Any
from fastapi.responses import HTMLResponse
from typing import Callable
from contextlib import asynccontextmanager
import asyncio
import aiomqtt
from utilities import PopPushDeque
 
HTML_DASHOBARD          = ""
DASHBOARD_FILE          = "dashboard_sensors.html"
TOPIC_SENSORS           = "api/sensors"
TOPIC_LED_RESULT        = "api/led/result"
TOPIC_LED_ACTION        = "api/led/?"
MQTT_CLIENT             = {
    "hostname"   : "localhost", 
    "port"       : 1883,
    "keep_alive" : 60
}

ONEWIRE_NUM_POINTS  = 50
HUMIDITY_NUM_POINTS = 50

# ==== data structures ====
ws_client_list: list[WebSocket]   = []
onewire_temps_queue: PopPushDeque = PopPushDeque(ONEWIRE_NUM_POINTS) # Pop left followed by push right 
humidity_queue: PopPushDeque      = PopPushDeque(HUMIDITY_NUM_POINTS) # Pop left followed by push right 


# ==== SQL ====
conn   = sqlite3.connect("onewire.db", check_same_thread=False)
cursor = conn.cursor()

cursor.execute("""
CREATE TABLE IF NOT EXISTS temperatures (
    time TEXT,
    value REAL
)
""")
conn.commit()

def save_to_db(temp):
    cursor.execute(
        "INSERT INTO temperatures VALUES (?, ?)",
        (datetime.now().isoformat(), temp)
    )
    conn.commit()


# ==== utilities ====
 
def load_html(filename):
    global HTML_DASHOBARD           
    try:
        with open(filename) as fd:
            HTML_DASHOBARD = fd.read()
        print(f"File {filename} found and loaded successfully!")
    except OSError:
        print(f"Could not find {filename}.")

def websocket_send_json(json_data: dict):
    for ws in ws_client_list:
        asyncio.create_task(ws.send_json(json_data))

async def startup_event():
    s: socket.socket = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        # Doesn't need to be reachable, just triggers local IP resolution
        s.connect(('8.8.8.8', 1))
        local_ip = s.getsockname()[0] # type: ignore
    except Exception:
        local_ip = '127.0.0.1'
    finally:
        s.close()
    print(f"Server starting on Local IP: {local_ip}")
 

# ==== MQTT ====

# Handle publications
async def websocket_to_mqtt_router(message: str, topic: str):
    async with aiomqtt.Client(**MQTT_CLIENT) as client:
        await client.publish(topic, message.encode())

def make_type_payload_dict(type: str, payload: Any) -> dict:
    return {
        "type"    : type,
        "payload" : payload
    }

# === MQTT -> Client json_parser ====
def make_updated_temperature_json(payload: str) -> dict:
    data = json.loads(payload)
    # if data["type"] != "sensors":
    #     return {}
    
    one_wire_temp = data["onewire"]
    humidity      = data["humidity"]

    save_to_db(one_wire_temp)

    onewire_temps_queue.insert(one_wire_temp)
    humidity_queue.insert(humidity)

    data["onewire"]  = onewire_temps_queue.data()
    data["humidity"] = humidity_queue.data()
    
    data["type"]    = "sensors"
    return data

def led_status_response(payload: str) -> dict:
    return make_type_payload_dict("led_status", payload)
 
class MqttSubscriberRouter:
    def __init__(self, topic: str, json_callback: Callable[[str], dict], reconnect_interval = 5) -> None:
        self.topic: str   = topic 
        self.rec_int: int = reconnect_interval
        self.json_parser  = json_callback

    async def handle_subscription(self):
        while True:
            try:
                async with aiomqtt.Client(**MQTT_CLIENT) as client:
                    await client.subscribe(self.topic, max_qos=aiomqtt.QoS.AT_MOST_ONCE)
                    print(f"sucessfully subscribed to {self.topic}")
                    async for message in client.messages():
                        payload: str = message.payload.decode() # type: ignore
                        print("Received:", payload)    
                        
                        json_data = self.json_parser(payload)
                        # route MQTT data to client's browser
                        websocket_send_json(json_data)         
                        
            except Exception as e:
                print(f"Connection lost: {e}. Reconnecting in {self.topic}s...")
                await asyncio.sleep(self.rec_int)


# ==== fast API ====

@asynccontextmanager
async def lifespan(app: FastAPI):
    # Start the subscriber on the FastAPI event loop

    sensor_router      = MqttSubscriberRouter(TOPIC_SENSORS, make_updated_temperature_json)
    led_status_router  = MqttSubscriberRouter(TOPIC_LED_RESULT, led_status_response)
    
    startup_task   = asyncio.create_task(startup_event())
    mqtt_temp_task = asyncio.create_task(sensor_router.handle_subscription())
    mqtt_led_task  = asyncio.create_task(led_status_router.handle_subscription())   

    yield
    mqtt_temp_task.cancel()
    mqtt_led_task.cancel()

    try:
        await startup_task
        await mqtt_temp_task
        await mqtt_led_task
        
    except asyncio.CancelledError:
        print("MQTT subscriber stopped.")

  
app = FastAPI(lifespan=lifespan) # type: ignore


 

@app.websocket("/ws")
async def websocket_endpoint(websocket: WebSocket):
    await websocket.accept()
    ws_client_list.append(websocket)
    try:
        while True:
            received_data = await websocket.receive_text()
            print(received_data)

            parsed_data = json.loads(received_data)
            if parsed_data["type"] == "click":
                answer = parsed_data["value"]
                print("Sending")
                await websocket_to_mqtt_router(f"{answer}", TOPIC_LED_ACTION)

    except:
        ws_client_list.remove(websocket)

@app.get("/")
async def get():
    return HTMLResponse(HTML_DASHOBARD)         
 
 
load_html(DASHBOARD_FILE)
 