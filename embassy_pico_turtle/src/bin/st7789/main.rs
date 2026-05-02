#![no_main]
#![no_std]

 use core::fmt::Write;
use defmt::{self, unwrap};
use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_rp::gpio::{self, Input, Level, Output};
use embassy_rp::spi::{self, Spi};
use embassy_rp::{bind_interrupts};
use embassy_rp::peripherals::DMA_CH0; 
use embassy_sync::pubsub::{PubSubChannel,Subscriber,Publisher,WaitResult};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Timer};
use embassy_rp_st7789::st7789::{NoPin, Rotation, ST7789Display};
use embassy_rp_st7789::fonts::VGA1_16X32;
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


#[derive(Clone, Copy, Debug, defmt::Format)]
enum DisplayMode {
    Gif,
    SensorText
}
impl DisplayMode {
    fn next(self) -> Self 
    {
        match self
        {
            DisplayMode::Gif => DisplayMode::SensorText,   
            DisplayMode::SensorText     => DisplayMode::Gif
        }
    }
}

 
enum Command
{
    Next(DisplayMode),
    Sleep,
    WakeUp(DisplayMode)
}  

#[derive(Clone,Copy,defmt::Format)]
struct SensData(f32);

const MAX_SUB: usize = 2;
const MAX_PUB: usize = 1;
const MAX_CAP: usize = 4;

type SensorPubSubChannel = PubSubChannel<ThreadModeRawMutex, SensData, MAX_CAP, MAX_SUB,MAX_PUB>;
type SensorSubscriber    = Subscriber<'static,ThreadModeRawMutex, SensData, MAX_CAP, MAX_SUB,MAX_PUB>;
type SensorPublisher     = Publisher<'static,ThreadModeRawMutex, SensData, MAX_CAP, MAX_SUB,MAX_PUB>;

static COMMANDS:        Channel<ThreadModeRawMutex, Command, 64> = Channel::new();
static PUBSUB_CHANNEL:  SensorPubSubChannel = SensorPubSubChannel::new();


