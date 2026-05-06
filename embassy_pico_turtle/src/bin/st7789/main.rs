#![no_main]
#![no_std]
#![feature(int_roundings)]

use core::fmt::Write;
use defmt::{self, unwrap};
use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_rp::gpio::{self, Input, Level, Output};
use embassy_rp::spi::{self, Spi};
use embassy_rp::{bind_interrupts};
use embassy_rp::peripherals::{DMA_CH0,SPI0}; 
use embassy_sync::pubsub::{PubSubChannel,Subscriber,Publisher,WaitResult};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Instant, Duration, Timer};
use embassy_rp_st7789::st7789::{NoPin, Rotation, ST7789Display};
use embassy_rp_st7789::{colors, font::Font, fonts};

use heapless::String;

use tinygif::{FrameIterator, Gif};
use {defmt_rtt as _, panic_probe as _};
use embedded_graphics::pixelcolor::raw::BigEndian;
use embedded_graphics::image::ImageDrawable;
use embedded_graphics::framebuffer::{Framebuffer, buffer_size};
use embedded_graphics::pixelcolor::Rgb565;
use embassy_rp::clocks::RoscRng;

 

bind_interrupts!(struct Irqs {
    DMA_IRQ_0 => embassy_rp::dma::InterruptHandler<DMA_CH0>;
});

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

 
enum Command
{
    Next(DisplayMode),
    Sleep,
    WakeUp(DisplayMode)
}  

#[derive(Clone,defmt::Format)]
struct SensData
{
    uptime:  String<32>,
    onewire: f32,
    core: f32,
    ext_temp: f32,
    humidity: f32,
}



const MAX_SUB: usize     = 2;
const MAX_PUB: usize     = 1;
const MAX_CAP: usize     = 4;
const MAX_COMMAND: usize = 16;

const DISPLAY_SLEEP_TIME: Duration = Duration::from_secs(10);
const SENSOR_UPDATE_TIME: Duration = Duration::from_secs(5);

type SensorPubSubChannel = PubSubChannel<ThreadModeRawMutex, SensData, MAX_CAP, MAX_SUB,MAX_PUB>;
type SensorSubscriber    = Subscriber<'static,ThreadModeRawMutex, SensData, MAX_CAP, MAX_SUB,MAX_PUB>;
type SensorPublisher     = Publisher<'static,ThreadModeRawMutex, SensData, MAX_CAP, MAX_SUB,MAX_PUB>;
type CommandChannel      = Channel<ThreadModeRawMutex, Command, MAX_COMMAND>;
type MyST7789Display<'a> = ST7789Display<'a, NoPin, Output<'a>, Output<'a> ,SPI0>;

static COMMANDS:        CommandChannel = Channel::new();
static PUBSUB_CHANNEL:  SensorPubSubChannel = SensorPubSubChannel::new();


#[embassy_executor::task]
async fn mode_toggle(mut button: Input<'static>, commands: &'static CommandChannel)
{
    let first_mode  = DisplayMode::SensorText(State::OnEnter);
    let mut current = first_mode;
    commands.send(Command::Next(current)).await;

    loop
    {
        // Break the loop only when sleep mode
        loop
        {
            match select(Timer::after(DISPLAY_SLEEP_TIME), button.wait_for_falling_edge()).await
            {
                Either::First(_)  => 
                {
                    defmt::info!("Got to sleep");
                    commands.send(Command::Sleep).await;
                    break;
                }
                Either::Second(_) =>
                {
                    defmt::info!("Go Next");
                    current = current.next_active();
                    commands.send(Command::Next(current)).await;
                    Timer::after_millis(250).await;
                }
            }
        }

        // Wait for Wake Up push!!!
        button.wait_for_falling_edge().await;
        defmt::info!("Wake up!");
        commands.send(Command::WakeUp(first_mode)).await;
        Timer::after_millis(100).await;

    }
}   



