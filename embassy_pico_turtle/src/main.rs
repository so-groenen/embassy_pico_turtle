 
#![no_std]
#![no_main]
#![feature(int_roundings)]

mod onewire;
mod htu21d;
mod adc_core_temp_sensor;
mod wifi_config;

mod channels;
mod types;
 

use core::net::SocketAddr;
use embassy_futures::select; 
use embassy_rp::spi::Spi;
use embassy_rp::{clocks, gpio, i2c, spi};
use embassy_sync::signal::Signal;
use embedded_io_async::ErrorKind;
use core::fmt::{Write};
use defmt::{self, unwrap};
use crate::wifi_config::{ WifiConfig};
use embassy_rp::adc::Adc;
use embassy_rp_st7789::font::{Font, ROMFont};
use embassy_rp_st7789::{colors, fonts};
use embassy_rp_st7789::st7789::{NoPin, Rotation, ST7789Display};
use embassy_sync::channel::{Channel};
use embassy_sync::blocking_mutex::raw::{ThreadModeRawMutex};
use embassy_sync::pubsub::{PubSubChannel, Publisher, Subscriber, WaitResult};
use embedded_graphics::framebuffer::{Framebuffer, buffer_size};
use embedded_graphics::image::ImageDrawable;
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::pixelcolor::raw::BigEndian;
use heapless::{String, format};
use rust_mqtt::client::MqttError;
use rust_mqtt::{
    Bytes,
    buffer::*,
    client::{
        Client, event::Event, options::{
            ConnectOptions, PublicationOptions,
            SubscriptionOptions, TopicReference,
        }
    },
    config::{SessionExpiryInterval},
    types::{MqttBinary, MqttString, TopicName},
};
use cyw43::{JoinOptions, aligned_bytes};
use cyw43_pio::{PioSpi, RM2_CLOCK_DIVIDER};
use embassy_executor::Spawner;
use embassy_futures::{select::Either};
use embassy_net::{IpAddress, IpEndpoint, tcp::client::{TcpClient, TcpClientState, TcpConnection}};
use embassy_net::{Config, DhcpConfig, StackResources, tcp};
use embassy_rp::gpio::{Input, Level, Output};
use embassy_rp::peripherals::{DMA_CH0, DMA_CH1, I2C0, PIO0, PIO1, SPI0};
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::{adc, bind_interrupts, dma};
use embassy_time::{Duration, Instant, Timer};
use serde::{Deserialize, Serialize};
use static_cell::StaticCell;
use embedded_nal_async::{TcpConnect};

use embassy_rp::clocks::RoscRng;
use tinygif::{FrameIterator, Gif};
use crate::adc_core_temp_sensor::AdcCoreTempSensor;
use crate::channels::{DisplayCommands, SensorPubSub, SensorPublisher, SensorSubscriber, WifiCommandSignal, WifiStatusPubSub, WifiStatusSub};
use crate::htu21d::Htu21d;
use crate::onewire::OneWire;
use crate::types::{DisplayCommand, DisplayMode, SensorData, State, WifiCommand, WifiStatus};
use {defmt_rtt as _, panic_probe as _};
use embassy_net::Ipv4Address;
 
  


use crate::mqtt_task::mqtt_task;
use crate::sensor_task::sensor_task;
use crate::wifi_task::{WifiController, wifi_task};


 

const DISPLAY_SLEEP_TIME: Duration = Duration::from_secs(10);


// // MQTT

// const TOPIC_SENSORS: &str = "api/sensors";
// const TOPIC_QUERIES: &str = "api/queries";
 
// const CLIENT_NUM: usize = 1;
// const BUFFER_RX: usize  = 512;
// const BUFFER_TX: usize  = 512;
// type MqttTcpConn<'a>    = TcpConnection<'a,CLIENT_NUM,BUFFER_RX,BUFFER_TX>;

// const HOST_IP: IpAddress = IpAddress::Ipv4(Ipv4Address::new(192,168,178,52));
// const HOST_PORT: u16     = 1883;


