#![no_main]
#![no_std]

 
// use core::option;
use defmt::*;
use embassy_executor::Spawner;
// use embassy_futures::select::{self, Either, select4};
use embassy_rp::gpio::{self, Input, Level, Output};
use embassy_rp::spi::{self, Spi};
use embassy_rp::{bind_interrupts};
use embassy_rp::peripherals::DMA_CH0; 

use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::channel::{Channel};
// use embassy_sync::signal::Signal;
use embassy_time::Timer;

use embassy_rp_st7789::st7789::{NoPin, Rotation, ST7789Display};
 

use tinygif::Gif;
use {defmt_rtt as _, panic_probe as _};
use embedded_graphics::pixelcolor::raw::BigEndian;
use embedded_graphics::image::ImageDrawable;
use embedded_graphics::framebuffer::{Framebuffer, buffer_size};
use embedded_graphics::pixelcolor::Rgb565;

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

static CHANNEL:     Channel<ThreadModeRawMutex, GifState, 64> = Channel::new();
 
  
#[embassy_executor::task]
async fn gif_toggle(mut button: Input<'static>, button_signal: &'static Channel<ThreadModeRawMutex, GifState, 64>)
{
    let mut current = GifState::NarutoSmile;
    button_signal.send(current).await;
    
    loop
    {
        button.wait_for_falling_edge().await;
        info!("Pressed!");
        current = current.next();
        button_signal.send(current).await;
        Timer::after_millis(100).await;
    }
}   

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

    let mut display = ST7789Display::new(reset_pin, dc_pin, cs_pin, bl_pin, spi, 240, 240, Rotation::Landscape).await.unwrap();
    display.set_backlight(true);
 
    display.fill(0).await.unwrap();
    display.set_rotation(Rotation::Landscape).await.unwrap();

 
    let h = smile_gif.height();
    let w = smile_gif.width();
 
    let mut fb_uzu: Framebuffer<Rgb565,_,BigEndian,220,170,{buffer_size::<Rgb565>(220, 170)}>   = Framebuffer::new();
    let mut fb_smile: Framebuffer<Rgb565,_,BigEndian,220,220,{buffer_size::<Rgb565>(220, 220)}> = Framebuffer::new();
    

    spawner.spawn(unwrap!(gif_toggle(button, &CHANNEL)));
     
    let mut current_gif = CHANNEL.receive().await;
    let mut frame_it    = match current_gif
    {
        GifState::NarutoSmile => smile_gif.frames(),
        GifState::Uzumaki     => uzumaki_gif.frames(),
    };
    
 
    loop 
    {   
        if let Ok(new_gif) = CHANNEL.try_receive()
        {
            current_gif = new_gif;
            info!("new state: {:?}", current_gif);
            display.fill(0).await.unwrap();
            frame_it    = match current_gif
            {
                GifState::NarutoSmile => smile_gif.frames(),
                GifState::Uzumaki     => uzumaki_gif.frames(),
            };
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
                        display.draw_color_buf_raw(fb_smile.data(), 0, 0, w, h).await.unwrap()
                    }
                    GifState::Uzumaki     => 
                    {
                        frame.draw(&mut fb_uzu).unwrap();
                        display.draw_color_buf_raw(fb_uzu.data(), 10, 35, 220, 170).await.unwrap()
                    }
                };
                // frame.draw(&mut fb).unwrap();
                // display.draw_color_buf_raw(fb.data(), 0, 0, 240, 240).await.unwrap();

                Timer::after_millis(75).await;
            },
            None        =>
            {
                frame_it =  match current_gif
                {
                    GifState::NarutoSmile => smile_gif.frames(),
                    GifState::Uzumaki     => uzumaki_gif.frames(),
                };
            }
        };
    }

}