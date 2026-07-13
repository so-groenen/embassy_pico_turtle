 
use embassy_time::Duration;
use heapless::{String, format};
use serde::{Deserialize, Serialize};
use defmt;

// This files contains:
// * Sensor data struct
// * Display enums: states (OnEnter/play), modes (Gif/Sensor/sleeping) and commands(WakeUp/Next/Sleep)
// * Wifi enums: status & commands



// Sensor data structs

#[derive(Serialize, Deserialize, Clone, defmt::Format)]
pub struct SensorData
{
    pub uptime:  String<32>,//h:m:s
    pub onewire: f32,       //°C
    pub core: f32,          //°C
    pub ext_temp: f32,      //°C
    pub humidity: f32,      //%
}
impl SensorData
{
    pub fn new(uptime: Duration, onewire_temp: f32, core_temp: f32, ext_temp: f32, humidity: f32)  -> Self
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

// Display states, modes & commands
#[derive(Clone, Copy, Debug, defmt::Format, PartialEq)]
pub enum DisplayState
{
    OnEnter,
    Play,
}

#[derive(Clone, Copy, Debug, defmt::Format, PartialEq)]
pub enum DisplayMode
{
    Gif(DisplayState),
    SensorText(DisplayState),
    Sleeping,
}

impl DisplayMode {
    pub fn next_active(self) -> Self 
    {
        match self
        {
            DisplayMode::Gif(x)        => DisplayMode::SensorText(x),   
            DisplayMode::SensorText(x) => DisplayMode::Gif(x),
            DisplayMode::Sleeping      => DisplayMode::SensorText(DisplayState::OnEnter)/*DisplayMode::Sleeping // !!!!*/

        }
    }
    pub fn play(self) -> Self 
    {
        match self
        {
            DisplayMode::Gif(_)        =>  DisplayMode::Gif(DisplayState::Play),
            DisplayMode::SensorText(_) =>  DisplayMode::SensorText(DisplayState::Play),
            DisplayMode::Sleeping      =>  DisplayMode::Sleeping, // !!!!
        }
    }
    
}

 
pub enum DisplayCommand
{
    Next(DisplayMode),
    Sleep,
    WakeUp(DisplayMode)
}  

// Wifi States & Commands

#[derive(Clone, Copy, defmt::Format, PartialEq, Debug)]
pub enum WifiStatus
{
    Connected,
    Disconnected,
    Connecting,
    Timeout,
    ConnectionFailure
}
 

#[derive(Clone, Copy, defmt::Format)]
pub enum WifiCommand
{
    Connect,
    Disconnect,
}