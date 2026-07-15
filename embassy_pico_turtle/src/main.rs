#![no_std]
#![no_main]
 

// wifi password 
use embassy_pico_turtle::modules::wifi_config::WifiConfig;


// hardware
use embassy_pico_turtle::modules::adc_core_temp_sensor::AdcCoreTempSensor;
use embassy_pico_turtle::modules::htu21d::Htu21d;
use embassy_pico_turtle::modules::onewire::OneWire;

// Tasks:
use embassy_pico_turtle::modules::mqtt_task::mqtt_task;
use embassy_pico_turtle::modules::sensor_task::sensor_task;
use embassy_pico_turtle::modules::ui_task::ui_button_task;
use embassy_pico_turtle::modules::display_task::display_task;
use embassy_pico_turtle::modules::display_task;


// // utilities
use embassy_pico_turtle::modules::types::{ WifiCommand};
use embassy_pico_turtle::modules::channels::{Core1SuccessSignal, DisplayCommandSignal, SensorPubSub, WifiCommandSignal, WifiStatusPubSub, WifiStatusSub}; 
use embassy_pico_turtle::modules::wifi_task::{WifiController, wifi_task};



use embassy_rp::multicore::spawn_core1;
use embassy_rp::spi::Spi;
use embassy_rp::{clocks, gpio, i2c, multicore, spi};
use defmt::{self, unwrap};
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
use embassy_time::{Duration, Timer};
use static_cell::StaticCell;
use embassy_rp::clocks::RoscRng;
use tinygif::{Gif};

use {defmt_rtt as _, panic_probe as _};
 
  






static DISPLAY_COMMANDS:   DisplayCommandSignal  = DisplayCommandSignal::new();
static SENSOR_PUBSUB:  SensorPubSub              = SensorPubSub::new();
static WIFI_COMMAND_SIGNAL: WifiCommandSignal    = WifiCommandSignal::new();
static WIFI_STATUS: WifiStatusPubSub             = WifiStatusPubSub::new();
static CORE1_SUCCESS: Core1SuccessSignal         = Core1SuccessSignal::new();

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
  
macro_rules! KiB {
    ($qty:expr) => {
        $qty * 1024
    };
}   


// If we use the gif on core1, we need enough stack memory to hold a gif frame!
// Max SRAM is 512K

const CORE1_STACK_SIZE: usize = KiB!(128); 
static mut CORE1_STACK: multicore::Stack<CORE1_STACK_SIZE> = multicore::Stack::new();
static EXECUTOR1: StaticCell<Executor> = StaticCell::new();


#[embassy_executor::main]
async fn main(spawner0: Spawner) 
{
    let p       = embassy_rp::init(Default::default());

// load wifi firmware:
    let fw      = aligned_bytes!("../cyw43-firmware/43439A0.bin");      // cyw 43 wifi driver firmware
    let clm     = aligned_bytes!("../cyw43-firmware/43439A0_clm.bin");  // Country Locale Matrix: 
    let nvram   = aligned_bytes!("../cyw43-firmware/nvram_rp2040.bin"); // cyw43 Non-Volatile RAM config: RF settings etc
    let mut rng = RoscRng;

// load gif
    let turtle_gif: Gif<Rgb565>   = tinygif::Gif::from_slice(include_bytes!("../assets/blastoise_240x180.gif")).unwrap();
// Setup sensors:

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

    #[cfg(feature = "use_pcb")]
    let onewire  = OneWire::new(p.PIN_2, &mut pio1.common, pio1.sm1);

    #[cfg(not(feature = "use_pcb"))]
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
    // let spi = Spi::new_txonly(p.SPI0, p.PIN_6, p.PIN_7, p.DMA_CH1, Irqs, config);
  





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
        display_task::DISPLAY_WIDTH as u16, 
        display_task::DISPLAY_HEIGHT as u16, 
        Rotation::InvertedLandscape).await.expect("Could not create Display instance");




    // let reset_pin = NoPin::new();
    // let dc_pin    = Output::new(p.PIN_9, Level::High);
    // let cs_pin    = Output::new(p.PIN_5, Level::High);
    // let bl_pin    = Output::new(p.PIN_4, Level::High);

    // let mut display = ST7789Display::new(
    //     reset_pin,
    //     dc_pin, 
    //     cs_pin, 
    //     bl_pin,
    //     spi, 
    //     display_task::DISPLAY_WIDTH as u16, 
    //     display_task::DISPLAY_HEIGHT as u16, 
    //     Rotation::Landscape)
    // .await.expect("Could not create Display instance");

    
    display.fill(display_task::BG_COLOR).await.expect("Could not fill display");


    
// Setup publish-subscribe data structure
    let sensor_pub         = SENSOR_PUBSUB.publisher().expect("Could not create publisher");
    let sensor_mqtt_sub    = SENSOR_PUBSUB.subscriber().expect("Could not create mqtt subscriber");
    let sensor_display_sub = SENSOR_PUBSUB.subscriber().expect("Could not create display subscriber");
    let mut wifi_display_sub: Option<WifiStatusSub> = None;

