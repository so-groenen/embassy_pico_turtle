
import network
import utime
from network import WLAN
from umqtt.simple import MQTTClient
import uasyncio as asyncio
import machine
import socket

 
class WifiCredentials:
    def __init__(self, filename: str) -> None:
        self.filename = filename
        self._ssid     = ""
        self._password = ""
    
    def ssid(self):
        if not self._ssid:
            raise FileNotFoundError("SSID is empty")
        return self._ssid
    
    def password(self):
        if not self._password:
            raise FileNotFoundError("password is empty")
        return self._password

    def load(self): 
        try:
            with open(self.filename) as fd:
                lines = fd.readlines()
                if(len(lines)>1):
                    self._ssid     = lines[0].strip()
                    self._password = lines[1].strip()
                    print(f"Password loaded: File {self.filename} found and loaded successfully!")
                else:
                    print("Could not find")
        except OSError:
            print(f"Could not find file {self.filename}  on the Pico filesystem.")

def connect_wifi(credentials: WifiCredentials):
    wlan = network.WLAN(network.STA_IF)
    wlan.active(True)
    wlan.connect(credentials.ssid(), credentials.password())

    print("Connecting to WiFi...")
    while not wlan.isconnected():
        utime.sleep(1)

    print("Connected:", wlan.ifconfig()[0])

# MQTT Configuration
SERVER    =  "192.168.178.52" # You can use test.mosquitto.org or others
CLIENT_ID = f"{machine.unique_id()}"
TOPIC     = b"api/temperature"
TOPIC_LED = b"api/led/status"

 

# Callback function to handle received messages
def sub_cb(topic, msg):
    print(f"Received message: {msg} on topic: {topic}")

async def main():

    credentials = WifiCredentials("credentials.txt")
    credentials.load()
    connect_wifi(credentials)

    # 1. Initialize client
    client = MQTTClient(CLIENT_ID, SERVER, port = 1883, keepalive=60)
    
    # 2. Set callback and connect
    client.set_callback(sub_cb)
    try:
        client.connect()
    except Exception as e:
        print("error:", e)
        return
    print(f"Connected to {SERVER}")

    # 3. Subscribe to topic
    client.subscribe(TOPIC)
    print(f"Subscribed to {TOPIC}")

    try:
        while True:
            # 4. Check for incoming messages (non-blocking)
            client.check_msg()
            
            # 5. Publish a message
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