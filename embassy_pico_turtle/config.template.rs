// inspired by https://github.com/ducktec/sen66-display/blob/main/config.template.rs
// Copy this file in the same root dir, rename it to "config.rs", replace the password/ssid, and put it in .gitignore ...
// It will be copy/pasted inside the wifi_config/mod.rs at compile time!

pub const WIFI_SSID: &str     = "ssid";
pub const WIFI_PASSWORD: &str = "password";