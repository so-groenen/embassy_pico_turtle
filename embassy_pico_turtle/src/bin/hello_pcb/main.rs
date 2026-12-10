#![no_std]
#![no_main]
#![allow(unused)]
 
 

use embassy_rp::spi::Spi;
use embassy_rp::{clocks, gpio, i2c, spi};
use defmt::{self, unwrap};
use embassy_rp::adc::Adc;
use embassy_rp_st7789::st7789::{NoPin, Rotation, ST7789Display, };
use embassy_executor::{Spawner};
use embassy_rp::gpio::{Input, Level, Output};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, I2C0, PIO0, PIO1};
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::{adc, bind_interrupts, dma};
use embassy_time::{Duration, Ticker, Timer};


// #[cfg(feature = "uv_sensor")]
use embassy_pico_turtle::modules::veml6075::{self, IntegrationTime, Veml6075};


use embassy_pico_turtle::modules::adc_core_temp_sensor::AdcCoreTempSensor;
#[cfg(not(feature = "htu_sensor"))]
use embassy_pico_turtle::modules::htu21d::Htu21d;
use embassy_pico_turtle::modules::onewire::OneWire;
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
async fn button_task(mut button: gpio::Input<'static>) -> ! 
{
    loop 
    {
        button.wait_for_low().await;
        Timer::after_millis(250).await;
        defmt::info!("Hello From button task!");
    }
}
 
const SENSOR_DELAY_TIME:  Duration = Duration::from_secs(2);
const I2C_TIMEOUT:  Duration       = Duration::from_millis(1000);
const PIO_STATEMACHINE: usize      = 1;
pub const SENSOR_ERRVAL: f32       = f32::MIN;

#[embassy_executor::task]
pub async fn sensor_task(mut htu21: Htu21d<'static, I2C0>, mut onewire: OneWire<'static, PIO1, PIO_STATEMACHINE>, mut core_temp_sensor: AdcCoreTempSensor<'static>) //onewire: &'static mut OneWire<'static,PIO0>
{
    defmt::info!("*SENSOR_TASK: START");

    match htu21.init(I2C_TIMEOUT).await
    {
        Ok(_)  => defmt::info!("*SENSOR_TASK: htu21 init success"),
        Err(e) => defmt::error!("*SENSOR_TASK: htu21 init error: {:?}", e),
    }


    defmt::info!("*SENSOR_TASK: try init onewire:");
    if let Err(e) = onewire.scan().await
    {
        defmt::error!("*SENSOR_TASK: Probe disconnected: {:?}", e);
        return;
    }
    defmt::info!("*SENSOR_TASK: onewire init success");

    match onewire.get_resolution().await // This will automatically set the conversion timer to match the resolution. By default: 12bit => 750ms
    {
        Ok(res) => defmt::info!("SENSOR_TASK: OneWire Resolution: {:?}", res),
        Err(e)  => defmt::warn!("SENSOR_TASK: OneWire Resolution fail: {:?}", e),
    }

    let mut ticker = Ticker::every(SENSOR_DELAY_TIME);

    loop 
    {
        ticker.next().await;



        let onewire_temp = onewire.read_async_temp().await.unwrap_or_else(|e|
        {
            defmt::warn!("*SENSOR_TASK: Probe (One wire)  temperature error: {:?}",e);
            SENSOR_ERRVAL
        });
        let core_temp    = core_temp_sensor.read_async_temp().await.unwrap_or_else(|e|
        {
            defmt::warn!("*SENSOR_TASK: Core (ADC): temperature error: {:?}",e);
            SENSOR_ERRVAL

        });
        let ext_temp     = match htu21.read_async_temp(I2C_TIMEOUT).await
        {
            Ok(value) => value,
            Err(e) =>  
            {
                defmt::warn!("*SENSOR_TASK (Temp):  External (I2C) temperature error: {:?}",e);
                if !htu21.is_active()
                {
                    match htu21.init(I2C_TIMEOUT).await
                    {
                        Ok(_) =>   defmt::info!("HTU21 init trial success"),
                        Err(e) =>  defmt::warn!("HTU21 init trial fail: {:?}", e ),
                    }
                }
                SENSOR_ERRVAL
            }
        };


        let humidity = match htu21.read_async_humidity(I2C_TIMEOUT).await
        {
            Ok(value) => value,
            Err(e) =>  
            {
                defmt::warn!("*SENSOR_TASK (hmdty): External (I2C) temperature error: {:?}",e);
                if !htu21.is_active()
                {
                    match htu21.init(I2C_TIMEOUT).await
                    {
                        Ok(_) =>   defmt::info!("HTU21 init trial success"),
                        Err(e) =>  defmt::warn!("HTU21 init trial fail: {:?}", e ),
                    }
                }
                SENSOR_ERRVAL
            }
        };

        defmt::info!("*SENSOR_TASK: One Wire temperature: {}°C", onewire_temp);
        defmt::info!("*SENSOR_TASK: Core temperature: {}°C", core_temp);
        defmt::info!("*SENSOR_TASK: Ext temperature: {}°C", ext_temp);
        defmt::info!("*SENSOR_TASK: Relative humidity {}%", humidity);

    }
}



#[embassy_executor::task]
pub async fn uv_sensor_task(mut uv_sensor: Veml6075<'static, I2C0>) //onewire: &'static mut OneWire<'static,PIO0>
{
    defmt::info!("*SENSOR_TASK: START");

    let config = veml6075::Config 
    {
        integration_time: IntegrationTime::IntTime400ms,
        high_dynamics: false,
        active_force: true,
    };
    
    match uv_sensor.init(I2C_TIMEOUT, &config).await
    {
        Ok(_)  => defmt::info!("*SENSOR_TASK: UV sensor init success"),
        Err(e) => defmt::error!("*SENSOR_TASK: UV sensor init error: {:?}", e),
    }
 
    let mut ticker = Ticker::every(SENSOR_DELAY_TIME);

    loop 
    {
        ticker.next().await;

 
        let uv_index = match uv_sensor.make_measurement(I2C_TIMEOUT).await
        {
            Ok(()) => uv_sensor.get_uv_index(),
            Err(e) =>  
            {
                defmt::warn!("*SENSOR_TASK (UV): error: {:?}",e);
                SENSOR_ERRVAL
            }
        };

        defmt::info!("*SENSOR_TASK: UV_index: {}", uv_index);
    }
}




type st7789_spi0_instance = ST7789Display<'static, NoPin, Output<'static>, Output<'static>, embassy_rp::peripherals::SPI0>;

#[embassy_executor::main]
async fn main(spawner0: Spawner) 
{
    let p       = embassy_rp::init(Default::default());

    

#[cfg(feature = "test_sensors")]
{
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

    #[cfg(all(not(feature = "uv_sensor"), feature = "htu_sensor"))]
    let htu21 = Htu21d::new(i2c);

    #[cfg(all(not(feature = "htu_sensor"), feature = "uv_sensor"))]
    let veml6075 = Veml6075::new(i2c);
    // OneWire in normal mode (rather than parasite mode), using PIO State Machine 
    
    #[cfg(feature = "onewire")]
    let mut pio1 = Pio::new(p.PIO1, Irqs);

    #[cfg(all(feature = "use_pcb", feature = "onewire"))]
    let onewire  = OneWire::new(p.PIN_2, &mut pio1.common, pio1.sm1);

    #[cfg(all(not(feature = "use_pcb"), feature = "onewire"))]
    let onewire  = OneWire::new(p.PIN_3, &mut pio1.common, pio1.sm1);


    #[cfg(all(feature = "htu_sensor", feature = "onewire"))]
    spawner0.spawn(unwrap!(sensor_task(htu21, onewire, core_temp_sensor)));

    #[cfg(feature = "uv_sensor")]
    spawner0.spawn(unwrap!(uv_sensor_task(veml6075)));
}


// Button:
    let button   = Input::new(p.PIN_15, gpio::Pull::Up);

const LCD_HEIGHT: u16 = 240;
const LCD_WIDTH: u16  = 240;

#[cfg(feature = "test_lcd")]
{
    let mut config   = spi::Config::default();
    config.frequency = clocks::clk_sys_freq()/8; //155/4 MHz 
    config.polarity  = spi::Polarity::IdleHigh;
    config.phase     = spi::Phase::CaptureOnSecondTransition;

    // PCB:
    // SCK  -> GPIO 6
    // MOSI -> GPIO 7
    // RST  -> GPIO 10
    // DC   -> GPIO 9
    // CS   -> GPIO 11 /!\
    // BL   -> GPIO 4

    // Prototype color code:
    // SCK  [GPIO 6 (9)]:  Yellow/Orange
    // MOSI [GPIO 7 (10)]: White
    // DC   [GPIO 9 (12)]: Brown/Red 
    // CS   [GPIO 5 (7)]:  Blue
    // BL   [GPIO 4 (6)]:  Green

    let sck_pin   = p.PIN_6;  
    let mosi_pin  = p.PIN_7;
    let _rest_pin = p.PIN_10; //unused
    let dc_pin    =  p.PIN_9;
    let bl_pin    =  p.PIN_4;

    #[cfg(feature = "use_pcb")]
    let cs_pin   =  p.PIN_11;
    #[cfg(not(feature = "use_pcb"))]
    let cs_pin   =  p.PIN_5;

    // TODO: Change pins to accomodate PCB layout
    let spi = Spi::new_txonly(p.SPI0, sck_pin, mosi_pin, p.DMA_CH1, Irqs, config);

    let mut display = ST7789Display::new(
        NoPin::new()/* Reset unused*/,
        Output::new(dc_pin, Level::High), 
        Output::new(cs_pin, Level::High), 
        Output::new(bl_pin, Level::High),
        spi, 
        LCD_WIDTH, 
        LCD_HEIGHT, 
        Rotation::InvertedLandscape).await.expect("Could not create Display instance");

    let font       = embassy_rp_st7789::fonts::VGA1_16X32;
    let bg_color   = embassy_rp_st7789::colors::CYAN;
    let font_color = embassy_rp_st7789::colors::BLACK;
    let x = 20;
    let y = 100;

    display.fill(bg_color).await.expect("Could not fill display");
    display.draw_text(x, y, "Hello, Turtle", &font, font_color, bg_color).await.expect("Could not write");
}

    spawner0.spawn(unwrap!(button_task(button)));

 
    let mut ticker = Ticker::every(Duration::from_secs(5));
    loop
    {
        defmt::info!("Hello, PCB!");

        ticker.next().await;
    }
}
 
