
import network
import utime
from umqtt.simple import MQTTClient
import uasyncio as asyncio
import machine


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
            print(f"Could not find file {self.filename} on the Pico filesystem.")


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