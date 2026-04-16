import socket

from fastapi import FastAPI, WebSocket
from typing import Any
from fastapi.responses import HTMLResponse
from contextlib import asynccontextmanager
import asyncio
import aiomqtt
from pop_push_deque import PopPushDeque
import uvicorn

HTML_DASHOBARD          = ""
DASHBOARD_FILE          = "dashboard_graph.html"
TOPIC_LED               = "api/led"
TOPIC_TEMPERATURE       = "api/temperature"
MQTT_CLIENT             = {
    "hostname"   : "localhost", 
    "port"       : 1883,
    "keep_alive" : 60
}

# ==== data structures ====
ws_clients: list[WebSocket] = []
temp_deque:PopPushDeque     = PopPushDeque(10)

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
    for ws in ws_clients:
        asyncio.create_task(ws.send_json(json_data))

async def startup_event():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        # Doesn't need to be reachable, just triggers local IP resolution
        s.connect(('8.8.8.8', 1))
        local_ip = s.getsockname()[0]
    except Exception:
        local_ip = '127.0.0.1'
    finally:
        s.close()
    print(f"Server starting on Local IP: {local_ip}")

#handle subscription
async def mqtt_to_websocket_router(message: aiomqtt.PublishPacket):
    payload: str = message.payload.decode()
    if message.topic != TOPIC_TEMPERATURE:
        print("different topic")
        return 
    
    temp = parse_temp(payload)
    temp_deque.insert(temp)  
    temps_data =  {
        "type"  : "TEMPERATURES",
        "payload" : temp_deque.data()
        }
    
    print("forwarding via websockets")
    websocket_send_json(temps_data)

# Handle publications
async def websocket_to_mqtt_router(message: str, topic: str):
    async with aiomqtt.Client(**MQTT_CLIENT) as client:
        await client.publish(topic, message.encode())


# ==== MQTT ====

async def mqtt_subscriber():
    """Background task to handle MQTT messages."""
    reconnect_interval = 5  # seconds
    while True:
        try:
            async with aiomqtt.Client(**MQTT_CLIENT) as client:
                await client.subscribe(TOPIC_TEMPERATURE, max_qos=aiomqtt.QoS.AT_MOST_ONCE)
                print(f"sucessfully subscribed to {TOPIC_TEMPERATURE}")
                async for message in client.messages():
                    print("Received:", message.payload.decode())    # type: ignore
                    await mqtt_to_websocket_router(message)         # type: ignore
        
        except Exception as e:
            print(f"Connection lost: {e}. Reconnecting in {reconnect_interval}s...")
            await asyncio.sleep(reconnect_interval)

# ==== fast API ====

@asynccontextmanager
async def lifespan(app: FastAPI):
    # Start the subscriber on the FastAPI event loop
    startup_task = asyncio.create_task(startup_event())
    mqtt_task = asyncio.create_task(mqtt_subscriber())
    yield
    mqtt_task.cancel()
    try:
        await startup_task
        await mqtt_task
    except asyncio.CancelledError:
        print("MQTT subscriber stopped.")

  
app = FastAPI(lifespan=lifespan)


 

@app.websocket("/ws")
async def websocket_endpoint(websocket: WebSocket):
    await websocket.accept()
    ws_clients.append(websocket)
    try:
        while True:
            received_data = await websocket.receive_text()
            print(received_data)
            if received_data == "click":
                answer = get_toggled_state()
                await websocket_to_mqtt_router(answer, TOPIC_LED)
    except:
        ws_clients.remove(websocket)

@app.get("/")
async def get():
    return HTMLResponse(HTML_DASHOBARD)         
 
# def main(): 
# if __name__ == "__main__":
    # Specify the 'app' object or the import string "main:app"
load_html(DASHBOARD_FILE)
# uvicorn.run(app, host="192.168.178.52", port=8000)
# uvicorn.run(app, host="127.0.0.1", port=8000)


