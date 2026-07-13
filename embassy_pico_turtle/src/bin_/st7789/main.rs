#![no_main]
#![no_std]

 
use embassy_executor::Spawner;
use embassy_rp::gpio::{Level, Output};
use embassy_rp::peripherals::DMA_CH0;
use embassy_rp::spi::{self, Spi};
use embassy_rp::{bind_interrupts, clocks};
 
  
use embassy_rp_st7789::st7789::{NoPin, Rotation, ST7789Display};
use embassy_rp_st7789::{colors};


use embassy_time::{Duration, Ticker};
use tinygif::{ Gif};
use {defmt_rtt as _, panic_probe as _};
use embedded_graphics::pixelcolor::raw::BigEndian;
use embedded_graphics::image::ImageDrawable;
use embedded_graphics::framebuffer::{Framebuffer, buffer_size};
use embedded_graphics::pixelcolor::Rgb565;
 


bind_interrupts!(struct Irqs {
    DMA_IRQ_0 => embassy_rp::dma::InterruptHandler<DMA_CH0>;
}); 

const DISPLAY_WIDTH:  usize = 240;
const DISPLAY_HEIGHT: usize = 240;

const FB_WIDTH:  usize = 240;
const FB_HEIGHT: usize = 180;
const X: u16 = ((DISPLAY_WIDTH - FB_WIDTH)/2) as u16;
const Y: u16 = ((DISPLAY_HEIGHT - FB_HEIGHT)/2) as u16;

const BG_COLOR: u16          = colors::BLACK; 
 

#[embassy_executor::main]
async fn main(_spawner: Spawner) 
{
    let p = embassy_rp::init(Default::default());

    let mut config   = spi::Config::default();
    config.frequency = clocks::clk_sys_freq()/6; //155/4 MHz  
    config.polarity  = spi::Polarity::IdleHigh;
    config.phase     = spi::Phase::CaptureOnSecondTransition;
    

    let spi = Spi::new_txonly(p.SPI0, p.PIN_6, p.PIN_7, p.DMA_CH0, Irqs, config);
    // let spi = Spi::new_txonly(p.SPI0, p.PIN_2, p.PIN_3, p.DMA_CH0, Irqs, config);

    
    // let gif: Gif<Rgb565>   = tinygif::Gif::from_slice(include_bytes!("../../../assets/Ferris-240x240.gif")).unwrap();
    let gif: Gif<Rgb565>   = tinygif::Gif::from_slice(include_bytes!("../../../assets/blastoise_240x180.gif")).unwrap();

    //MOSI: Green
    //SCLK: Orange
    let reset_pin = NoPin::new();
    let dc_pin = Output::new(p.PIN_9, Level::High);//Violet
    let cs_pin = Output::new(p.PIN_5, Level::High);//White
    let bl_pin = Output::new(p.PIN_4, Level::High);//blue
    
  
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
    display.fill(BG_COLOR).await.unwrap();
 
    let mut fb_gif: Framebuffer<Rgb565,_,BigEndian,FB_WIDTH,FB_HEIGHT,{buffer_size::<Rgb565>(FB_WIDTH,FB_HEIGHT)}> = Framebuffer::new();
    let mut frame_it = gif.frames();
    let mut ticker = Ticker::every(Duration::from_millis(100));
    loop 
    {
        match frame_it.next()
        {
            Some(frame) => 
            {

                frame.draw(&mut fb_gif).expect("Could not draw on framebuffer");
                display.draw_color_buf_raw(fb_gif.data(), X, Y, FB_WIDTH as u16, FB_HEIGHT as u16).await.expect("Could draw framebuffer on display");
                // ticker.next().await;
            }
            None => {
                frame_it = gif.frames()
            
            }
        }
    }
     
}