 
#![no_std]
#![no_main]
#![feature(int_roundings)]

mod onewire;
mod htu21d;
mod adc_core_temp_sensor;

use core::net::SocketAddr;
use embassy_futures::select; 
use embassy_rp::spi::Spi;
use embassy_rp::{clocks, gpio, i2c, spi};
use embassy_sync::signal::Signal;
use embedded_io_async::ErrorKind;
use core::fmt::{Write};
use defmt::{self, unwrap};
use embassy_pico_turtle::wifi_config::{ WifiConfig};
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
use crate::htu21d::Htu21d;
use crate::onewire::OneWire;

use {defmt_rtt as _, panic_probe as _};
use embassy_net::Ipv4Address;
 
 

#[derive(Serialize, Deserialize, Clone, defmt::Format)]
struct SensorData
{
    uptime:  String<32>,//h:m:s
    onewire: f32,       //°C
    core: f32,          //°C
    ext_temp: f32,      //°C
    humidity: f32,      //%
}
impl SensorData
{
    fn new(uptime: Duration, onewire_temp: f32, core_temp: f32, ext_temp: f32, humidity: f32)  -> Self
    {

        let uptime    = uptime.as_secs();
        let sec       = uptime % 60 ;
        let total_min = uptime.div_floor(60);
        let hour      = total_min.div_floor(60);
        let min       = total_min % 60;

        let uptime: String<32> = format!("{}h {}m {}s", hour, min, sec).unwrap();

        Self { uptime, onewire: onewire_temp, core: core_temp, ext_temp, humidity}
    }
}





#[derive(Clone, Copy, Debug, defmt::Format, PartialEq)]
enum State
{
    OnEnter,
    Play,
}

#[derive(Clone, Copy, Debug, defmt::Format, PartialEq)]
enum DisplayMode
{
    Gif(State),
    SensorText(State),
    Sleeping,
}

impl DisplayMode {
    fn next_active(self) -> Self 
    {
        match self
        {
            DisplayMode::Gif(x)        => DisplayMode::SensorText(x),   
            DisplayMode::SensorText(x) => DisplayMode::Gif(x),
            DisplayMode::Sleeping      => DisplayMode::Sleeping // !!!!
        }
    }
    fn play(self) -> Self 
    {
        match self
        {
            DisplayMode::Gif(_)        =>  DisplayMode::Gif(State::Play),
            DisplayMode::SensorText(_) =>  DisplayMode::SensorText(State::Play),
            DisplayMode::Sleeping      =>  DisplayMode::Sleeping, // !!!!
        }
    }
    
}

 
enum DisplayCommand
{
    Next(DisplayMode),
    Sleep,
    WakeUp(DisplayMode)
}  



const DISPLAY_SLEEP_TIME: Duration = Duration::from_secs(10);
const SENSOR_DELAY_TIME:  Duration = Duration::from_secs(1);


// MQTT

const TOPIC_SENSORS: &str = "api/sensors";
const TOPIC_QUERIES: &str = "api/queries";
 
const CLIENT_NUM: usize = 1;
const BUFFER_RX: usize  = 512;
const BUFFER_TX: usize  = 512;

const HOST_IP: IpAddress = IpAddress::Ipv4(Ipv4Address::new(192,168,178,52));
const HOST_PORT: u16     = 1883;

// CHANNELS

const MAX_SUB: usize     = 2;
const MAX_PUB: usize     = 1;
const MAX_CAP: usize     = 4;
const MAX_COMMAND: usize = 16;

type SensorPubSubChannel = PubSubChannel<ThreadModeRawMutex, SensorData, MAX_CAP, MAX_SUB,MAX_PUB>;
type SensorSubscriber    = Subscriber<'static,ThreadModeRawMutex, SensorData, MAX_CAP, MAX_SUB,MAX_PUB>;
type SensorPublisher     = Publisher<'static,ThreadModeRawMutex, SensorData, MAX_CAP, MAX_SUB,MAX_PUB>;
type DisplayCommands     = Channel<ThreadModeRawMutex, DisplayCommand, MAX_COMMAND>;
type MyST7789Display<'a> = ST7789Display<'a, NoPin, Output<'a>, Output<'a> ,SPI0>;

static DISPLAY_COMMANDS:   DisplayCommands  = Channel::new();
static SENSOR_PUBSUB:  SensorPubSubChannel = SensorPubSubChannel::new();

