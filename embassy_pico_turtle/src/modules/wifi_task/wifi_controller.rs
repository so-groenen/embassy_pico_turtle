use cyw43::JoinOptions;
use embassy_futures::select::Either;
use embassy_time::{Duration, Timer};

use crate::modules::wifi_config::WifiConfig;
use crate::modules::types::WifiStatus;
use crate::modules::channels::WifiStatusPub;

pub struct WifiController<'a>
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