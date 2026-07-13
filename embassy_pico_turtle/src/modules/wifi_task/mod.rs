use embassy_time::Duration;
use crate::modules::{channels::WifiCommandSignal, types::WifiCommand};

pub mod wifi_controller; 
pub use wifi_controller::WifiController;

const WIFI_RECO_TIMEOUT: Duration = Duration::from_secs(5);
const WIFI_RETRY_AFTER:  Duration = Duration::from_secs(5);

  
#[embassy_executor::task]
pub async fn wifi_task(mut wifi_controller: WifiController<'static>, wifi_commands: &'static WifiCommandSignal)
{
    loop 
    {
        match wifi_commands.wait().await
        {
            WifiCommand::Connect    => wifi_controller.wifi_reconnect_cycle(WIFI_RECO_TIMEOUT, WIFI_RETRY_AFTER).await,
            WifiCommand::Disconnect => wifi_controller.disconnect().await,
        }
    }
}