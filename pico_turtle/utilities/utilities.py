import utime
import uasyncio as asyncio
import network
import machine, onewire, ds18x20, utime



# ==== Data Structures ====

class GuardLockValue:
    def __init__(self, value) -> None:
        self.value = value 
        self.lock  = asyncio.Lock()

    async def read(self):
        async with self.lock:
            return self.value

    async def write(self, value):
        async with self.lock:
            self.value = value

# ==== Wifi Helpers ====

class WifiCredentials:
    def __init__(self, filename: str) -> None:
        self.filename = filename
        self._ssid     = ""
        self._password = ""
    
    def ssid(self) -> str:
        if not self._ssid:
            raise FileNotFoundError("SSID is empty")
        return self._ssid
    
    def password(self) -> str:
        if not self._password:
            raise FileNotFoundError("password is empty")
        return self._password

    def load(self) -> None: 
        try:
            with open(self.filename) as fd:
                lines = fd.readlines()
                if(len(lines)>1):
                    self._ssid     = lines[0].strip()
                    self._password = lines[1].strip()
                    print(f"Password loaded: File {self.filename} found and loaded successfuly!")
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
        wlan.disconnect()
        wlan.connect(credentials.ssid(), credentials.password())

    print("Connected:", wlan.ifconfig()[0])


# ===== SENSORS ====== 

class OneWire:
    def __init__(self, ds_pin: machine.Pin) -> None:
        self.ds_sensor  = ds18x20.DS18X20(onewire.OneWire(ds_pin))
        self.roms: list = []      
        self.rom0       = None

    def scan(self):
        self.roms = self.ds_sensor.scan()
        if self.roms:  
            self.rom0 = self.roms[0]
        print("Found DS devices: ", self.roms)

    def read(self, sleep_ms = 750):
        if not self.roms:
            raise ModuleNotFoundError("no rom found!")
        
        self.ds_sensor.convert_temp()
        utime.sleep_ms(sleep_ms)
        return self.ds_sensor.read_temp(self.rom0)
    
    async def read_async(self, sleep_ms = 750):
        if len(self.roms) == 0:
            raise ModuleNotFoundError("no rom found!")
        
        self.ds_sensor.convert_temp()
        await asyncio.sleep_ms(sleep_ms)
        return self.ds_sensor.read_temp(self.rom0)