#[embassy_executor::task]
async fn sensor_task(publisher: SensorPublisher)
{
    let mut rng       = RoscRng;
    let delta_onewire = 30_f32;
    let delta_humid   = 10_f32;
    let delta_core    = 2_f32;
    let delta_ext     = 5_f32;
    let mut rands     = [0_f32; 4];
    let start = Instant::now();
    loop 
    {
        for r in rands.iter_mut()
        {
            *r = rng.next_u32() as f32 / u32::MAX as f32;
        }
 
        let uptime     = Instant::now();
        let uptime     = uptime.duration_since(start);
        let uptime_sec = uptime.as_secs();
        let sec        = uptime_sec.rem_euclid(60);
        let min        = uptime_sec.div_floor(60);
        let hour       = min.div_floor(60);


        let mut buff: String<32> = String::new();
        write!(buff, "{}h {}m {}s", hour, min, sec).expect("Could not write time in buff");

        let data     = SensData
        {
            uptime: buff,
            onewire:  20_f32 + delta_onewire*rands[0],
            core:     31_f32 + delta_core*rands[1],
            ext_temp: 25_f32 + delta_ext*rands[2],
            humidity: 50_f32 + delta_humid*rands[3],
        };

        defmt::info!("SENSOR: measuring {:?}", data);
        publisher.publish_immediate(data);
        Timer::after(SENSOR_UPDATE_TIME).await;
    }
}

#[embassy_executor::task]
async fn mqtt_task(mut subscriber: SensorSubscriber)
{
    loop 
    {
        let data = subscriber.next_message_pure().await;
        defmt::info!("MQTT: Sending {:?}", data);
    }
}


async fn get_latest_msg(subscriber: &mut SensorSubscriber) -> SensData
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

fn try_get_latest_msg(subscriber: &mut SensorSubscriber) -> Option<SensData>
{
    let mut msg: Option<SensData> = subscriber.try_next_message_pure();
    while let Some(newer_msg) = subscriber.try_next_message() 
    {
        msg = match newer_msg 
        {
            WaitResult::Message(m) => Some(m),
            WaitResult::Lagged(_)  => msg, // Keep the last valid msg if lagged
        };
    }
    msg
}