#[embassy_executor::task]
async fn mode_toggle(mut button: Input<'static>, commands: &'static Channel<ThreadModeRawMutex, Command, 64>)
{
    let first_mode  = DisplayMode::SensorText;
    let mut current = first_mode;
    commands.send(Command::Next(current)).await;

    let sleep_after = Duration::from_secs(5);
    loop
    {
        // Break the loop only when sleep mode
        loop
        {
            match select(Timer::after(sleep_after), button.wait_for_falling_edge()).await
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
                    current = current.next();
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
    let mut rng   = RoscRng;
    let delta     = 10_f32;
    let start     = 20_f32;
    
    loop 
    {
        let new_temp = start + delta*(rng.next_u32() as f32 / u32::MAX as f32);
        let data     = SensData(new_temp);
        defmt::info!("SENSOR: measuring {:?}", data);
        publisher.publish_immediate(data);
        Timer::after_millis(2000).await;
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


// async fn handle_command_display(cmd: Command, st7789::)
// {
//     match cmd 
//     {
//         Command::Sleep => 
//         {
//             sleeping = true;
//             display.set_sleep_mode(true).await.expect("Could not go to sleep");
//         }
//         Command::Next(mode) | Command::WakeUp(mode) => 
//         {
//             current_mode = mode;
//             display.fill(0x0000).await.expect("Could not fill");
//         },
//     }
// }



const DISPLAY_WIDTH:  usize = 240;
const DISPLAY_HEIGHT: usize = 240;
const HELLO: &str           = "HELLO WORLD";
#[embassy_executor::main]
async fn main(spawner: Spawner) 
{
    let p = embassy_rp::init(Default::default());

    let mut config   = spi::Config::default();
    config.frequency = 62_000_000; 

    let spi = Spi::new_txonly(p.SPI0, p.PIN_18, p.PIN_19, p.DMA_CH0, Irqs, config);

    
    let smile_mode: Gif<Rgb565>   = tinygif::Gif::from_slice(include_bytes!("assets/naruto-smile.gif")).unwrap();
    let uzumaki_mode: Gif<Rgb565> = tinygif::Gif::from_slice(include_bytes!("assets/naruto-uzumaki-anime.gif")).unwrap();
 
    let reset_pin = NoPin::new();
    // let dc_pin = Output::new(p.PIN_9, Level::High);
    // let cs_pin = Output::new(p.PIN_5, Level::High);
    // let bl_pin = Output::new(p.PIN_4, Level::High);
    let dc_pin = Output::new(p.PIN_20, Level::High);
    let cs_pin = Output::new(p.PIN_17, Level::High);
    let bl_pin = Output::new(p.PIN_22, Level::High);
    
    let button = Input::new(p.PIN_6, gpio::Pull::Up);

    let mut display = ST7789Display::new(
        reset_pin,
        dc_pin, cs_pin, 
        bl_pin, spi, 
        DISPLAY_WIDTH as u16, 
        DISPLAY_HEIGHT as u16, 
        Rotation::Landscape).await.unwrap();

    display.set_backlight(true);
 
    display.fill(0x0000).await.unwrap();
    display.set_rotation(Rotation::Landscape).await.unwrap();

 
    let h = smile_mode.height();
    let w = smile_mode.width();
 
    let mut fb_uzu: Framebuffer<Rgb565,_,BigEndian,220,170,{buffer_size::<Rgb565>(220, 170)}>   = Framebuffer::new();
    let mut fb_gif: Framebuffer<Rgb565,_,BigEndian,220,220,{buffer_size::<Rgb565>(220, 220)}> = Framebuffer::new();
 
    let publisher              = PUBSUB_CHANNEL.publisher().expect("Could not create publisher");
    let mqtt_subscriber        = PUBSUB_CHANNEL.subscriber().expect("Could not create mqtt subscriber");
    let mut display_subscriber = PUBSUB_CHANNEL.subscriber().expect("Could not create display subscriber");

    spawner.spawn(unwrap!(mode_toggle(button, &COMMANDS)));
    spawner.spawn(unwrap!(sensor_task(publisher)));
    spawner.spawn(unwrap!(mqtt_task(mqtt_subscriber)));


    let mut current_mode = match COMMANDS.receive().await
    {
        Command::Next(mode) => mode,
        _                  => DisplayMode::Gif,
    };

    let make_new_frame_it = |mode: DisplayMode| -> FrameIterator<'_,Rgb565> {smile_mode.frames()};

    let mut frame_it = make_new_frame_it(current_mode);
    let mut sleeping = false;
    let font         = VGA1_16X32;

    let mut s: String<64> = String::new();

    let sub_ref = &mut display_subscriber;
    loop 
    {   
        if sleeping
        {
            match COMMANDS.receive().await
            {
                Command::WakeUp(new_mode) => 
                {
                    sleeping    = false;
                    current_mode = new_mode;
                    frame_it    = make_new_frame_it(current_mode);
                    display.fill(0x0000).await.expect("Could not fill");
                    display.set_sleep_mode(false).await.expect("Could not wake up");
                }
                _ => {}
            }
        }

        match current_mode
        {
            DisplayMode::Gif => 
            {
                match frame_it.next()
                {
                    Some(frame) => 
                    {
                        frame.draw(&mut fb_gif).unwrap();
                        display.draw_color_buf_raw(fb_gif.data(), 10, 10, w, h).await.unwrap();

                        match select(Timer::after_millis(60), COMMANDS.receive()).await
                        {
                            Either::First(_)    => continue,
                            Either::Second(cmd) =>
                            {
                                match cmd 
                                {
                                    Command::Sleep => 
                                    {
                                        sleeping = true;
                                        display.set_sleep_mode(true).await.expect("Could not go to sleep");
                                    }
                                    Command::Next(mode) | Command::WakeUp(mode) => 
                                    {
                                        current_mode = mode;
                                        display.fill(0x0000).await.expect("Could not fill");
                                    },
                                }
                            } 
                        }
                    }
                    None =>
                    {
                        frame_it = make_new_frame_it(current_mode);
                    }
                }
            }

            DisplayMode::SensorText => 
            {
                match select(get_latest_msg(sub_ref), COMMANDS.receive()).await
                {
                    Either::First(mut sensor_data)  =>
                    {
                        s.clear();
                        write!(s, "temp: {:.3}ÑC  ", sensor_data.0).expect("Could not write to string");
                        defmt::info!("Display got {:?}", sensor_data);
                        display.draw_text(10,10, &s[..], &font, 0xFFFF, 0x0000).await;
                    },
                    Either::Second(cmd) => 
                    {
                        match cmd 
                        {
                            Command::Sleep => 
                            {
                                sleeping = true;
                                display.set_sleep_mode(true).await.expect("Could not go to sleep")
                            }
                            Command::Next(mode) | Command::WakeUp(mode) => 
                            {
                                current_mode = mode;
                                frame_it     = make_new_frame_it(current_mode);
                                display.fill(0x0000).await.expect("Could not fill");
                            },
                        }
                    }
                    
                }
            }
        }
    }

}