#[derive(Clone, Copy, defmt::Format, PartialEq, Debug)]
enum WifiStatus
{
    Connected,
    Disconnected,
    Connecting,
    Timeout,
    ConnectionFailure
}
 


#[derive(Clone, Copy, defmt::Format)]
enum WifiCommand
{
    Connect,
    Disconnect,
}

const WIFI_SUB: usize = 2;
const WIFI_PUB: usize = 1;
const WIFI_CAP: usize = 1;

type WifiStatusPubSub  = PubSubChannel<ThreadModeRawMutex, WifiStatus, WIFI_CAP, WIFI_SUB,WIFI_PUB>;
type WifiStatusSub     = Subscriber<'static,ThreadModeRawMutex, WifiStatus, WIFI_CAP, WIFI_SUB,WIFI_PUB>;
type WifiStatusPub     = Publisher<'static,ThreadModeRawMutex, WifiStatus, WIFI_CAP, WIFI_SUB,WIFI_PUB>;
type WifiCommandSignal = Signal<ThreadModeRawMutex, WifiCommand>;

// static WIFI_STATUS_SIGNAL: WifiStatusSignal   = WifiStatusSignal::new();
static WIFI_COMMAND_SIGNAL: WifiCommandSignal = WifiCommandSignal::new();
static WIFI_STATUS: WifiStatusPubSub          = WifiStatusPubSub::new();
struct WifiController<'a>
{
    wifi_config: WifiConfig,
    control:  cyw43::Control<'a>,
    publisher: WifiStatusPub,
}

