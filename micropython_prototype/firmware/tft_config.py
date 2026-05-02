"""Waveshare Pico LCD 2 inch display"""
# https://github.com/russhughes/st7789_mpy
from machine import Pin, SPI
import st7789

TFA = 0	 # top free area when scrolling
BFA = 80

spi0 = SPI(0, baudrate=40000000, polarity=1, phase=0, sck=Pin(6), mosi=Pin(7))
# spi0 = SPI(0, baudrate=40000000, polarity=1, phase=0, sck=Pin(18), mosi=Pin(19))

def config(rotation=0, buffer_size=0, options=0):
    return st7789.ST7789(spi0,
        240,
        240,
        cs=       Pin(5, Pin.OUT),
        dc=       Pin(9, Pin.OUT),
        backlight=Pin(4, Pin.OUT),
        rotation=rotation,
        options=options,
        buffer_size=buffer_size)

    # return st7789.ST7789(spi0,
    #     240,
    #     240,
    #     cs=       Pin(17, Pin.OUT),
    #     dc=       Pin(21, Pin.OUT),
    #     backlight=Pin(20, Pin.OUT),
    #     rotation=rotation,
    #     options=options,
    #     buffer_size=buffer_size)
