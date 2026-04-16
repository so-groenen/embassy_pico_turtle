
import paho.mqtt.client as mqtt
import time
import numpy as np

# Create the generator instance
rng               = np.random.default_rng() 
temperature_topic = "api/temperature"
LED_topic         = "api/LED"

def get_temperatur(rng: np.random.Generator):
    return 20 + 15*rng.random()

# 1. Define what to do when we connect to the broker
def on_connect(client, userdata, flags, rc, properties):
    if rc == 0:
        print("Connected to MQTT Broker!")
        client.subscribe(temperature_topic)
        client.subscribe(LED_topic)
    else:
        print("Failed to connect, return code %d\n", rc)

# 2. Define what to do when a message is received
def on_message(client, userdata, msg):
    print(f"Topic: {msg.topic} | Message rcvd: {msg.payload.decode()}")

    if msg.topic == LED_topic:
        if msg.payload.decode() == "ON":
            print("BLINK ACTIVATED")
        else:
            print("BLINK DEACTIVATED")

def main():

    # 3. Setup the client
    client = mqtt.Client(callback_api_version=mqtt.CallbackAPIVersion.VERSION2)
    client.on_connect = on_connect
    client.on_message = on_message

    # 4. Connect to your Linux broker (localhost if same machine)
    client.connect("localhost", 1883, 60)

    # 5. Start the loop in the background and publish
    client.loop_start()
    

    try:
        while True:
            client.publish(temperature_topic, f"temp: {round(get_temperatur(rng),2)}°C")
            time.sleep(2)
    except KeyboardInterrupt:
        client.loop_stop()
        client.disconnect()



if __name__ == "__main__":
    main()
