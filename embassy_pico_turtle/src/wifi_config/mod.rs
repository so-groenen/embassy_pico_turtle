
use defmt::Format;
use core::derive;
use core::clone::Clone;
use core::marker::Copy;
use core::option_env;

#[cfg(not(feature = "use-config-file"))]
const WIFI_SSID: &str = "example-ssid";
#[cfg(not(feature = "use-config-file"))]
const WIFI_PASSWORD: &str = "example-password";

#[cfg(feature = "use-config-file")]
include!(concat!(env!("CARGO_MANIFEST_DIR"), "/config.rs"));

#[derive(Clone, Copy, Format)]
pub struct WifiConfig 
{
    pub ssid: &'static str,
    pub password: &'static str,
}

impl WifiConfig {
    pub fn new() -> Self 
    {
        Self {
            ssid: WIFI_SSID,
            password: WIFI_PASSWORD,
        }
    }
}