# Embedded IoT Turtle Tank Controller using Rust-Embassy & RP2350 

WORK IN PROGRESS

<img src="misc/pcb.png" alt="PCB" width="500">
<!-- ![Description of image](images/image-name.png) -->

<p align="center">
  <video src="https://github.com/user-attachments/assets/b56114ea-8122-4390-82ba-63523f28577a" width="50%" controls></video>
</p>


## Overview

This turtle tank controller:
* measures **water temperature** using water proof DS18B20 OneWire probe
* measures above turtle platform **air temperature and humidity** using HTU21d I2C probe 
* displays data on ST7789 **TFT-LCD** screen via SPI on demand
* **automatically switches off display** after 10secs of no use
* uses push button to **wake-up** display
* optionally dispatches data via WiFi using **MQTT** protocol 
* Automatically **reconnects** to WiFi and MQTT broker on **connection loss**
<!-- <br> -->

#### It also features a modular PCB designed with KiCAD:
* All sensors can be easily replaced 
* WiFi optional by adding the Raspberry Pi Radio Module 2

#### A very basic dashboard with FastAPI server can be used to view MQTT data in real time.


3D printed enclosure design with FreeCAD:
* **TO BE FINISHED** 

## Hardware

* RP2350 Microcontroller
* Push button
* DS18B20 OneWire Probe 
* ST7789 LCD-TFT with 18 pin 0.5mm pitch FPC connector (ex. Adafruit EYESPI)
* HTU21d Temperature & Humidity I²C sensor which include pull-up resistors  
* OPTIONAL: Raspberry Pi RM2 WiFi Module


<!-- ## Usage using breadboard -->

## Firmware 

Firmware build using [Embassy](https://embassy.dev/)-Rust for efficient co-operative multitasking, thread-safety,
and easier project architecture!<br> Everything is `no_std` and hence only static allocation is used.
Under the hood, Embassy extensively uses DMA, interrupts and state machines to allow multiple tasks to be run concurrently. This avoids the overhead of CPU context switching as in a traditional RTOS.<br>
The firmware also makes use of the rp2350 dual-core:
<br>

#### With WiFi:
* core0:
    * WiFi & MQTT tasks
* Core1: 
    * Sensor tasks
    * TFT-LCD tasks
    * Button task
#### Without WiFi:
* core0:
    * TFT-LCD tasks
* Core1: 
    * Sensor tasks
    * Button task

State synchronization and inter task communication is mostly done using Embassy's synchronization primitives like **signals** and **Publish-Subscribe channels**. 

### Firmware Architecture

The firmware makes extensive use of Rust's async-await syntax:

```text
                         ┌─────────────────────┐
                         │    Embassy Executor │
                         └──────────┬──────────┘
                                    │
              ┌─────────────────────┼─────────────────────┐
              │                     │                     │
              ▼                     ▼                     ▼
      ┌──────────────┐      ┌──────────────┐      ┌──────────────┐
      │ Sensor Task  │      │  Wi-Fi Task  │      │  MQTT Task   │
      │              │      │   cyw43      │      │              │
      │ I2C / OneWire│      │ TCP/IP       │      │  Publish /   │
      │ measurements │      │ networking   │      │  Subscribe   │
      └──────┬───────┘      └──────┬───────┘      └──────┬───────┘
             │                     │                     │
             └─────────────┬───────┴─────────────────────┘
                           │
                           ▼
                    ┌──────────────┐
                    │ Shared State │
                    │ / Channels   │
                    └──────────────┘
```
 