async fn handle_display_mode(cmd: Command, display: &mut MyST7789Display<'_>) -> DisplayMode
{
    match cmd 
    {
        Command::Sleep => 
        {
            display.set_sleep_mode(true).await.expect("Could not go to sleep");
            DisplayMode::Sleeping
        }
        Command::Next(mode) | Command::WakeUp(mode) => 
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



#[embassy_executor::task]
async fn display_taks(mut display: MyST7789Display<'static>, gif: Gif<'static, Rgb565>, mut subscriber: SensorSubscriber, commands: &'static CommandChannel) 
{


    // Setup gif data:
    let mut fb_gif: Framebuffer<Rgb565,_,BigEndian,FB_WIDTH,FB_HEIGHT,{buffer_size::<Rgb565>(FB_WIDTH,FB_HEIGHT)}> = Framebuffer::new();
    let h = gif.height();
    let w = gif.width();
    let x = (DISPLAY_WIDTH as u16 - gif.width())   / 2;
    let y = (DISPLAY_HEIGHT as u16 - gif.height()) / 2;
    let make_frame_it = |_mode: DisplayMode| -> FrameIterator<'_,Rgb565> {gif.frames()};

    
    // Setup text data;
    let font            = fonts::VGA2_BOLD_16X32;
    let font_medium     = fonts::VGA1_16X16;
    let font_small      = fonts::VGA1_8X16;

    let pixel_spacing_y = 10_u16;
    let get_text_y      = |n: u16| -> u16 {pixel_spacing_y + n*(pixel_spacing_y + font.get_height() as u16)};

    let mut buff_probe: String<64> = String::new();
    let mut buff_ext: String<64>   = String::new();
    let mut buff_hmdty: String<64> = String::new();
    let mut buff_core: String<64>  = String::new();
    let mut buff_uptime: String<64> = String::new();

    // convinience references:
    let subscriber_ref = &mut subscriber;
    let display_ref    = &mut display;


    // wait for the first command!
    let mut current_mode = match commands.receive().await
    {
        Command::Next(mode) => mode,
        _                   => DisplayMode::Gif(State::OnEnter),
    };

    // Init gif iterator:
    let mut frame_it = make_frame_it(current_mode);

    let mut latest_sensor_data: Option<SensData> = None; 
    loop 
    {   
        match current_mode
        {
            DisplayMode::Sleeping => 
            {
                match commands.receive().await
                {
                    Command::WakeUp(new_mode) => 
                    {
                        current_mode = new_mode;
                        display_ref.fill(colors::BLACK).await.expect("Could not fill display");
                        display_ref.set_sleep_mode(false).await.expect("Could not wake up");
                    }
                        _ => {defmt::warn!("Got command beside wakeup while sleeping, this should not happen.")}
                }
            }

            DisplayMode::Gif(state) => 
            {
                match state
                {
                    State::OnEnter =>
                    {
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
                                display_ref.draw_color_buf_raw(fb_gif.data(), x, y, w, h).await.expect("Could draw framebuffer on display");

                                match select(Timer::after_millis(10), commands.receive()).await
                                {
                                    Either::First(_)    => continue,
                                    Either::Second(cmd) => {current_mode = handle_display_mode(cmd, display_ref).await},
                                }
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
                    // Update (if any) on Enter
                    State::OnEnter =>
                    {
                        defmt::info!("** ON ENTER");
                        display_ref.draw_text(10, get_text_y(0), "Ext. sensors:",    &font, colors::RED, colors::BLACK).await.expect("Could not draw text");
                        display_ref.draw_text(10, get_text_y(1), "Awaiting data...", &font_medium, colors::CYAN, colors::BLACK).await.expect("Could not draw text");
                        if let Some(data) = try_get_latest_msg(subscriber_ref)
                        {
                            latest_sensor_data = Some(data)
                        }
                        
                        current_mode = current_mode.play();
                    }

                    // First display what we got OnEnter, then we wait & update
                    State::Play => 
                    {
                        if let Some(sensor_data) = &latest_sensor_data
                        {
                            buff_probe.clear();
                            buff_ext.clear();
                            buff_hmdty.clear();
                            buff_core.clear();
                            buff_uptime.clear();

                            write!(buff_probe, "Probe: {:.2}\u{00f8}C  ", sensor_data.onewire).expect("Could not write to string");
                            write!(buff_ext,   "Ext: {:.2}\u{00f8}C  ", sensor_data.ext_temp).expect("Could not write to string");
                            write!(buff_hmdty, "Hmdty: {:.2}%  ", sensor_data.humidity).expect("Could not write to string");
                            write!(buff_core, "Core: {:.2}\u{00f8}C  ", sensor_data.core).expect("Could not write to string");
                            write!(buff_uptime, "Up: {}", sensor_data.uptime).expect("Could not write to string");

                            // display_ref.draw_text(10, get_text_y(0), "Ext. sensors:", &font, colors::RED, colors::BLACK).await.expect("Could not draw text");
                            display_ref.draw_text(10, get_text_y(1), &buff_probe[..], &font, colors::YELLOW, colors::BLACK).await.expect("Could not draw text");
                            display_ref.draw_text(10, get_text_y(2), &buff_ext[..],   &font, colors::YELLOW, colors::BLACK).await.expect("Could not draw text");
                            display_ref.draw_text(10, get_text_y(3), &buff_hmdty[..], &font, colors::YELLOW, colors::BLACK).await.expect("Could not draw text");
                            display_ref.draw_text(10, get_text_y(4), &buff_core[..], &font_small, colors::GREEN, colors::BLACK).await.expect("Could not draw text");
                            display_ref.draw_text(10, get_text_y(4) + font_small.get_height() as u16, &buff_uptime[..], &font_small, colors::GREEN, colors::BLACK).await.expect("Could not draw text");
                        }


                        match select(get_latest_msg(subscriber_ref), commands.receive()).await
                        {
                            Either::First(new_sensor_data)  =>
                            {
                                defmt::info!("Display got {:?}", new_sensor_data);
                                latest_sensor_data = Some(new_sensor_data);
                                // buff_probe.clear();
                                // buff_ext.clear();
                                // buff_hmdty.clear();
                                // buff_core.clear();
                                // buff_uptime.clear();

                                // write!(buff_probe, "Probe: {:.2}\u{00f8}C  ", sensor_data.onewire).expect("Could not write to string");
                                // write!(buff_ext,   "Ext: {:.2}\u{00f8}C  ", sensor_data.ext_temp).expect("Could not write to string");
                                // write!(buff_hmdty, "Hmdty: {:.2}%  ", sensor_data.humidity).expect("Could not write to string");
                                // write!(buff_core, "Core: {:.2}\u{00f8}C  ", sensor_data.core).expect("Could not write to string");
                                // write!(buff_uptime, "Up: {}", sensor_data.uptime).expect("Could not write to string");

                                // // display_ref.draw_text(10, get_text_y(0), "Ext. sensors:", &font, colors::RED, colors::BLACK).await.expect("Could not draw text");
                                // display_ref.draw_text(10, get_text_y(1), &buff_probe[..], &font, colors::YELLOW, colors::BLACK).await.expect("Could not draw text");
                                // display_ref.draw_text(10, get_text_y(2), &buff_ext[..],   &font, colors::YELLOW, colors::BLACK).await.expect("Could not draw text");
                                // display_ref.draw_text(10, get_text_y(3), &buff_hmdty[..], &font, colors::YELLOW, colors::BLACK).await.expect("Could not draw text");
                                // display_ref.draw_text(10, get_text_y(4), &buff_core[..], &font_small, colors::GREEN, colors::BLACK).await.expect("Could not draw text");
                                // display_ref.draw_text(10, get_text_y(4) + font_small.get_height() as u16, &buff_uptime[..], &font_small, colors::GREEN, colors::BLACK).await.expect("Could not draw text");
                            },
                            Either::Second(cmd) => {current_mode = handle_display_mode(cmd, display_ref).await},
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
    let p = embassy_rp::init(Default::default());

    let mut config   = spi::Config::default();
    config.frequency = 30_000_000;//Hz 
    config.polarity  = spi::Polarity::IdleHigh;
    config.phase     = spi::Phase::CaptureOnSecondTransition;
    

    let spi = Spi::new_txonly(p.SPI0, p.PIN_6, p.PIN_7, p.DMA_CH0, Irqs, config);
 
    
    let turtle_gif: Gif<Rgb565>   = tinygif::Gif::from_slice(include_bytes!("../../../assets/Ferris-240x240.gif")).unwrap();
  
 
    let reset_pin = NoPin::new();
    let dc_pin = Output::new(p.PIN_9, Level::High);
    let cs_pin = Output::new(p.PIN_5, Level::High);
    let bl_pin = Output::new(p.PIN_4, Level::High);
    
    let button = Input::new(p.PIN_15, gpio::Pull::Up);
 
    let mut display = ST7789Display::new(
        reset_pin,
        dc_pin, 
        cs_pin, 
        bl_pin,
        spi, 
        DISPLAY_WIDTH as u16, 
        DISPLAY_HEIGHT as u16, 
        Rotation::Landscape).await.unwrap();

    display.set_backlight(true);
    display.fill(colors::BLACK).await.unwrap();
 
    let publisher          = PUBSUB_CHANNEL.publisher().expect("Could not create publisher");
    let mqtt_subscriber    = PUBSUB_CHANNEL.subscriber().expect("Could not create mqtt subscriber");
    let display_subscriber = PUBSUB_CHANNEL.subscriber().expect("Could not create display subscriber");

    spawner.spawn(unwrap!(mode_toggle(button, &COMMANDS)));
    spawner.spawn(unwrap!(sensor_task(publisher)));
    spawner.spawn(unwrap!(mqtt_task(mqtt_subscriber)));
    spawner.spawn(unwrap!(display_taks(display, turtle_gif, display_subscriber, &COMMANDS)));

    
    loop 
    {
        Timer::after_secs(300).await;
    }
     
}