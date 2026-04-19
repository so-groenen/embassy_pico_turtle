
import network
import utime
from umqtt.simple import MQTTClient
import uasyncio as asyncio
import machine
from utilities import WifiCredentials, connect_wifi

# MQTT Configuration
SERVER    =  "192.168.178.52" # You can use test.mosquitto.org or others
CLIENT_ID = f"{machine.unique_id()}"
TOPIC     = b"api/temperature"
TOPIC_LED = b"api/led/status"

 

def subscription_callback(topic, msg: bytes):
    print(f"Received message: {msg.decode()} on topic: {topic.decode()}")

async def main():

    credentials = WifiCredentials("credentials.txt")
    credentials.load()
    connect_wifi(credentials)

    client = MQTTClient(CLIENT_ID, SERVER, port = 1883, keepalive=60)
    client.set_callback(subscription_callback)
    try:
        client.connect()
    except Exception as e:
        print("error:", e)
        return
    print(f"Connected to {SERVER}")

    client.subscribe(TOPIC)
    print(f"Subscribed to {TOPIC}")

    try:
        while True:

            client.check_msg()
            print("Publishing message...")
            client.publish(TOPIC, b"Hello from MicroPython!")
            await asyncio.sleep(5)
    except Exception as e:
        print(f"Error: {e}")
    finally:
        client.disconnect()

if __name__ == "__main__":
    wlan = network.WLAN(network.STA_IF)
    print(wlan.ifconfig())
    asyncio.run(main())