type MyST7789Display<'a> = ST7789Display<'a, NoPin, Output<'a>, Output<'a> ,SPI0>;

static DISPLAY_COMMANDS:   DisplayCommands    = Channel::new();
static SENSOR_PUBSUB:  SensorPubSub           = SensorPubSub::new();
static WIFI_COMMAND_SIGNAL: WifiCommandSignal = WifiCommandSignal::new();
static WIFI_STATUS: WifiStatusPubSub          = WifiStatusPubSub::new();





mod sensor_task;  

async fn get_latest_msg(subscriber: &mut SensorSubscriber) -> SensorData
{
    let mut msg = subscriber.next_message_pure().await;
    while let Some(newer_msg) = subscriber.try_next_message() 
    {
        msg = match newer_msg 
        {
            WaitResult::Message(m) => m,
            WaitResult::Lagged(_)  => msg, // Keep the last valid msg if lagged
        };
    }
    msg
}

// Does not block
fn try_get_latest_msg(subscriber: &mut SensorSubscriber) -> Option<SensorData>
{
    let mut msg: Option<SensorData> = subscriber.try_next_message_pure();
    while let Some(newer_msg) = subscriber.try_next_message() 
    {
        msg = match newer_msg 
        {
            WaitResult::Message(m) => Some(m),
            WaitResult::Lagged(_)  => msg, 
        };
    }
    msg
}


// Interrupts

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
  

mod mqtt_task;

// #[derive(defmt::Format)]
// enum MqttTaskErrors<'a>
// {
//     MqttErr(MqttError<'a>),
//     TcpErr(tcp::Error),
// }

// impl<'a> From<MqttError<'a>> for MqttTaskErrors<'a>
// {
//     fn from(value: MqttError<'a>) -> Self 
//     {
//         MqttTaskErrors::MqttErr(value)    
//     }
// }
 
// const WIFI_RECO_TIMEOUT: Duration = Duration::from_secs(5);
// const WIFI_RETRY_AFTER:  Duration = Duration::from_secs(5);

mod wifi_task;

// //////// WIFI HANDLER //////
// #[embassy_executor::task]
// async fn wifi_task(mut wifi_controller: WifiController<'static>)
// {
//     loop 
//     {
//         match WIFI_COMMAND_SIGNAL.wait().await
//         {
//             WifiCommand::Connect    => wifi_controller.wifi_reconnect_cycle(WIFI_RECO_TIMEOUT, WIFI_RETRY_AFTER).await,
//             WifiCommand::Disconnect => wifi_controller.disconnect().await,
//         }
//     }
// }



//////// BUTTON TOGGLE TAKS FOR DISPLAY TASK /////

#[embassy_executor::task]
async fn button_task(mut button: Input<'static>, commands: &'static DisplayCommands)
{
    let first_mode  = DisplayMode::SensorText(State::OnEnter);
    let mut current = first_mode;
    commands.send(DisplayCommand::Next(current)).await;

    loop
    {
        // Break the loop only when sleep mode
        loop
        {
            match select::select(Timer::after(DISPLAY_SLEEP_TIME), button.wait_for_falling_edge()).await
            {
                Either::First(_)  => 
                {
                    defmt::info!("*BUTTON_TASK: Got to sleep");
                    commands.send(DisplayCommand::Sleep).await;
                    break;
                }
                Either::Second(_) =>
                {
                    defmt::info!("*BUTTON_TASK: Go Next");
                    current = current.next_active();
                    commands.send(DisplayCommand::Next(current)).await;
                    Timer::after_millis(250).await;
                }
            }
        }

        // Wait for Wake Up push!!!
        button.wait_for_falling_edge().await;
        defmt::info!("*BUTTON_TASK: Wake up!");
        commands.send(DisplayCommand::WakeUp(first_mode)).await;
        Timer::after_millis(100).await;
    }
}   



