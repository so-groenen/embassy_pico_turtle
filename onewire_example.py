import machine, onewire, ds18x20, utime

ds_pin    = machine.Pin(3)
ds_sensor = ds18x20.DS18X20(onewire.OneWire(ds_pin))

roms: list = ds_sensor.scan()
print('Found DS devices: ', roms)

def one_wire_read(ds_sensor: ds18x20.DS18X20, rom, sleep_ms = 750):
    ds_sensor.convert_temp()
    utime.sleep_ms(sleep_ms)
    return ds_sensor.read_temp(rom)

rom = None
if(len(roms) > 0):
    rom = roms[0]


while True:

    tempC = one_wire_read(ds_sensor, rom)
    # ds_sensor.convert_temp()
    # utime.sleep_ms(750)
    # for rom in roms:
    #     print(rom)
    #     tempC = ds_sensor.read_temp(rom)
    print('temperature (ºC):', "{:.2f}".format(tempC))
    print()
    utime.sleep(2)