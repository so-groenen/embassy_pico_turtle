//! This example uses rust-mqtt on the RP Pico 2 W.
//! It Publishes "Hello, World" periodically every 3 seconds on the topic "api/sensors" to mimic sending sensor values to a broker
//! Subscribes to the topic "api/queries", to mimic recieving queries (ie, smartphone device telling the pi pico to start measuring)

#![no_std]
#![no_main]
 

use embassy_pico_turtle::wifi_config::{ WifiConfig};
use embassy_sync::channel::{Channel,Sender};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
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
use embassy_net::{Config, Stack, StackResources};
use embassy_rp::gpio::{Level, Output};
use embassy_rp::peripherals::{DMA_CH0, PIO0};
use embassy_rp::pio::{InterruptHandler, Pio};
use embassy_rp::{bind_interrupts, dma};
use embassy_time::{Duration, Timer};
use serde::{Deserialize, Serialize};
use serde_json_core::heapless::Vec;
// use serde_json_core::heapless::Vec;
use static_cell::StaticCell;
use embedded_nal_async::{TcpConnect};


use embassy_rp::clocks::RoscRng;
use {defmt_rtt as _, panic_probe as _};
use embassy_net::Ipv4Address;
 
 

#[derive(Serialize, Deserialize)]
struct Data<'a> {
    value_: f32,
    type_: &'a str,
}


const TOPIC_SENSORS: &str = "api/sensors";
const TOPIC_QUERIES: &str = "api/queries";
const TEMPERATURE: &str = "TEMPERATURE";

impl<'a> Data<'a>
{
    fn new(temp: f32) -> Self 
    {
        Self { value_: temp, type_: TEMPERATURE }
    }
}

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
    DMA_IRQ_0 => dma::InterruptHandler<DMA_CH0>;
});

#[embassy_executor::task]
async fn cyw43_task(runner: cyw43::Runner<'static, cyw43::SpiBus<Output<'static>, PioSpi<'static, PIO0, 0>>>) -> ! {
    runner.run().await
}


#[embassy_executor::task]
async fn net_task(mut runner: embassy_net::Runner<'static, cyw43::NetDriver<'static>>) -> ! 
{
    runner.run().await
}
  
type MsgReciever = Channel<ThreadModeRawMutex, Data<'static>, 64>;
type MsgSender   = Sender<'static, ThreadModeRawMutex, Data<'static>, 64>;
 
#[embassy_executor::task]
async fn publish_hello(sender: MsgSender)
{
    loop 
    {
        let temp  = Data::new(42_f32);
        sender.send(temp).await;
    }
}

const CLIENT_NUM: usize = 1;
const BUFFER_RX: usize  = 1024;
const BUFFER_TX: usize  = 1024;

type MqttTcpConn<'a>   = TcpConnection<'a,CLIENT_NUM,BUFFER_RX,BUFFER_TX>;

