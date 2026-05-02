#![no_main]
#![no_std]

 
use defmt::*;
use embassy_executor::Spawner;
use embassy_futures::select::{Either, select};
use embassy_rp::gpio::{self, Input, Level, Output};
use embassy_rp::spi::{self, Spi};
use embassy_rp::{bind_interrupts};
use embassy_rp::peripherals::DMA_CH0; 
use embassy_sync::pubsub::{PubSubChannel,Subscriber,Publisher};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::{Duration, Timer};
use embassy_rp_st7789::st7789::{NoPin, Rotation, ST7789Display};
 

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


#[derive(Clone, Copy, Debug, Format)]
enum GifState {
    NarutoSmile,
    Uzumaki
}
impl GifState {
    fn next(self) -> Self 
    {
        match self
        {
            GifState::NarutoSmile => GifState::Uzumaki,   
            GifState::Uzumaki     => GifState::NarutoSmile
        }
    }
}

 
enum Command
{
    Next(GifState),
    Sleep,
    WakeUp(GifState)
}  

#[derive(Clone,Copy,Format)]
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
async fn gif_toggle(mut button: Input<'static>, commands: &'static Channel<ThreadModeRawMutex, Command, 64>)
{
    let mut current = GifState::NarutoSmile;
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
                    info!("Got to sleep");
                    commands.send(Command::Sleep).await;
                    break;
                }
                Either::Second(_) =>
                {
                    info!("Go Next");
                    current = current.next();
                    commands.send(Command::Next(current)).await;
                    Timer::after_millis(100).await;
                }
            }
        }

        // Wait for Wake Up push!!!
        button.wait_for_falling_edge().await;
        info!("Wake up!");
        commands.send(Command::WakeUp(GifState::NarutoSmile)).await;
        Timer::after_millis(100).await;

    }
}   


#[embassy_executor::task]
async fn sensor_task(publisher: SensorPublisher)
{
    // let publisher = pubsub.publisher().expect("Could not create publisher");
    let mut rng   = RoscRng;
    let delta     = 10_f32;
    let start     = 20_f32;
    
    loop 
    {
        let new_temp = start + delta*(rng.next_u32() as f32 / u32::MAX as f32);
        let data     = SensData(new_temp);
        info!("SENSOR: measuring {:?}", data);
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
        info!("MQTT: Sending {:?}", data);
    }
}

const DISPLAY_WIDTH:  usize = 240;
const DISPLAY_HEIGHT: usize = 240;

#[embassy_executor::main]
async fn main(spawner: Spawner) 
{
    let p = embassy_rp::init(Default::default());

    let mut config   = spi::Config::default();
    config.frequency = 62_000_000; 

    let spi = Spi::new_txonly(p.SPI0, p.PIN_18, p.PIN_19, p.DMA_CH0, Irqs, config);

    
    let smile_gif: Gif<Rgb565>   = tinygif::Gif::from_slice(include_bytes!("assets/naruto-smile.gif")).unwrap();
    let uzumaki_gif: Gif<Rgb565> = tinygif::Gif::from_slice(include_bytes!("assets/naruto-uzumaki-anime.gif")).unwrap();
 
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

 
    let h = smile_gif.height();
    let w = smile_gif.width();
 
    let mut fb_uzu: Framebuffer<Rgb565,_,BigEndian,220,170,{buffer_size::<Rgb565>(220, 170)}>   = Framebuffer::new();
    let mut fb_smile: Framebuffer<Rgb565,_,BigEndian,220,220,{buffer_size::<Rgb565>(220, 220)}> = Framebuffer::new();
 
    let publisher  = PUBSUB_CHANNEL.publisher().expect("Could not create publisher");
    let subscriber = PUBSUB_CHANNEL.subscriber().expect("Could not create subscriber");
    
    spawner.spawn(unwrap!(gif_toggle(button, &COMMANDS)));
    spawner.spawn(unwrap!(sensor_task(publisher)));
    spawner.spawn(unwrap!(mqtt_task(subscriber)));


    let mut current_gif = match COMMANDS.receive().await
    {
        Command::Next(gif) => gif,
        _                  => GifState::NarutoSmile,
    };

    let make_new_frame_it = |gif: GifState| -> FrameIterator<'_, Rgb565>
    {
        match gif
        {
            GifState::NarutoSmile => smile_gif.frames(),
            GifState::Uzumaki     => uzumaki_gif.frames(),
        }
    };
    let mut frame_it = make_new_frame_it(current_gif);
    let mut sleeping = false;
    loop 
    {   
        if sleeping
        {
            match COMMANDS.receive().await
            {
                Command::WakeUp(new_gif) => 
                {
                    sleeping    = false;
                    current_gif = new_gif;
                    frame_it    = make_new_frame_it(current_gif);
                    display.fill(0x0000).await.expect("Could not fill");
                    display.set_sleep_mode(false).await.expect("Could not wake up");
                }
                _ => {}
            }
        }
        match frame_it.next()
        {
            Some(frame) =>
            {
                match current_gif
                {
                    GifState::NarutoSmile => 
                    {
                        frame.draw(&mut fb_smile).unwrap();
                        display.draw_color_buf_raw(fb_smile.data(), 10, 10, w, h).await.unwrap()
                    }
                    GifState::Uzumaki     => 
                    {
                        frame.draw(&mut fb_uzu).unwrap();
                        display.draw_color_buf_raw(fb_uzu.data(), 10, 35, 220, 170).await.unwrap()
                    }
                };
            },
            None =>
            {
                frame_it =  make_new_frame_it(current_gif);
            }
        };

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
                        display.set_sleep_mode(true).await.expect("Could not go to sleep")
                    }
                    Command::Next(gif) | Command::WakeUp(gif) => 
                    {
                        current_gif = gif;
                        frame_it    = make_new_frame_it(current_gif);
                        display.fill(0x0000).await.expect("Could not fill");
                    },
                    // Command::WakeUp(_)    => {},
                }
            } 
        }

    }

}