impl<'a> WifiController<'a>
{
    pub fn new(wifi_config: WifiConfig, control: cyw43::Control<'a>, publisher: WifiStatusPub) -> Self
    {
        Self {wifi_config, control, publisher}
    }
    pub async fn disconnect(&mut self)
    {
        self.control.leave().await;
        self.publisher.publish_immediate(WifiStatus::Disconnected);
    }
    pub async fn wifi_reconnect_cycle(&mut self, timeout: Duration, reco_duration: Duration)
    {
        // self.disconnect().await;
        loop
        {
            let mut join_options = JoinOptions::new(self.wifi_config.password.as_bytes());
            join_options.auth    = cyw43::JoinAuth::Wpa2;
            defmt::info!("wifi_reconnect_cycle: try join");
 

            self.publisher.publish_immediate(WifiStatus::Connecting);

            let join_future = self.control.join(self.wifi_config.ssid, join_options);
            match embassy_futures::select::select(join_future, Timer::after(timeout)).await
            {
                Either::First(wifi) => 
                {
                    match wifi 
                    {
                        Ok(_) => break, 
                        Err(e) => 
                        {
                            defmt::error!("wifi_reconnect_cycle: Rejoin failed: {:?}", e);
                            defmt::warn!("wifi_reconnect_cycle: Try again after {:?}", reco_duration);
                            self.control.leave().await;
                            self.publisher.publish_immediate(WifiStatus::ConnectionFailure);
                            Timer::after(reco_duration).await;
                        }
                    }
                }
                Either::Second(_) => 
                {
                    self.control.leave().await;
                    self.publisher.publish_immediate(WifiStatus::Timeout);
                    defmt::warn!("wifi_reconnect_cycle: Wifi time out! try again ...");
                } 
            }
        }
        self.publisher.publish_immediate(WifiStatus::Connected);
        defmt::info!("wifi_reconnect_cycle: Wifi reconnection success!");
    }
}

 
const PIO_STATEMACHINE: usize = 1;
const SENSOR_ERRVAL: f32      = -1_f32;
type MqttTcpConn<'a> = TcpConnection<'a,CLIENT_NUM,BUFFER_RX,BUFFER_TX>;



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
  
use num_traits::float::FloatCore;
trait Precision 
{
    fn round_with(self, n: u32) -> Self;
}

impl Precision for f32
{
    fn round_with(self, n: u32) -> Self
    {
        let p = 10_u32.pow(n) as f32;
        (self * p).round() / p
    }
}

////// SENSOR TASK //////

#[embassy_executor::task]
async fn sensor_task(publisher: SensorPublisher, mut htu21: Htu21d<'static, I2C0>, mut onewire: OneWire<'static, PIO1, PIO_STATEMACHINE>, mut core_temp_sensor: AdcCoreTempSensor<'static>) //onewire: &'static mut OneWire<'static,PIO0>
{

    let start = Instant::now();

    if let Err(e) = htu21.init().await
    {
        defmt::error!("*SENSOR_TASK: Could not init htu21 sensor: {:?}", e);
        return;
    }

    if let Err(e) = onewire.scan().await
    {
        defmt::error!("*SENSOR_TASK: Probe disconnected: {:?}", e);
        return;
    }
    
    loop 
    {   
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
        let ext_temp     = htu21.read_async_temp().await.unwrap_or_else(|e|
        {
            defmt::warn!("*SENSOR_TASK: External (I2C) temperature error: {:?}",e);
            SENSOR_ERRVAL

        });
 
        let humidity     = htu21.read_async_humidity().await.unwrap_or_else(|e|
        {
            defmt::warn!("*SENSOR_TASK: humidity: {:?}",e);
            SENSOR_ERRVAL
        });

        defmt::info!("*SENSOR_TASK: One Wire temperature: {}°C", onewire_temp);
        defmt::info!("*SENSOR_TASK: Core temperature: {}°C", core_temp);
        defmt::info!("*SENSOR_TASK: Ext temperature: {}°C", ext_temp);
        defmt::info!("*SENSOR_TASK: Relative humidity {}%", humidity);

        let uptime       = Instant::now();
        let uptime       = uptime.duration_since(start);
        let sensor_data  = SensorData::new(
            uptime,
            onewire_temp.round_with(2),
            core_temp.round_with(2),
            ext_temp.round_with(2),
            humidity.round_with(2));
        // sender.send(sensor_data).await;
        publisher.publish_immediate(sensor_data);

        Timer::after(SENSOR_DELAY_TIME).await;
    }
}

#[derive(defmt::Format)]
enum MqttTaskErrors<'a>
{
    MqttErr(MqttError<'a>),
    TcpErr(tcp::Error),
}

impl<'a> From<MqttError<'a>> for MqttTaskErrors<'a>
{
    fn from(value: MqttError<'a>) -> Self 
    {
        MqttTaskErrors::MqttErr(value)    
    }
}
 
const WIFI_RECO_TIMEOUT: Duration = Duration::from_secs(5);
const WIFI_RETRY_AFTER:  Duration = Duration::from_secs(5);


// Async Message I/O for MQTT protocol over TCP network
#[embassy_executor::task]
async fn mqtt_task(stack: embassy_net::Stack<'static>, mut subscriber: SensorSubscriber, mut wifi_status: WifiStatusSub,)
{
    let client_state: TcpClientState<CLIENT_NUM, BUFFER_RX,BUFFER_TX> = TcpClientState::new();
 
    let tcp_client                 = TcpClient::new(stack, &client_state);
    let remote_endpoint:SocketAddr = IpEndpoint::new(HOST_IP,HOST_PORT).into();
 
    static SENSOR_DATA_BUFF: StaticCell<[u8;128]> = StaticCell::new();
    let sensor_buffer = SENSOR_DATA_BUFF.init([0_u8;128]);
    
    // let subscriber = &mut subscriber;
    // let control    = &mut control;
    loop
    {
        let mut client_buffer =  [0; 1024];
        let mut client_buffer =  BumpBuffer::new(&mut client_buffer); // Bumpbuffer does NOT own the buffer, hence we need to create a new one after each loop iteration.
        defmt::info!("*MQTT_TASK: stack is up: {}", stack.is_link_up());
        defmt::info!("*MQTT_TASK: config is up: {}", stack.is_config_up());

        if let Err(e) =  mqtt_connection_cycle(&tcp_client, &remote_endpoint, sensor_buffer, &mut subscriber, &mut client_buffer).await
        {
            match e
            {
                MqttTaskErrors::MqttErr(mqtt_err) => 
                {
                    defmt::error!("*MQTT_TASK: Mqtt connection fail: {:?}", mqtt_err);
                    defmt::warn!("Reconnecting in 5s");
                    Timer::after_secs(5).await;
                }
                MqttTaskErrors::TcpErr(tcp_err) => 
                {
                    defmt::assert_eq!(tcp_err, tcp::Error::ConnectionReset);
                    // WIFI_STATUS_SIGNAL.signal(false);
                    defmt::error!("*MQTT_TASK: TCP connection fail: {:?}", tcp_err);
                    defmt::info!("MQTT_TASK: Try Reconnect");
                    WIFI_COMMAND_SIGNAL.signal(WifiCommand::Disconnect);
                    Timer::after_millis(500).await;
                    WIFI_COMMAND_SIGNAL.signal(WifiCommand::Connect);
                    while wifi_status.next_message_pure().await != WifiStatus::Connected
                    {
                    }

                    // wifi_reconnect_cycle(control, WIFI_RECO_TIMEOUT, WIFI_RETRY_AFTER).await;
                    stack.wait_link_up().await;
                    stack.wait_config_up().await;
                    defmt::info!("MQTT_TASK: TCP/IP reconnection success!");
                    // WIFI_STATUS_SIGNAL.signal(true);
                }
            }
        }
        
    }
   
}
 
async fn mqtt_connection_cycle<'a>(tcp_client: &TcpClient<'a, CLIENT_NUM, BUFFER_RX,BUFFER_TX>, 
                                    remote_endpoint: &SocketAddr,
                                    sensor_buffer: &'a mut [u8],
                                    subscriber: &mut SensorSubscriber,
                                    client_buffer: &'a mut BumpBuffer<'a>) -> Result<(), MqttTaskErrors<'a>>
{
    let connection  = match tcp_client.connect(*remote_endpoint).await
    {
        Ok(connection) => connection, 
        Err(e)         => 
        {
            defmt::error!("mqtt_connection_cycle: COULD NOT CONNECT: {:?}", e);
            return Err(MqttTaskErrors::TcpErr(e));
        }
    };

    while let Some(_) = subscriber.try_next_message_pure() // We clear all the message when starting a new connection cycle
    {
    }
    
        
    let mut client = Client::<MqttTcpConn,BumpBuffer, 1, 1, 1, 16>::new(client_buffer);
    defmt::info!("*MQTT_TASK: Connected to host!");

    let connect_options = ConnectOptions::new()
        .clean_start()
        .session_expiry_interval(SessionExpiryInterval::NeverEnd)
        .user_name(MqttString::try_from("me").unwrap())
        .password(MqttBinary::try_from("").unwrap());
    

    // Setup connection
    client.connect(connection, &connect_options, Some(MqttString::from_str("idd").unwrap())).await?;
 
    
    let topic_sub   = TopicName::new(MqttString::from_str(TOPIC_QUERIES).unwrap()).unwrap();    
    let topic_pub   = TopicName::new(MqttString::from_str(TOPIC_SENSORS).unwrap()).unwrap();
    let pub_options =
        PublicationOptions::new(TopicReference::Mapping(topic_pub.clone(), 1)).exactly_once();

    client.subscribe(topic_sub.as_borrowed().into(), SubscriptionOptions::new().exactly_once()).await.unwrap();


    // Wait for subscription acknowledgement
    match client.poll().await 
    {
        Ok(Event::Suback(_)) =>
        {
            defmt::info!("*MQTT_TASK: Subscribed with reason code");
        }
        Ok(e) => 
        {
            defmt::error!("*MQTT_TASK: Expected Suback but received event: {:?}",e);
            // return Err(e);
        }
        Err(e) =>
        {
            defmt::error!("*MQTT_TASK: Failed to receive Suback: {:?}", e);
            return Err(MqttTaskErrors::MqttErr(e));
        }
    }

    loop
    {
        match embassy_futures::select::select(client.poll(), subscriber.next_message_pure()).await
        {
            Either::First(mqtt_res) => 
            {
                match mqtt_res 
                {
                    Ok(Event::Publish(payload)) => //The server sent a PUBLISH packet.
                    {
                        defmt::info!("Publish received");
                        let message = str::from_utf8(&payload.message).expect("COuld not convert");
                        defmt::info!("Got: {}", message);
                    }
                    Ok(e)  => defmt::info!("*MQTT_TASK: Other event: {:?}", e),
                    Err(MqttError::RecoveryRequired) => 
                    {
                        return Err(MqttTaskErrors::MqttErr(MqttError::RecoveryRequired));
                    }
                    Err(MqttError::Network(e)) => 
                    {
                        defmt::error!("*MQTT_TASK: mqtt network error: {:?}", e);
                        match e 
                        {
                            ErrorKind::ConnectionReset => 
                            {
                                 return Err(MqttTaskErrors::TcpErr(tcp::Error::ConnectionReset))    
                            }
                            _ => {}
                        }
                    }
                    Err(e) => 
                    {
                        defmt::error!("*MQTT_TASK: mqtt other error: {:?}", e);
                    }
                }
            }
            Either::Second(msg_to_publish) => 
            {
                let len = match serde_json_core::to_slice(&msg_to_publish, sensor_buffer)
                {
                    Ok(len) => len,
                    Err(_) => {defmt::warn!("Could not parse json data"); continue;}
                };
                let serialized = Bytes::from(&sensor_buffer[..len]);
                match client.publish(&pub_options, serialized).await
                {
                    Ok(id) => 
                    {
                        if id.is_none()
                        {
                            defmt::error!("*MQTT_TASK: PACKED ID IS NONE");
                        }
                        let id = id.unwrap();
                        let u = id.get();
                        defmt::info!("*MQTT_TASK: Published message with packet identifier {}", u);
                    }
                    Err(e) => 
                    {
                        defmt::warn!("*MQTT_TASK: Failed to send Publish: {:?}", e);
                    }
                };
            }       
        }
    }
    // Ok(())
}
//////// WIFI HANDLER //////
#[embassy_executor::task]
async fn wifi_task(mut wifi_controller: WifiController<'static>)
{
    loop 
    {
        match WIFI_COMMAND_SIGNAL.wait().await
        {
            WifiCommand::Connect    => wifi_controller.wifi_reconnect_cycle(WIFI_RECO_TIMEOUT, WIFI_RETRY_AFTER).await,
            WifiCommand::Disconnect => wifi_controller.disconnect().await,
        }
    }
}



//////// BUTTON TOGGLE TAKS FOR DISPLAY TASK /////

#[embassy_executor::task]
async fn mode_toggle(mut button: Input<'static>, commands: &'static DisplayCommands)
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
        _                   => DisplayMode::Gif(State::OnEnter),
    };

    // Init gif iterator:
    let mut frame_it = make_frame_it(current_mode);

    let mut latest_sensor_data: Option<SensorData> = None; 
    let mut latest_wifi_status: WifiStatus         = WifiStatus::Connected; 
    // let mut ticker: Option<Ticker> = None; 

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
                        // ticker       = Some(Ticker::every(Duration::from_millis(33)));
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
                                
                                // let ticker_fut = ticker.as_mut().unwrap().next();

                                if let Ok(cmd) = commands.try_receive()
                                {
                                    current_mode = handle_display_mode(cmd, &mut display).await
                                }

                                // match select(Timer::after_millis(5), commands.receive()).await
                                // {
                                //     Either::First(_)    => continue,
                                //     Either::Second(cmd) => {current_mode = handle_display_mode(cmd, &mut display).await},
                                // }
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
    let fw      = aligned_bytes!("../cyw43-firmware/43439A0.bin");      // cyw 43 wifi driver firmware
    let clm     = aligned_bytes!("../cyw43-firmware/43439A0_clm.bin");  // Country Locale Matrix: 
    let nvram   = aligned_bytes!("../cyw43-firmware/nvram_rp2040.bin"); // cyw43 Non-Volatile RAM config: RF settings etc
    let mut rng = RoscRng;

// Load data
    let turtle_gif: Gif<Rgb565>   = tinygif::Gif::from_slice(include_bytes!("../assets/Ferris-240x240.gif")).unwrap();

// Sensors:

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
    config.frequency = clocks::clk_sys_freq()/4;//Hz 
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

    let pixel_spacing_y = 5_u16;
    let line      = |n: u16| -> u16 {pixel_spacing_y + n*(pixel_spacing_y + LOG_FONT.get_height() as u16)};

    display.draw_text(10, line(0), "Initilizing Wifi...",  LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");


// c43 WIFI Set up, using PIO State Machine, emulating SPI: Does everything without the CPU, only PIO + DMA!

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

    // Set up Wifi Driver
    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let state = STATE.init(cyw43::State::new());
    let (net_device, mut control, runner) = cyw43::new(state, pwr, piospi, fw, nvram).await;

    spawner.spawn(unwrap!(cyw43_task(runner)));

    control.init(clm).await;
    control
        .set_power_management(cyw43::PowerManagementMode::None)
        .await;


    // Setup DHCP for dynamic IP ...
    let mut config            = DhcpConfig::default();
    config.max_lease_duration = Some(Duration::from_secs(60*60*24)); //Ensure we stay connected! Otherwise we need to reconnect, which we need to handle more cleanly.
    let config = Config::dhcpv4(config);
    let seed   = rng.next_u64();
 
    // Init network stack
    static RESOURCES: StaticCell<StackResources<7>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(net_device, config, RESOURCES.init(StackResources::new()), seed);

    defmt::info!("Spawning net task");
    spawner.spawn(unwrap!(net_task(runner)));
    // let wifi_config = WifiConfig::new();

    let wifi_status_pub         = WIFI_STATUS.publisher().expect("Could not create wifi status publisher");
    let mut wifi_status_display = WIFI_STATUS.subscriber().expect("Could not create wifi status sub 1");
    let wifi_status_mqtt        = WIFI_STATUS.subscriber().expect("Could not create wifi status sub 2");
 

    spawner.spawn(unwrap!(wifi_task(WifiController::new(WifiConfig::new(), control, wifi_status_pub))));
    WIFI_COMMAND_SIGNAL.signal(WifiCommand::Connect);
    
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
    defmt::info!("JOIN SUCCESS");

    defmt::info!("waiting for link...");
    stack.wait_link_up().await;

    defmt::info!("Waiting for DHCP...");
    display.draw_text(10, line(4), "Waiting for IP from DHCP...", LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
    stack.wait_config_up().await;

    
    defmt::info!("Stack is up!");
    display.draw_text(10, line(5), "IP: OK!",  LOG_FONT, OK_COLOR, BG_COLOR).await.expect("Could not draw text");
    Timer::after_secs(3).await;


    let sensor_pub         = SENSOR_PUBSUB.publisher().expect("Could not create publisher");
    let sensor_mqtt_sub    = SENSOR_PUBSUB.subscriber().expect("Could not create mqtt subscriber");
    let sensor_display_sub = SENSOR_PUBSUB.subscriber().expect("Could not create display subscriber");

    spawner.spawn(unwrap!(mode_toggle(button, &DISPLAY_COMMANDS)));
    spawner.spawn(unwrap!(mqtt_task(stack, sensor_mqtt_sub, wifi_status_mqtt)));
    spawner.spawn(unwrap!(sensor_task(sensor_pub, htu21, onewire, core_temp_sensor)));
    spawner.spawn(unwrap!(display_task(display, turtle_gif, sensor_display_sub, &DISPLAY_COMMANDS, wifi_status_display)));

    loop
    {
        Timer::after_secs(30).await;
        WIFI_COMMAND_SIGNAL.signal(WifiCommand::Disconnect);
        defmt::warn!("Disconnecting!");
    }
}

 
// async fn wifi_reconnect_cycle(control: &mut cyw43::Control<'_>, timeout: Duration, reco_duration: Duration)
// {
//     let wifi_config      = WifiConfig::new();
//     control.leave().await;
//     loop
//     {
//         let mut join_options = JoinOptions::new(wifi_config.password.as_bytes());
//         join_options.auth    = cyw43::JoinAuth::Wpa2;
//         defmt::info!("wifi_reconnect_cycle: try rejoin");
//         let join_future = control.join(wifi_config.ssid, join_options);

//         match embassy_futures::select::select(join_future, Timer::after(timeout)).await
//         {
//             Either::First(wifi) => 
//             {
//                 match wifi 
//                 {
//                     Ok(_) => break, 
//                     Err(e) => 
//                     {
//                         defmt::error!("wifi_reconnect_cycle: Rejoin failed: {:?}", e);
//                         defmt::warn!("wifi_reconnect_cycle: Try again after {:?}", reco_duration);
//                         control.leave().await;
//                         Timer::after(reco_duration).await;
//                     }
//                 }
//             }
//             Either::Second(_) => 
//             {
//                 control.leave().await;
//                 defmt::warn!("wifi_reconnect_cycle: Wifi time out! try again ...");
//             } 
//         }
//     }
//     defmt::info!("wifi_reconnect_cycle: Wifi reconnection success!");
// }
 