from mqtt_as import MQTTClient, config # type: ignore
import asyncio
import network
import utime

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

TOPIC_RESULT = "api/result"
TOPIC_CLICK  = "api/click"

async def get_messages(client: MQTTClient):  # Respond to incoming messages
    # If MQTT V5is used this would read
    # async for topic, msg, retained, properties in client.queue:
    async for topic, msg, retained in client.queue: # type: ignore
        print(f"topic: {topic.decode()} => {msg.decode()}")

async def startup(client: MQTTClient):  # Respond to connectivity being (re)established
    while True:
        await client.up.wait()  # Wait on an Event
        client.up.clear()
        await client.subscribe(TOPIC_CLICK, qos=1)  # renew subscriptions


async def main(client: MQTTClient):
    try:
        await client.connect()
    except Exception as e:
        print(f"Error: {e}")
        return
    
    for coroutine in (startup, get_messages):
        asyncio.create_task(coroutine(client))
    n = 0
    while True:
        await asyncio.sleep(5)
        print('publish', n)
        # If WiFi is down the following will pause for the duration.
        await client.publish(TOPIC_RESULT, f'{n}', qos = 1)
        n += 1


credentials = WifiCredentials("credentials.txt")
credentials.load()
config['client_id'] = 'Molly'
config['ssid']      = credentials.ssid()  # Optional on ESP8266
config['wifi_pw']   = credentials.password()
config['server']    = '192.168.178.52'    # Change to suit e.g. 'iot.eclipse.org'
config['port']      = 1883
config["queue_len"] = 1  # Use event interface with default queue size
client = MQTTClient(config)
connect_wifi(credentials)
try:
    asyncio.run(main(client))
finally:
    client.close()  # Prevent LmacRxBlk:1 errors