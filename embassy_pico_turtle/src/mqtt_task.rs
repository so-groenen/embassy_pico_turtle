use core::net::{Ipv4Addr, SocketAddr};

use embassy_futures::select::Either;
use embassy_net::{IpAddress, IpEndpoint, Ipv4Address, tcp::{self, client::{TcpClient, TcpClientState, TcpConnection}}};
use embassy_time::{Duration, Timer};
use embedded_io_async::ErrorKind;
use embedded_nal_async::TcpConnect;
use rust_mqtt::{Bytes, buffer::BumpBuffer, client::{Client, MqttError, event::Event, options::{ConnectOptions, PublicationOptions, SubscriptionOptions, TopicReference}}, config::SessionExpiryInterval, types::{MqttBinary, MqttString, TopicName}};
use static_cell::StaticCell;

use crate::{channels::{SensorSubscriber, WifiCommandSignal, WifiStatusSub}, types::{WifiCommand, WifiStatus}};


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

// MQTT

const TOPIC_SENSORS: &str = "api/sensors";
const TOPIC_QUERIES: &str = "api/queries";
 
const CLIENT_NUM: usize = 1;
const BUFFER_RX: usize  = 512;
const BUFFER_TX: usize  = 512;
type MqttTcpConn<'a>    = TcpConnection<'a,CLIENT_NUM,BUFFER_RX,BUFFER_TX>;

const HOST_IP: IpAddress = IpAddress::Ipv4(Ipv4Address::new(192,168,178,52));
const HOST_PORT: u16     = 1883;






#[embassy_executor::task]
pub async fn mqtt_task(stack: embassy_net::Stack<'static>, mut subscriber: SensorSubscriber, mut wifi_status: WifiStatusSub, wifi_commands: &'static WifiCommandSignal)
{
    let client_state: TcpClientState<CLIENT_NUM, BUFFER_RX,BUFFER_TX> = TcpClientState::new();
 
    let tcp_client                 = TcpClient::new(stack, &client_state);
    let remote_endpoint:SocketAddr = IpEndpoint::new(HOST_IP,HOST_PORT).into();
 
    static SENSOR_DATA_BUFF: StaticCell<[u8;128]> = StaticCell::new();
    let sensor_buffer = SENSOR_DATA_BUFF.init([0_u8;128]);
    
    stack.wait_config_up().await;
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
                    wifi_commands.signal(WifiCommand::Disconnect);
                    Timer::after_millis(500).await;
                    wifi_commands.signal(WifiCommand::Connect);
                    while wifi_status.next_message_pure().await != WifiStatus::Connected
                    {
                    }

                    stack.wait_link_up().await;
                    stack.wait_config_up().await;
                    defmt::info!("MQTT_TASK: TCP/IP reconnection success!");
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
}