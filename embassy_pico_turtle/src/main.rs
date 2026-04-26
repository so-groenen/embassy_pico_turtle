//! This example uses rust-mqtt on the RP Pico 2 W.
//! It Publishes "Hello, World" periodically every 3 seconds on the topic "api/sensors" to mimic sending sensor values to a broker
//! Subscribes to the topic "api/queries", to mimic recieving queries (ie, smartphone device telling the pi pico to start measuring)

#![no_std]
#![no_main]
#![feature(int_roundings)]

mod onewire;
mod htu21d;
mod adc_core_temp_sensor;

use core::net::SocketAddr;
use embassy_rp::i2c;

use embassy_pico_turtle::wifi_config::{ WifiConfig};
use embassy_rp::adc::Adc;
use embassy_sync::channel::{Channel,Sender};
use embassy_sync::blocking_mutex::raw::{CriticalSectionRawMutex};
use heapless::{String, format};
use rust_mqtt::client::MqttError;
use rust_mqtt::types::ReasonCode;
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
use defmt::*;
use embassy_executor::Spawner;
use embassy_futures::{select::Either};
use embassy_net::{IpAddress, IpEndpoint, tcp::client::{TcpClient, TcpClientState, TcpConnection}};
use embassy_net::{Config, Ipv4Cidr, Stack, StackResources};
use embassy_rp::gpio::{Level, Output};
use embassy_rp::peripherals::{DMA_CH0, I2C0, PIO0, PIO1};
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::{adc, bind_interrupts, dma};
use embassy_time::{Duration, Instant, Timer};
use serde::{Deserialize, Serialize};
// use serde_json_core::heapless::Vec;
use static_cell::StaticCell;
use embedded_nal_async::{TcpConnect};


use embassy_rp::clocks::RoscRng;
use crate::adc_core_temp_sensor::AdcCoreTempSensor;
use crate::htu21d::Htu21d;
use crate::onewire::OneWire;

use {defmt_rtt as _, panic_probe as _};
use embassy_net::Ipv4Address;
 
 

#[derive(Serialize, Deserialize)]
struct SensorData {
    uptime:  String<32>,
    onewire: f32,
    core: f32,
    ext_temp: f32,
    humidity: f32,

}


const TOPIC_SENSORS: &str = "api/sensors";
const TOPIC_QUERIES: &str = "api/queries";
 
const CLIENT_NUM: usize = 1;
const BUFFER_RX: usize  = 512;
const BUFFER_TX: usize  = 512;

const HOST_IP: IpAddress = IpAddress::Ipv4(Ipv4Address::new(192,168,178,52));
const HOST_PORT: u16     = 1883;

type MsgReciever = Channel<CriticalSectionRawMutex, SensorData, 16>;
type MsgSender   = Sender<'static, CriticalSectionRawMutex, SensorData, 16>;
type MqttTcpConn<'a>   = TcpConnection<'a,CLIENT_NUM,BUFFER_RX,BUFFER_TX>;

impl SensorData
{
    fn new(uptime: Duration, onewire_temp: f32, core_temp: f32, ext_temp: f32, humidity: f32)  -> Self
    {

        let uptime   = uptime.as_secs();
        let sec      = uptime.rem_euclid(60);
        let min      = uptime.div_floor(60);
        let hour     = min.div_floor(60);

        let uptime: String<32> = format!("{}h {}m {}s", hour, min, sec).unwrap();

        Self { uptime, onewire: onewire_temp, core: core_temp, ext_temp, humidity}
    }
}

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;         //PIO block 0 / State Machine 0 for Wifi
    DMA_IRQ_0  => dma::InterruptHandler<DMA_CH0>; //DMA interrupts for SPI/PIO (for cortex to communicate with cyw43 chip)

    PIO1_IRQ_0 => InterruptHandler<PIO1>;         //PIO block 1 / State Machine 0 for OneWire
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

