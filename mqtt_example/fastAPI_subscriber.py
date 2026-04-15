from fastapi import FastAPI, WebSocket
from fastapi.responses import HTMLResponse
import paho.mqtt.client as mqtt
import asyncio

app = FastAPI()


temperature_topic = "api/temperature"

# Store connected websocket ws_clients
ws_clients = []
loop = asyncio.get_event_loop()

#async wrapper
async def async_ws_router(payload):
    for ws in ws_clients:
        asyncio.create_task(ws.send_text(payload))

# MQTT callback
def on_message(client: mqtt.Client, userdata, msg):
    try:
        payload = msg.payload.decode()
        print("Received:", payload)
        asyncio.run_coroutine_threadsafe(async_ws_router(payload), loop)

        # # Send to all websocket ws_clients
        # for ws in ws_clients:
        #     asyncio.create_task(ws.send_text(payload))
    except Exception as e:
        print(f"on_message error: {e}")

def on_connect(client, userdata, flags, rc, properties):
    if rc == 0:
        print("Connected to MQTT")
        client.subscribe(temperature_topic)
    else:
        print("Failed to connect")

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
    return HTMLResponse("""
    <!DOCTYPE html>
    <html>
    <head>
        <title>Temperature Dashboard</title>
    </head>
    <body>
        <h1>Live Temperature</h1>
        <div id="temp">Waiting...</div>

        <script>
            const ws = new WebSocket("ws://localhost:8000/ws");

            ws.onmessage = (event) => {
                document.getElementById("temp").innerText = event.data + " °C";
            };
        </script>
    </body>
    </html>
    """)

mqtt_client = mqtt.Client(callback_api_version=mqtt.CallbackAPIVersion.VERSION2)
mqtt_client.on_connect = on_connect
mqtt_client.on_message = on_message

mqtt_client.connect("localhost", 1883, 60)
mqtt_client.loop_start()