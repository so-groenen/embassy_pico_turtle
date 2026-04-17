
import socket
 
import paho.mqtt.client as mqtt
from paho.mqtt.enums import CallbackAPIVersion
import time
import numpy as np

# Create the generator instance
rng               = np.random.default_rng() 
TOPIC_TEMPERATURE = "api/temperature"
TOPIC_LED_STATUS  = "api/led/status"
TOPIC_LED_ACTION  = "api/led/action"

def get_temperatur(rng: np.random.Generator):
    return 20 + 15*rng.random()

# 1. Define what to do when we connect to the broker
def on_connect(client, userdata, flags, rc, properties):
    if rc == 0:
        print("Connected to MQTT Broker!")
        client.subscribe(TOPIC_TEMPERATURE) # messages gets send to self
        client.subscribe(TOPIC_LED_ACTION)
        client.subscribe(TOPIC_LED_STATUS)
    else:
        print("Failed to connect, return code %d\n", rc)

# 2. Define what to do when a message is received
def on_message(client, userdata, msg):
    print(f"Topic: {msg.topic} | Message rcvd: {msg.payload.decode()}")

    if msg.topic == TOPIC_LED_ACTION:
        if msg.payload.decode() == "ON":
            print("BLINK ACTIVATED, sending ok")
        else:
            print("BLINK DEACTIVATED, sending ok")
        client.publish(TOPIC_LED_STATUS, "hardware ok")

def main():

    # 3. Setup the client
    client = mqtt.Client(callback_api_version=CallbackAPIVersion.VERSION2)
    client.on_connect = on_connect
    client.on_message = on_message

    # 4. Connect to your Linux broker (localhost if same machine)
    client.connect("0.0.0.0", 1883, 60)

    # 5. Start the loop in the background and publish
    client.loop_start()
    

    try:
        while True:
            client.publish(TOPIC_TEMPERATURE, f"temp: {round(get_temperatur(rng),2)}°C")
            time.sleep(2)
    except Exception as e:
        print("Halted: ", e)
        client.loop_stop()
        client.disconnect()

def get_ip():
    s = socket.socket(socket.AF_INET, socket.SOCK_DGRAM)
    try:
        # Doesn't need to be reachable, just triggers local IP resolution
        s.connect(('8.8.8.8', 1))
        local_ip = s.getsockname()[0] # type: ignore
    except Exception:
        local_ip = '127.0.0.1'
    finally:
        s.close()
    print(f"Server starting on Local IP: {local_ip}")

if __name__ == "__main__":
    get_ip()
    main()
