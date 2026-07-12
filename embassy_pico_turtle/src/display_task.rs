use embassy_futures::select; 
use core::fmt::{Write};
use defmt::{self};
use embassy_rp_st7789::font::{Font, ROMFont};
use embassy_rp_st7789::{colors, fonts};
use embassy_rp_st7789::st7789::{NoPin, ST7789Display};
use embassy_sync::pubsub::{ WaitResult};
use embedded_graphics::framebuffer::{Framebuffer, buffer_size};
use embedded_graphics::image::ImageDrawable;
use embedded_graphics::pixelcolor::Rgb565;
use embedded_graphics::pixelcolor::raw::BigEndian;
use heapless::{String};
use embassy_futures::{select::Either};
use embassy_rp::gpio::{Output};
use embassy_rp::peripherals::{SPI0};
use embassy_time::{Timer};
use tinygif::{FrameIterator, Gif};
use crate::channels::{DisplayCommandSignal,SensorSubscriber, WifiStatusSub};
use crate::types::{DisplayCommand, DisplayMode, SensorData, DisplayState, WifiStatus};
use {defmt_rtt as _, panic_probe as _};

  

pub type MyST7789Display<'a> = ST7789Display<'a, NoPin, Output<'a>, Output<'a> ,SPI0>;


pub const DISPLAY_WIDTH:  usize = 240;
pub const DISPLAY_HEIGHT: usize = 240;

const FB_WIDTH:  usize = 240;
const FB_HEIGHT: usize = 180;
 

const FONT_DEFAULT: &ROMFont = &fonts::VGA2_BOLD_16X32;
const FONT_MEDIUM: &ROMFont  = &fonts::VGA1_16X16;
const FONT_SMALL: &ROMFont   = &fonts::VGA1_8X16;
const SENSOR_COLOR: u16      = colors::YELLOW;
const STATUS_COLOR: u16      = colors::GREEN; 
pub const BG_COLOR: u16      = colors::BLACK; 
const LOG_STATUS_COLOR:  u16 = colors::CYAN;
//
const OK_COLOR:  u16         = STATUS_COLOR;
const ERR_COLOR:  u16        = colors::RED;
const WARN_COLOR:  u16       = colors::YELLOW;
const LOG_FONT: &ROMFont     = &fonts::VGA2_8X16;
 