const PIO_STATEMACHINE: usize = 1;
const SENSOR_ERRVAL: f32      = -1_f32;


#[embassy_executor::task]
async fn sensor_task(sender: MsgSender, mut htu21: Htu21d<'static, I2C0>, mut onewire: OneWire<'static, PIO1, PIO_STATEMACHINE>, mut core_temp_sensor: AdcCoreTempSensor<'static>) //onewire: &'static mut OneWire<'static,PIO0>
{

    let start = Instant::now();

    if let Err(e) = onewire.scan().await
    {
        error!("Probe disconnected: {:?}", e);
        return;
    }
    if let Err(e) = htu21.init().await
    {
        error!("Could not init htu21 sensor: {:?}", e);
        return;
    }

    loop 
    {   
        let onewire_temp = onewire.read_async_temp().await.unwrap_or_else(|e|
        {
            warn!("Probe (One wire)  temperature error: {:?}",e);
            SENSOR_ERRVAL
        });
        let core_temp    = core_temp_sensor.read_async_temp().await.unwrap_or_else(|e|
        {
            warn!("Core (ADC): temperature error: {:?}",e);
            SENSOR_ERRVAL

        });
        let ext_temp     = htu21.read_async_temp().await.unwrap_or_else(|e|
        {
            warn!("External (I2C) temperature error: {:?}",e);
            SENSOR_ERRVAL

        });
 
        let humidity     = htu21.read_async_humidity().await.unwrap_or_else(|e|
        {
            warn!("humidity: {:?}",e);
            SENSOR_ERRVAL
        });

        info!("One Wire temperature: {}°C", onewire_temp);
        info!("Core temperature: {}°C", core_temp);
        info!("Ext temperature: {}°C", ext_temp);
        info!("Relative humidity {}%", humidity);

        let uptime       = Instant::now();
        let uptime       = uptime.duration_since(start);
        let sensor_data  = SensorData::new(
            uptime,
            onewire_temp.round_with(2),
            core_temp.round_with(2),
            ext_temp.round_with(2),
            humidity.round_with(2));
        sender.send(sensor_data).await;

        Timer::after_secs(3).await;
    }
}




// Async Message I/O for MQTT protocol over TCP network
#[embassy_executor::task]
async fn mqtt_tasks(stack: embassy_net::Stack<'static>, rx: &'static MsgReciever)
{
    let client_state: TcpClientState<CLIENT_NUM, BUFFER_RX,BUFFER_TX> = TcpClientState::new();
 
    let tcp_client                  = TcpClient::new(stack, &client_state);
    let remote_endpoint:SocketAddr = IpEndpoint::new(HOST_IP,HOST_PORT).into();

 
    static SENSOR_DATA_BUFF: StaticCell<[u8;128]> = StaticCell::new();
    let sensor_buffer = SENSOR_DATA_BUFF.init([0_u8;128]);
    
    loop
    {
        let mut client_buffer =  [0; 1024];
        let mut client_buffer =  BumpBuffer::new(&mut client_buffer); // Bumpbuffer does NOT own the buffer, hence we need to create a new one after each loop iteration.
        info!("stack is up: {}", stack.is_link_up());
        if let Err(e) = mqtt_connection_cycle(&tcp_client, &remote_endpoint, sensor_buffer, rx, &mut client_buffer).await
        {
            error!("Mqtt connection fail: {:?}", e);
            warn!("Reconnecting in 5s");
            Timer::after_secs(5).await;
        }
    }
   
}
 
async fn mqtt_connection_cycle<'a>(tcp_client: &TcpClient<'a, CLIENT_NUM, BUFFER_RX,BUFFER_TX>, 
                                    remote_endpoint: &SocketAddr,
                                    sensor_buffer: &'a mut [u8],
                                    rx: &'static MsgReciever,
                                    client_buffer: &'a mut BumpBuffer<'a>) -> Result<(), MqttError<'a>>
{
    let connection = match tcp_client.connect(*remote_endpoint).await
    {
        Ok(connection) => connection, 
        Err(e)         => 
        {
            error!("COULD NOT CONNECT: {:?}", e);
            return Err(MqttError::Disconnect {
                reason: ReasonCode::AdministrativeAction,
                reason_string: Some(MqttString::from_str("Tcp Connection error").unwrap()),
                server_reference: None});
            }
    };

    rx.clear(); // clear reception buffer

        
    let mut client = Client::<MqttTcpConn,BumpBuffer, 1, 1, 1, 16>::new(client_buffer);
    info!("Connected to host!");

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
            info!("Subscribed with reason code")
        }
        Ok(e) => 
        {
            error!("Expected Suback but received event: {:?}",e);
            // return Err(e);
        }
        Err(e) =>
        {
            error!("Failed to receive Suback: {:?}", e);
            return Err(e);
        }
    }

    loop
    {
        match embassy_futures::select::select(client.poll(), rx.receive()).await
        {
            Either::First(mqtt_res) => 
            {
                match mqtt_res 
                {
                    Ok(Event::Publish(payload)) => //The server sent a PUBLISH packet.
                    {
                        info!("Publish received");
                        let message = str::from_utf8(&payload.message).expect("COuld not convert");
                        info!("Got: {}", message);
                        // break;
                    }
                    Ok(e)  => info!("Other event: {:?}", e),
                    Err(MqttError::RecoveryRequired) => 
                    {
                        return Err(MqttError::RecoveryRequired);
                    }
                    Err(e) => 
                    {
                        warn!("mqtt error: {:?}", e);
                    }
                }
            }
            Either::Second(msg_to_publish) => 
            {
                let len = match serde_json_core::to_slice(&msg_to_publish, sensor_buffer)
                {
                    Ok(len) => len,
                    Err(_) => {warn!("Could not parse json data"); continue;}
                };
                let serialized = Bytes::from(&sensor_buffer[..len]);
                match client.publish(&pub_options, serialized).await
                {
                    Ok(id) => 
                    {
                        if id.is_none()
                        {
                            error!("PACKED ID IS NONE");
                        }
                        let id = id.unwrap();
                        let u = id.get();
                        info!("Published message with packet identifier {}", u);
                    }
                    Err(e) => 
                    {
                        warn!("Failed to send Publish: {:?}", e);
                    }
                };
            }       
        }
    }
    // Ok(())
}

