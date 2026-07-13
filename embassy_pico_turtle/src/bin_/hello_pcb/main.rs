#![no_std]
#![no_main]
#![feature(int_roundings)]

 
 

use embassy_rp::multicore::spawn_core1;
use embassy_rp::spi::Spi;
use embassy_rp::{clocks, gpio, i2c, multicore, spi};
use defmt::{self, unwrap};
use crate::wifi_config::{ WifiConfig};
use embassy_rp::adc::Adc;
use embassy_rp_st7789::st7789::{NoPin, Rotation, ST7789Display};
use embedded_graphics::pixelcolor::Rgb565;
use cyw43::{aligned_bytes};
use cyw43_pio::{PioSpi, RM2_CLOCK_DIVIDER};
use embassy_executor::{Executor, Spawner};
use embassy_net::{Config, DhcpConfig, StackResources};
use embassy_rp::gpio::{Input, Level, Output};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, I2C0, PIO0, PIO1};
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::{adc, bind_interrupts, dma};
use embassy_time::{Duration, Ticker, Timer};
use static_cell::StaticCell;
use embassy_rp::clocks::RoscRng;
use tinygif::{Gif};

use embassy_pico_turtle::adc_core_temp_sensor::AdcCoreTempSensor;
use crate::channels::{Core1SuccessSignal, DisplayCommandSignal, SensorPubSub, WifiCommandSignal, WifiStatusPubSub, WifiStatusSub};
use crate::htu21d::Htu21d;
use crate::onewire::OneWire;
use crate::types::{ WifiCommand};
use {defmt_rtt as _, panic_probe as _};
 
  
 
bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;         //PIO block 0 / State Machine 0 for Wifi
    PIO1_IRQ_0 => InterruptHandler<PIO1>;         //PIO block 1 / State Machine 0 for OneWire
    DMA_IRQ_0  => dma::InterruptHandler<DMA_CH0>, // DMA interrupts for SPI/PIO (for cortex to communicate with cyw43 chip)
                  dma::InterruptHandler<DMA_CH1>; // DMA interrupts for LCD Display
    ADC_IRQ_FIFO => adc::InterruptHandler;        //ADC for internal temperatur
    I2C0_IRQ => i2c::InterruptHandler<I2C0>;      // for the HTU21 external temp + humidity sensor
});



#[embassy_executor::task]
async fn cyw43_task(runner: cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>/*,cyw43::Cyw43439 */>>) -> ! {
    runner.run().await
}


#[embassy_executor::task]
async fn net_task(mut runner: embassy_net::Runner<'static, cyw43::NetDriver<'static>>) -> ! 
{
    runner.run().await
}
 

 


#[embassy_executor::main]
async fn main(spawner0: Spawner) 
{
    let p       = embassy_rp::init(Default::default());

 

    // On-chip ADC:
    let adc              = Adc::new(p.ADC, Irqs, Default::default());
    let core_temp_sensor = AdcCoreTempSensor::new(adc, p.ADC_TEMP_SENSOR);

    // I2C Humidity & Temp sensor (HTU21D-F):
    let sda   = p.PIN_16;
    let scl   = p.PIN_17;

    let mut i2c_config    = i2c::Config::default();
    i2c_config.frequency  = 100_000;//Hz (standard mode)
    i2c_config.scl_pullup = false; //Breakout already has them
    i2c_config.sda_pullup = false; //Breakout already has them

    let i2c   = i2c::I2c::new_async(p.I2C0, scl, sda, Irqs, i2c_config);


    let htu21 = Htu21d::new(i2c);

    // OneWire in normal mode (rather than parasite mode), using PIO State Machine 
    let mut pio1 = Pio::new(p.PIO1, Irqs);

    // TODO MOVING TO GPIO 10 or 11 for cleaner PCB design!!
    let onewire  = OneWire::new(p.PIN_3, &mut pio1.common, pio1.sm1);

// Button:
    let button   = Input::new(p.PIN_15, gpio::Pull::Up);

// SPI LCD-TFT Display:
 
    let mut config   = spi::Config::default();
    config.frequency = clocks::clk_sys_freq()/8; //155/4 MHz 
    config.polarity  = spi::Polarity::IdleHigh;
    config.phase     = spi::Phase::CaptureOnSecondTransition;

    // Prototype color code:
    // SCK  [GPIO 6 (9)]:  Yellow/Orange
    // MOSI [GPIO 7 (10)]: White
    // DC   [GPIO 9 (12)]: Brown/Red 
    // CS   [GPIO 5 (7)]:  Blue
    // BL   [GPIO 4 (6)]:  Green


    // TODO: Change pins to accomodate PCB layout
    let spi = Spi::new_txonly(p.SPI0, p.PIN_6, p.PIN_7, p.DMA_CH1, Irqs, config);
  

    let reset_pin = NoPin::new();
    let dc_pin    = Output::new(p.PIN_9, Level::High);
    let cs_pin    = Output::new(p.PIN_5, Level::High);
    let bl_pin    = Output::new(p.PIN_4, Level::High);

    let mut display = ST7789Display::new(
        reset_pin,
        dc_pin, 
        cs_pin, 
        bl_pin,
        spi, 
        240, 
        240, 
        Rotation::Landscape)
    .await.expect("Could not create Display instance");

    
    display.fill(ST7789::).await.expect("Could not fill display");


     
 
    let ticker = Ticker::every(Duration::from_secs(3));

    loop
    {
        defmt::info!("Hello, PCB!");

        ticker.next().await;
    }
}
 