// Async Message I/O for MQTT protocol over TCP network
#[embassy_executor::task]
async fn mqtt_tasks(stack: embassy_net::Stack<'static>, rx: &'static MsgReciever)
{
    let client_state: TcpClientState<CLIENT_NUM, BUFFER_RX,BUFFER_TX> = TcpClientState::new();

    let tcp_client      = TcpClient::new(stack, &client_state);
    let host_ip         = IpAddress::Ipv4(Ipv4Address::new(192,168,178,52));
    let remote_endpoint = IpEndpoint::new(host_ip,1883);

    let connection = match tcp_client.connect(remote_endpoint.into()).await
    {
        Ok(connection) => connection, 
        Err(e)         => 
        {
            error!("COULD NOT CONNECT: {:?}", e);
            return;
        }
    };
 
 
    let mut buffer = [0; 1024];
    let mut buffer = BumpBuffer::new(&mut buffer);

    
    let mut client = Client::<MqttTcpConn,BumpBuffer, 1, 1, 1, 16>::new(&mut buffer);
    info!("Connected to host!");

    let connect_options = ConnectOptions::new()
        .clean_start()
        .session_expiry_interval(SessionExpiryInterval::NeverEnd)
        .user_name(MqttString::try_from("user").unwrap())
        .password(MqttBinary::try_from("").unwrap());
    

    // Setup connection
    match client.connect(connection, &connect_options,
    Some(MqttString::from_str("id").unwrap())).await 
    {
        Err(_) =>
        {
            Timer::after(Duration::from_secs(3)).await;
            warn!("Could not connect")
        },
        Ok(_) => 
        {
            info!("connected to mqtt");
            // break
        }
    }
 
     
    let topic_sub   = TopicName::new(MqttString::from_str(TOPIC_SENSORS).unwrap()).unwrap();    
    let topic_pub   = TopicName::new(MqttString::from_str(TOPIC_QUERIES).unwrap()).unwrap();
    let pub_options =
        PublicationOptions::new(TopicReference::Mapping(topic_pub.clone(), 1)).exactly_once();

    client.subscribe(topic_sub.as_borrowed().into(),
        SubscriptionOptions::new().exactly_once(),
    ).await.unwrap();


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
            return;
        }
        Err(e) =>
        {
            error!("Failed to receive Suback: {:?}", e);
            return;
        }
    }
    static DATA_BUF: StaticCell<[u8;128]> = StaticCell::new();
    let buffer  = DATA_BUF.init([0_u8;128]);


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
                    Err(e) => 
                    {
                        warn!("mqtt error: {:?}", e);
                    }
                }
            }
            Either::Second(msg_to_publish) => 
            {
                
                match serde_json_core::to_slice(&msg_to_publish, buffer)
                {
                    Ok(len) => 
                    {
                        let serialized = Bytes::from(&buffer[..len]);
                        match client.publish(&pub_options, serialized).await
                        {
                            Ok(id) => 
                            {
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
                    Err(_) => 
                    {
                        warn!("Failed to serialize");
                    }
                }
            }       
        }
        // Timer::after(Duration::from_millis(100)).await;
    }
}


#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p     = embassy_rp::init(Default::default());
    let fw    = aligned_bytes!("../cyw43-firmware/43439A0.bin");
    let clm   = aligned_bytes!("../cyw43-firmware/43439A0_clm.bin");
    let nvram = aligned_bytes!("../cyw43-firmware/nvram_rp2040.bin");
    let mut rng = RoscRng;

    let pwr     = Output::new(p.PIN_23, Level::Low);
    let cs      = Output::new(p.PIN_25, Level::High);
    let mut pio = Pio::new(p.PIO0, Irqs);
    let spi     = PioSpi::new(
        &mut pio.common,
        pio.sm0,
        // SPI communication won't work if the speed is too high, so we use a divider larger than `DEFAULT_CLOCK_DIVIDER`.
        // See: https://github.com/embassy-rs/embassy/issues/3960.
        RM2_CLOCK_DIVIDER,
        pio.irq0,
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
    Timer::after_millis(200).await;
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

    spawner.spawn(unwrap!(net_task(runner)));
    let wifi_config = WifiConfig::new();
    
    while let Err(err) = control
        .join(wifi_config.ssid, JoinOptions::new(wifi_config.password.as_bytes()))
        .await
    {
        warn!("join failed: {:?}", err);
    }

    info!("waiting for link...");
    stack.wait_link_up().await;

    info!("Waiting for DHCP...");
    let cfg = wait_for_config(stack).await;
    let local_addr = cfg.address.address();
    info!("IP address: {:?}", local_addr);

    // And now we can use it!
    info!("Stack is up!");

    // And now we can use it!
 
    static CHANNEL: MsgReciever = Channel::new();

    spawner.spawn(unwrap!(mqtt_tasks(stack, &CHANNEL)));
    spawner.spawn(unwrap!(publish_hello(CHANNEL.sender())));

    loop
    {
        control.gpio_set(0, true).await;
        Timer::after_secs(1).await;
        control.gpio_set(0, false).await;
        Timer::after_secs(1).await;

        Timer::after(Duration::from_millis(100)).await;
    }
}

 

async fn wait_for_config(stack: Stack<'static>) -> embassy_net::StaticConfigV4 
{
    loop 
    {
        if let Some(config) = stack.config_v4()
        {
            return config.clone();
        }
        Timer::after_secs(1).await;
        info!("wait for config");
        // yield_now().await;
    }
}