#[embassy_executor::main]
async fn main(spawner: Spawner) 
{
    let p       = embassy_rp::init(Default::default());
    let fw      = aligned_bytes!("../cyw43-firmware/43439A0.bin");
    let clm     = aligned_bytes!("../cyw43-firmware/43439A0_clm.bin");
    let nvram   = aligned_bytes!("../cyw43-firmware/nvram_rp2040.bin");
    let mut rng = RoscRng;

    let sda = p.PIN_16;
    let scl = p.PIN_17;
 
    let pwr     = Output::new(p.PIN_23, Level::Low);
    let cs      = Output::new(p.PIN_25, Level::High);
    let adc     = Adc::new(p.ADC, Irqs, Default::default());
    let i2c     = i2c::I2c::new_async(p.I2C0, scl, sda, Irqs, i2c::Config::default());
    let mut pio0 =  Pio::new(p.PIO0, Irqs);
    let mut pio1 =  Pio::new(p.PIO1, Irqs);




    let spi     = PioSpi::new(
        &mut pio0.common,
        pio0.sm0,
        // SPI communication won't work if the speed is too high, so we use a divider larger than `DEFAULT_CLOCK_DIVIDER`.
        // See: https://github.com/embassy-rs/embassy/issues/3960.
        RM2_CLOCK_DIVIDER,
        // FixedU32::from_bits(0x0500),
        pio0.irq0,
        cs,
        p.PIN_24,
        p.PIN_29,
        dma::Channel::new(p.DMA_CH0, Irqs),
    );

    
    static STATE: StaticCell<cyw43::State> = StaticCell::new();
    let state = STATE.init(cyw43::State::new());
    let (net_device, mut control, runner) = cyw43::new(state, pwr, spi, fw, nvram).await;

    spawner.spawn(unwrap!(cyw43_task(runner)));

    control.init(clm).await;
    control
        .set_power_management(cyw43::PowerManagementMode::None)
        .await;


    Timer::after_millis(500).await;
    let config = Config::dhcpv4(Default::default());
    // Use static IP configuration instead of DHCP
    // let config = embassy_net::Config::ipv4_static(embassy_net::StaticConfigV4 {
    //    address: Ipv4Cidr::new(Ipv4Address::new(192, 168, 69, 2), 24),
    //    dns_servers: Vec::new(),
    //    gateway: Some(Ipv4Address::new(192, 168, 69, 1)),
    // });

    // Generate random seed
    let seed = rng.next_u64();
 
    // Init network stack
    static RESOURCES: StaticCell<StackResources<5>> = StaticCell::new();
    let (stack, runner) = embassy_net::new(net_device, config, RESOURCES.init(StackResources::new()), seed);

    info!("Spawning net task");
    spawner.spawn(unwrap!(net_task(runner)));
    let wifi_config = WifiConfig::new();


    info!("Try joining:");
    loop
    {
        let mut join_options = JoinOptions::new(wifi_config.password.as_bytes());
        join_options.auth    = cyw43::JoinAuth::Wpa2;

        match embassy_futures::select::select(control.join(wifi_config.ssid, join_options), Timer::after_secs(5)).await
        {
            Either::First(wifi) => 
            {
                match wifi 
                {
                    Ok(_) => break, 
                    Err(e) => 
                    {
                        error!("join failed: {:?}", e);
                        warn!("Try again after 1s");
                        control.leave().await;
                        Timer::after_secs(1).await;
                    }
                }
            }
            Either::Second(_) => 
            {
                control.leave().await;
                warn!("Wifi time out! try again ...");
            } 
        }

        // match control.join(wifi_config.ssid, join_options).await
        // {
        //     Err(e) => 
        //     {
        //         control.leave().await;
        //         error!("join failed: {:?}", e);
        //         warn!("Try again after {}s", trial_secs);
        //         Timer::after_secs(trial_secs).await;
        //         trial_secs += 1;
        //     }
        //     Ok(_) => break,
        // }
    }
    info!("JOIN SUCCESS");
    // while let Err(err) = control
    //     .join(wifi_config.ssid, join_options)
    //     .await
    // {
    //     error!("join failed: {:?}", err);
    //     warn!("Try again after {}s", trial_secs);
    //     Timer::after_secs(trial_secs).await;
    //     trial_secs += 1;
    // }

    info!("waiting for link...");
    stack.wait_link_up().await;
    
    info!("Waiting for DHCP...");
    stack.wait_config_up().await;

    // let cfg = wait_for_config(stack).await;
    // let local_addr = cfg.address.address();
    // info!("IP address: {:?}", local_addr);

    // And now we can use it!
    info!("Stack is up!");

 //  
        // Sensors:
    let core_temp_sensor = AdcCoreTempSensor::new(adc, p.ADC_TEMP_SENSOR);
    let onewire          = OneWire::new(p.PIN_3, &mut pio1.common, pio1.sm1);
    let htu21            = Htu21d::new(i2c);

    static CHANNEL: MsgReciever = Channel::new();
 
    spawner.spawn(unwrap!(mqtt_tasks(stack, &CHANNEL)));
    spawner.spawn(unwrap!(sensor_task(CHANNEL.sender(), htu21, onewire, core_temp_sensor)));

    loop
    {
        control.gpio_set(0, true).await;
        Timer::after_secs(1).await;
        control.gpio_set(0, false).await;
        Timer::after_secs(1).await;

    }
}

 

 