///////// DISPLAY TASK ///////


async fn handle_display_mode(cmd: DisplayCommand, display: &mut MyST7789Display<'_>) -> DisplayMode
{
    match cmd 
    {
        DisplayCommand::Sleep => 
        {
            display.set_sleep_mode(true).await.expect("Could not go to sleep");
            DisplayMode::Sleeping
        }
        DisplayCommand::Next(mode) | DisplayCommand::WakeUp(mode) => 
        {
            display.fill(0x0000).await.expect("Could not fill");
            mode 
        },
    }
}

const DISPLAY_WIDTH:  usize = 240;
const DISPLAY_HEIGHT: usize = 240;

const FB_WIDTH:  usize = 240;
const FB_HEIGHT: usize = 240;

const FONT_DEFAULT: &ROMFont = &fonts::VGA2_BOLD_16X32;
const FONT_MEDIUM: &ROMFont  = &fonts::VGA1_16X16;
const FONT_SMALL: &ROMFont   = &fonts::VGA1_8X16;
const SENSOR_COLOR: u16      = colors::YELLOW;
const STATUS_COLOR: u16      = colors::GREEN; 
const BG_COLOR: u16          = colors::BLACK; 
const LOG_STATUS_COLOR:  u16 = colors::CYAN;
//
const OK_COLOR:  u16         = STATUS_COLOR;
const ERR_COLOR:  u16        = colors::RED;
const WARN_COLOR:  u16       = colors::YELLOW;
const LOG_FONT: &ROMFont     = &fonts::VGA2_8X16;

#[embassy_executor::task]
async fn display_task(mut display: MyST7789Display<'static>, gif: Gif<'static, Rgb565>, mut subscriber: SensorSubscriber, commands: &'static DisplayCommands, mut wifi_status_sub: WifiStatusSub) 
{
    display.fill(BG_COLOR).await.expect("Could not fill display");

    // Setup gif data:
    let mut fb_gif: Framebuffer<Rgb565,_,BigEndian,FB_WIDTH,FB_HEIGHT,{buffer_size::<Rgb565>(FB_WIDTH,FB_HEIGHT)}> = Framebuffer::new();
    let h = gif.height();
    let w = gif.width();
    let x = (DISPLAY_WIDTH as u16 - gif.width())   / 2;
    let y = (DISPLAY_HEIGHT as u16 - gif.height()) / 2;
    let make_frame_it = |_mode: DisplayMode| -> FrameIterator<'_,Rgb565> {gif.frames()};

    
    // Setup text data;
    let pixel_spacing_y = 10_u16;
    let line_def    = |n: u16| -> u16 {pixel_spacing_y + n*(pixel_spacing_y + FONT_DEFAULT.get_height() as u16)};
    let line_small  = |n: u16| -> u16 {n*FONT_SMALL.get_height() as u16};

    let mut buff_probe: String<32>  = String::new();
    let mut buff_ext: String<32>    = String::new();
    let mut buff_hmdty: String<32>  = String::new();
    let mut buff_core: String<32>   = String::new();
    let mut buff_uptime: String<32> = String::new();
    let mut buff_wifi: String<32>   = String::new();

    let wifi_status = "WiFi Status: ";
    let (x_wifi,_)  = FONT_SMALL.measure_text(wifi_status);


    // wait for the first command!
    let mut current_mode = match commands.receive().await
    {
        DisplayCommand::Next(mode) => mode,
        _                          => DisplayMode::Gif(State::OnEnter),
    };

    // Init gif iterator:
    let mut frame_it = make_frame_it(current_mode);

    let mut latest_sensor_data: Option<SensorData> = None; 
    let mut latest_wifi_status: WifiStatus         = WifiStatus::Connected; 

    loop 
    {   
        match current_mode
        {
            DisplayMode::Sleeping => 
            {
                match commands.receive().await // Wait for button press, which will send new state
                {
                    DisplayCommand::WakeUp(new_mode) => 
                    {
                        current_mode = new_mode;
                        display.fill(BG_COLOR).await.expect("Could not fill display");
                        display.set_sleep_mode(false).await.expect("Could not wake up");
                    }
                    _ => {}
                }
            }

            DisplayMode::Gif(state) => 
            {
                match state
                {
                    State::OnEnter =>
                    {
                        frame_it     = make_frame_it(current_mode); // restart the gif animation by creating new iterator
                        current_mode = current_mode.play();

                    }
                    State::Play => 
                    {
                        match frame_it.next()
                        {
                            Some(frame) => 
                            {
                                frame.draw(&mut fb_gif).expect("Could not draw on framebuffer");
                                display.draw_color_buf_raw(fb_gif.data(), x, y, w, h).await.expect("Could draw framebuffer on display");
                                
                                if let Ok(cmd) = commands.try_receive()
                                {
                                    current_mode = handle_display_mode(cmd, &mut display).await
                                }
                            }
                            None => {frame_it = make_frame_it(current_mode)}
                        }
                    }
                }
            }

            DisplayMode::SensorText(state) => 
            {
                match state
                {
                    State::OnEnter =>
                    {
                        display.draw_text(10, line_def(0), "Ext. sensors:",    FONT_DEFAULT, colors::RED, BG_COLOR).await.expect("Could not draw text");
                        current_mode = current_mode.play();
                        if let Some(new_data)  = try_get_latest_msg(&mut subscriber)
                        {
                            latest_sensor_data = Some(new_data);
                        }
                        if latest_sensor_data.is_none()
                        {
                            display.draw_text(10, line_def(1), "Awaiting data...", FONT_MEDIUM, colors::CYAN, BG_COLOR).await.expect("Could not draw text");
                        }
                        if let Some(wifi_status) = wifi_status_sub.try_next_message_pure()
                        {
                            latest_wifi_status = wifi_status;
                        }
                    }
                    State::Play => 
                    {
                        if let Some(sensor_data) = &latest_sensor_data
                        {
                            buff_probe.clear();
                            buff_ext.clear();
                            buff_hmdty.clear();
                            buff_core.clear();
                            buff_uptime.clear();
                            buff_wifi.clear();

                            write!(buff_probe, "Probe: {:.2}\u{00f8}C  ", sensor_data.onewire).expect("Could not write to string");
                            write!(buff_ext,   "Ext: {:.2}\u{00f8}C  ", sensor_data.ext_temp).expect("Could not write to string");
                            write!(buff_hmdty, "Hmdty: {:.2}%  ", sensor_data.humidity).expect("Could not write to string");
                            write!(buff_core, "Core: {:.2}\u{00f8}C  ", sensor_data.core).expect("Could not write to string");
                            write!(buff_uptime, "Up: {}", sensor_data.uptime).expect("Could not write to string");
                            // write!(buff_wifi, "WiFi Status: {}", latest_wifi_status).expect("Could not write to string");
                            write!(buff_wifi, "{:?}  ", latest_wifi_status).expect("Could not write to string");

                            let wifi_color = match latest_wifi_status
                            {
                                WifiStatus::Connected                        => OK_COLOR,
                                WifiStatus::Timeout | WifiStatus::Connecting => WARN_COLOR,
                                _ => ERR_COLOR,
                            };

                            // display_ref.draw_text(10, line_def(0), "Ext. sensors:", FONT_DEFAULT, colors::RED, BG_COLOR).await.expect("Could not draw text");
                            display.draw_text(10, line_def(1),                 &buff_probe[..],     FONT_DEFAULT, SENSOR_COLOR, BG_COLOR).await.expect("Could not draw text");
                            display.draw_text(10, line_def(2),                 &buff_ext[..],       FONT_DEFAULT, SENSOR_COLOR, BG_COLOR).await.expect("Could not draw text");
                            display.draw_text(10, line_def(3),                 &buff_hmdty[..],     FONT_DEFAULT, SENSOR_COLOR, BG_COLOR).await.expect("Could not draw text");
                            display.draw_text(10, line_def(4) + line_small(0), &buff_core[..],      FONT_SMALL,   STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
                            display.draw_text(10, line_def(4) + line_small(1), &buff_uptime[..],    FONT_SMALL,   STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
                            display.draw_text(10, line_def(4) + line_small(2), &wifi_status,        FONT_SMALL,   STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
                            display.draw_text(10 + x_wifi, line_def(4) + line_small(2), &buff_wifi, FONT_SMALL,   wifi_color,   BG_COLOR).await.expect("Could not draw text");
                        }
                        
                        let wifi_cmd_futur = select::select(wifi_status_sub.next_message_pure(),commands.receive());

                        match select::select(get_latest_msg(&mut subscriber), wifi_cmd_futur).await
                        {
                            Either::First(sensor_data)  =>
                            {
                                defmt::info!("Display got {:?}", sensor_data);
                                latest_sensor_data = Some(sensor_data);

                            },
                            Either::Second(status_cmd) => 
                            {
                                match status_cmd
                                {
                                    Either::First(status) => {latest_wifi_status = status},
                                    Either::Second(cmd)   => {current_mode       = handle_display_mode(cmd, &mut display).await},
                                }
                            }
                        }
                    }
                }
            }
        }
    }
}








#[embassy_executor::main]
async fn main(spawner: Spawner) 
{
    let p       = embassy_rp::init(Default::default());

// load wifi firmware:
    let fw      = aligned_bytes!("../cyw43-firmware/43439A0.bin");      // cyw 43 wifi driver firmware
    let clm     = aligned_bytes!("../cyw43-firmware/43439A0_clm.bin");  // Country Locale Matrix: 
    let nvram   = aligned_bytes!("../cyw43-firmware/nvram_rp2040.bin"); // cyw43 Non-Volatile RAM config: RF settings etc
    let mut rng = RoscRng;

// load gif
    let turtle_gif: Gif<Rgb565>   = tinygif::Gif::from_slice(include_bytes!("../assets/Ferris-240x240.gif")).unwrap();

// Setup sensors:

    // On-chip ADC:
    let adc              = Adc::new(p.ADC, Irqs, Default::default());
    let core_temp_sensor = AdcCoreTempSensor::new(adc, p.ADC_TEMP_SENSOR);

    // I2C Humidity & Temp sensor (HTU21D-F):
    let sda   = p.PIN_16;
    let scl   = p.PIN_17;
    let i2c   = i2c::I2c::new_async(p.I2C0, scl, sda, Irqs, i2c::Config::default());
    let htu21 = Htu21d::new(i2c);

    // OneWire in parasite mode (drawing from data & using capacitor), using PIO State Machine 
    let mut pio1 = Pio::new(p.PIO1, Irqs);
    let onewire  = OneWire::new(p.PIN_3, &mut pio1.common, pio1.sm1);

// Button:
    let button     = Input::new(p.PIN_15, gpio::Pull::Up);


// SPI LCD-TFT Display:

    let mut config   = spi::Config::default();
    config.frequency = clocks::clk_sys_freq()/4;//155/4 MHz 
    config.polarity  = spi::Polarity::IdleHigh;
    config.phase     = spi::Phase::CaptureOnSecondTransition;
    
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
        DISPLAY_WIDTH as u16, 
        DISPLAY_HEIGHT as u16, 
        Rotation::Landscape).await.expect("Could not create Display instance");

    display.fill(BG_COLOR).await.expect("Could not fill display");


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

    spawner.spawn(unwrap!(cyw43_task(runner)));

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
    spawner.spawn(unwrap!(net_task(runner)));

 
//Start Wifi task, Start Wifi & wait for IP:
    let wifi_status_pub       = WIFI_STATUS.publisher().expect("Could not create wifi status publisher");
    let mut wifi_display_sub = WIFI_STATUS.subscriber().expect("Could not create wifi status sub 1");
    let wifi_mqtt_sub        = WIFI_STATUS.subscriber().expect("Could not create wifi status sub 2");

    let controller = WifiController::new(WifiConfig::new(), control, wifi_status_pub);
    spawner.spawn(unwrap!(wifi_task(controller, &WIFI_COMMAND_SIGNAL)));
    WIFI_COMMAND_SIGNAL.signal(WifiCommand::Connect);
    
    wifi_init_display(&mut display, &mut wifi_display_sub).await;
    defmt::info!("Join success!");

    wait_for_ip_display(&mut display, &stack).await;
    defmt::info!("Stack is up!");


//Launch all other tasks
    let sensor_pub         = SENSOR_PUBSUB.publisher().expect("Could not create publisher");
    let sensor_mqtt_sub    = SENSOR_PUBSUB.subscriber().expect("Could not create mqtt subscriber");
    let sensor_display_sub = SENSOR_PUBSUB.subscriber().expect("Could not create display subscriber");

    spawner.spawn(unwrap!(button_task(button, &DISPLAY_COMMANDS)));
    spawner.spawn(unwrap!(mqtt_task(stack, sensor_mqtt_sub, wifi_mqtt_sub, &WIFI_COMMAND_SIGNAL)));
    spawner.spawn(unwrap!(sensor_task(sensor_pub, htu21, onewire, core_temp_sensor)));
    spawner.spawn(unwrap!(display_task(display, turtle_gif, sensor_display_sub, &DISPLAY_COMMANDS, wifi_display_sub)));

    loop
    {
        Timer::after_secs(30).await;
        WIFI_COMMAND_SIGNAL.signal(WifiCommand::Disconnect);
        defmt::warn!("Disconnecting!");
    }
}

async fn wifi_init_display(display: &mut MyST7789Display<'_>, wifi_status_display: &mut WifiStatusSub)  
{
    let pixel_spacing_y = 5_u16;
    let line      = |n: u16| -> u16 {pixel_spacing_y + n*(pixel_spacing_y + LOG_FONT.get_height() as u16)};

    display.draw_text(10, line(0), "Initilizing Wifi...",  LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
    display.draw_text(10, line(1), "Try joining WiFi...", LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
    loop 
    {
        match wifi_status_display.next_message_pure().await 
        {
            WifiStatus::Connected => break,
            WifiStatus::ConnectionFailure => 
            {
                display.draw_text(10, line(2), "Join failed!",      LOG_FONT, ERR_COLOR, BG_COLOR).await.expect("Could not draw text");
                display.draw_text(10, line(3), "Trying again in 1s",  LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
            }
            WifiStatus::Timeout => 
            {
                display.draw_text(10, line(2), "Timeout!",      LOG_FONT, ERR_COLOR, BG_COLOR).await.expect("Could not draw text");
                display.draw_text(10, line(3), "Trying again in 1s",  LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
            }
            _ => {}
        }
    }
    display.draw_text(10, line(2), "Join success!",  LOG_FONT, OK_COLOR, BG_COLOR).await.expect("Could not draw text");
    display.draw_text(10, line(3), "                  ",  LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
}

async fn wait_for_ip_display(display: &mut MyST7789Display<'_>, stack: &embassy_net::Stack<'_>)
{
    let pixel_spacing_y = 5_u16;
    let line      = |n: u16| -> u16 {pixel_spacing_y + n*(pixel_spacing_y + LOG_FONT.get_height() as u16)};

    defmt::info!("waiting for link...");
    stack.wait_link_up().await;

    defmt::info!("Waiting for DHCP...");
    display.draw_text(10, line(4), "Waiting for IP from DHCP...", LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
    stack.wait_config_up().await;


    display.draw_text(10, line(5), "IP: OK!",  LOG_FONT, OK_COLOR, BG_COLOR).await.expect("Could not draw text");
    Timer::after_secs(3).await;
}
 