//If wifi: launch network tasks on core0!
    #[cfg(feature = "wifi")]
    {
        // cyw43 wifi setup, using PIO State Machine, emulating SPI: Does everything without the CPU, only PIO + DMA!

        let pwr        = Output::new(p.PIN_23, Level::Low);
        let cs         = Output::new(p.PIN_25, Level::High);
        let mut pio0   = Pio::new(p.PIO0, Irqs);
        
        let piospi     = PioSpi::new(
            &mut pio0.common,
            pio0.sm0,
            // SPI communication won't work if the speed is too high, so we use a divider larger than `DEFAULT_CLOCK_DIVIDER`.
            // See: https://github.com/embassy-rs/embassy/issues/3960.
            RM2_CLOCK_DIVIDER,
            pio0.irq0,
            cs,
            p.PIN_24,
            p.PIN_29,
            dma::Channel::new(p.DMA_CH0, Irqs),
        );
        static STATE: StaticCell<cyw43::State> = StaticCell::new();
        let state = STATE.init(cyw43::State::new());
        let (net_device, mut control, runner) = cyw43::new(state, pwr, piospi, fw, nvram).await;


        spawner0.spawn(unwrap!(cyw43_task(runner)));

        control.init(clm).await;
        control
            .set_power_management(cyw43::PowerManagementMode::None)
            .await;


    // Setup DHCP config for dynamic IP
        let mut config            = DhcpConfig::default();
        config.max_lease_duration = Some(Duration::from_secs(60*60*24)); //Ensure we stay connected! Otherwise we need to reconnect, which we need to handle more cleanly.
        let config = Config::dhcpv4(config);
        let seed   = rng.next_u64();
    
    // Setup network stack
        static RESOURCES: StaticCell<StackResources<7>> = StaticCell::new();
        let (stack, runner) = embassy_net::new(net_device, config, RESOURCES.init(StackResources::new()), seed);

        defmt::info!("Spawning net task");
        spawner0.spawn(unwrap!(net_task(runner)));

 
    // Start Wifi task, Start Wifi & wait for IP:
        let wifi_status_pub      = WIFI_STATUS.publisher().expect("Could not create wifi status publisher");
        wifi_display_sub         = Some(WIFI_STATUS.subscriber().expect("Could not create wifi status sub 1"));
        let wifi_mqtt_sub        = WIFI_STATUS.subscriber().expect("Could not create wifi status sub 2");

        let controller = WifiController::new(WifiConfig::new(), control, wifi_status_pub);
        spawner0.spawn(unwrap!(wifi_task(controller, &WIFI_COMMAND_SIGNAL)));
        
        
        WIFI_COMMAND_SIGNAL.signal(WifiCommand::Connect);
        
        
        display_task::wifi_init_display(&mut display, &mut wifi_display_sub.as_mut().unwrap()/*We already expect it to be here*/).await;
        defmt::info!("Join success!");

        display_task::wait_for_ip_display(&mut display, &stack).await;
        defmt::info!("Stack is up!");

        spawner0.spawn(unwrap!(mqtt_task(stack, sensor_mqtt_sub, wifi_mqtt_sub, &WIFI_COMMAND_SIGNAL)));
    }


    // if NOT wifi: Spawn LCD task on core 0, rest on core 1.
    #[cfg(not(feature = "wifi"))]
    {
        display_task::no_wifi_init_display(&mut display).await;
        Timer::after_secs(5).await;
        spawner0.spawn(unwrap!(display_task(display, turtle_gif, sensor_display_sub, &DISPLAY_COMMANDS, wifi_display_sub)));             
    }


//Launch all other tasks
  
    spawn_core1(
        p.CORE1,
        // !! core1 stack size must accomodate a gif frame !!
        unsafe { &mut *core::ptr::addr_of_mut!(CORE1_STACK) },
        move || 
        {
            let executor1 = EXECUTOR1.init(Executor::new());
            executor1.run(|spawner1| 
            {
                spawner1.spawn(unwrap!(ui_button_task(button, &DISPLAY_COMMANDS)));
                spawner1.spawn(unwrap!(sensor_task(sensor_pub, htu21, onewire, core_temp_sensor)));
                #[cfg(feature = "wifi")]
                {
                    spawner1.spawn(unwrap!(display_task(display, turtle_gif, sensor_display_sub, &DISPLAY_COMMANDS, wifi_display_sub)));             
                }
                CORE1_SUCCESS.signal(true);
            });
        },
    );

    defmt::info!("Try run core1...");
    CORE1_SUCCESS.wait().await;   
    defmt::info!("!!! core1: Run success!");

    loop
    {
        Timer::after_secs(15).await;
        if cfg!(feature = "debug_disconnect")
        {
            // For testing purpose
            WIFI_COMMAND_SIGNAL.signal(WifiCommand::Disconnect);
            defmt::warn!("Disconnecting!");
        }
    }
}
 