#[embassy_executor::task]
pub async fn display_task(mut display: MyST7789Display<'static>, gif: Gif<'static, Rgb565>, mut subscriber: SensorSubscriber, display_commands: &'static DisplayCommandSignal, mut wifi_status_sub: Option<WifiStatusSub>) 
{
    defmt::info!("DISPLAY_TASK: START");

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
    let mut current_mode = match display_commands.wait().await
    {
        DisplayCommand::Next(mode) => mode,
        _                          => DisplayMode::Gif(DisplayState::OnEnter),
    };

    // Init gif iterator:
    let mut frame_it = make_frame_it(current_mode);

    let mut latest_sensor_data: Option<SensorData> = None; 
    let mut latest_wifi_status: WifiStatus         = match wifi_status_sub
    {
        Some(_) =>  WifiStatus::Connected,
        None    =>  WifiStatus::Disconnected,
    }; 

    loop 
    {   
        match current_mode
        {
            DisplayMode::Sleeping => 
            {
                match display_commands.wait().await // Wait for button press, which will send new state
                {
                    DisplayCommand::WakeUp(new_mode) => 
                    {
                        current_mode = new_mode;
                        display.fill(BG_COLOR).await.expect("Could not fill display");
                        display.set_sleep_mode(false).await.expect("Could not wake up");
                        defmt::info!("Wake up!");
                        continue;
                    }
                    _ => {}
                }
            }

            DisplayMode::Gif(state) => 
            {
                match state
                {
                    DisplayState::OnEnter =>
                    {
                        frame_it     = make_frame_it(current_mode); // restart the gif animation by creating new iterator
                        current_mode = current_mode.play();

                    }
                    DisplayState::Play => 
                    {
                        match frame_it.next()
                        {
                            Some(frame) => 
                            {
                                frame.draw(&mut fb_gif).expect("Could not draw on framebuffer");
                                display.draw_color_buf_raw(fb_gif.data(), x, y, w, h).await.expect("Could draw framebuffer on display");
                                
                                if let Some(cmd) = display_commands.try_take()
                                {
                                    current_mode = handle_display_mode(cmd, &mut display).await
                                }
                            }
                            None => 
                            {
                                frame_it = make_frame_it(current_mode);
                                continue;
                            }
                        }
                    }
                }
            }

            DisplayMode::SensorText(state) => 
            {
                match state
                {
                    DisplayState::OnEnter =>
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

                        // update wifi status, if we chose the wifi option!
                        if let Some(sub) = wifi_status_sub.as_mut()
                        {
                            if let Some(wifi_status) = sub.try_next_message_pure()
                            {
                                latest_wifi_status = wifi_status;
                            }
                        }
                        // let  _ =  wifi_status_sub.as_ref().inspect(|sub|
                        // {
                        //     if let Some(wifi_status) = (*sub).try_next_message_pure()
                        //     {
                        //         latest_wifi_status = wifi_status;
                        //     }
                        // });
                        // if let Some(wifi_status) = wifi_status_sub.try_next_message_pure()
                        // {
                        //     latest_wifi_status = wifi_status;
                        // }
                    }
                    DisplayState::Play => 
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
                        
                        
    
                        #[cfg(feature = "wifi")]
                        {
                            let wifi_or_display_futur = select::select(wifi_status_sub.as_mut().expect("wifi status must be chosen").next_message_pure(), display_commands.wait());
                            match select::select(get_latest_msg(&mut subscriber), wifi_or_display_futur).await
                            {
                                Either::First(sensor_data)  =>
                                {
                                    defmt::info!("Display got {:?}", sensor_data);
                                    latest_sensor_data = Some(sensor_data);

                                },
                                Either::Second(wifi_or_display_cmd) => 
                                {
                                    match wifi_or_display_cmd
                                    {
                                        Either::First(wifi_cmd)     => {latest_wifi_status = wifi_cmd},
                                        Either::Second(display_cmd) => {current_mode       = handle_display_mode(display_cmd, &mut display).await},
                                    }
                                }
                            }
                        }
                        #[cfg(not(feature = "wifi"))] 
                        {
                            match select::select(get_latest_msg(&mut subscriber), display_commands.wait()).await
                            {
                                Either::First(sensor_data)  =>
                                {
                                    defmt::info!("Display got {:?}", sensor_data);
                                    latest_sensor_data = Some(sensor_data);

                                },
                                Either::Second(display_cmd) => 
                                {
                                    current_mode  = handle_display_mode(display_cmd, &mut display).await;
                                }
                            }
                        }
 

                       
                    }
                }
            }
        }
    }
}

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



pub async fn wifi_init_display(display: &mut MyST7789Display<'_>, wifi_status_display: &mut WifiStatusSub)  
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



pub async fn no_wifi_init_display(display: &mut MyST7789Display<'_>)  
{
    let pixel_spacing_y = 5_u16;
    let line      = |n: u16| -> u16 {pixel_spacing_y + n*(pixel_spacing_y + LOG_FONT.get_height() as u16)};

    display.draw_text(10, line(0), "Mode: No Wifi!",  LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
     
    display.draw_text(10, line(2), "Nothing to do :)!",  LOG_FONT, OK_COLOR, BG_COLOR).await.expect("Could not draw text");
    display.draw_text(10, line(3), "                 ",  LOG_FONT, LOG_STATUS_COLOR, BG_COLOR).await.expect("Could not draw text");
}


pub async fn wait_for_ip_display(display: &mut MyST7789Display<'_>, stack: &embassy_net::Stack<'_>)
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
