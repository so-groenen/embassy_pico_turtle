import socket
import json

from fastapi import FastAPI, WebSocket
from typing import Any
from fastapi.responses import HTMLResponse
from typing import Callable
from contextlib import asynccontextmanager
import asyncio
import aiomqtt
from utilities import PopPushDeque
import uvicorn

HTML_DASHOBARD          = ""
DASHBOARD_FILE          = "dashboard_graph.html"
TOPIC_TEMPERATURE       = "api/temperature"
TOPIC_LED_STATUS        = "api/led/status"
TOPIC_LED_ACTION        = "api/led/action"
MQTT_CLIENT             = {
    "hostname"   : "localhost", 
    "port"       : 1883,
    "keep_alive" : 60
}

# ==== data structures ====
ws_client_list: list[WebSocket] = []
temp_dequeue: PopPushDeque         = PopPushDeque(10)

# ==== utilities ====

button_is_on = True
def get_toggled_state():
    global button_is_on
    button_is_on = not button_is_on
    return "ON" if button_is_on else "OFF"

def parse_temp(payload: str) -> float:
    _, temp = payload.split()
    temp = temp.split("°")[0]
    return float(temp)

def load_html(filename):
    global HTML_DASHOBARD           
    try:
        with open(filename) as fd:
            HTML_DASHOBARD          = fd.read()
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

def make_type_payload_dict(type: str, payload: Any) ->dict:
    return {
        "type"    : type,
        "payload" : payload
    }

# === MQTT -> Client json_parser ====

def make_updated_temperature_json(payload: str) -> dict:
    temp = parse_temp(payload)
    temp_dequeue.insert(temp)  
    return make_type_payload_dict("temperatures", temp_dequeue.data())

def make_click_json(payload: str) -> dict:
    return make_type_payload_dict("click", payload)
 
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

    temperatur_router  = MqttSubscriberRouter(TOPIC_TEMPERATURE, make_updated_temperature_json)
    led_status_router  = MqttSubscriberRouter(TOPIC_LED_STATUS, make_click_json)
    
    startup_task   = asyncio.create_task(startup_event())
    mqtt_temp_task = asyncio.create_task(temperatur_router.handle_subscription())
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
                answer = get_toggled_state()
                await websocket_to_mqtt_router(answer, TOPIC_LED_ACTION)

    except:
        ws_client_list.remove(websocket)

@app.get("/")
async def get():
    return HTMLResponse(HTML_DASHOBARD)         
 
# def main(): 
# if __name__ == "__main__":
    # Specify the 'app' object or the import string "main:app"
load_html(DASHBOARD_FILE)
# uvicorn.run(app, host="192.168.178.52", port=8000)
# uvicorn.run(app, host="127.0.0.1", port=8000)


