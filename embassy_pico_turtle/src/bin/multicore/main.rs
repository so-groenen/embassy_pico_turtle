//! This example shows how to send messages between the two cores in the RP235x chip.
//!
//! The LED on the RP Pico W board is connected differently. See wifi_blinky.rs.

#![no_std]
#![no_main]

use defmt::*;
use embassy_executor::Executor;
use embassy_rp::adc::{self, Adc, InterruptHandler};
use embassy_rp::bind_interrupts;
use embassy_rp::gpio::{Level, Output};
use embassy_rp::multicore::{Stack, spawn_core1};
use embassy_sync::blocking_mutex::raw::CriticalSectionRawMutex;
use embassy_sync::channel::Channel;
use embassy_time::Timer;
use static_cell::StaticCell;
use {defmt_rtt as _, panic_probe as _};

static mut CORE1_STACK: Stack<4096> = Stack::new();
static EXECUTOR0: StaticCell<Executor> = StaticCell::new();
static EXECUTOR1: StaticCell<Executor> = StaticCell::new();
static CHANNEL: Channel<CriticalSectionRawMutex, LedState, 1> = Channel::new();
 
enum LedState {
    On,
    Off,
}

bind_interrupts!(struct Irqs {
    ADC_IRQ_FIFO => InterruptHandler;
});

#[cortex_m_rt::entry]
fn main() -> ! {
    let p = embassy_rp::init(Default::default());
    let led = Output::new(p.PIN_5, Level::Low);
    let adc = Adc::new(p.ADC, Irqs, adc::Config::default());
    let ts = adc::Channel::new_temp_sensor(p.ADC_TEMP_SENSOR);



    spawn_core1(
        p.CORE1,
        unsafe { &mut *core::ptr::addr_of_mut!(CORE1_STACK) },
        move || 
        {
            let executor1 = EXECUTOR1.init(Executor::new());
            executor1.run(|spawner| 
            {
                spawner.spawn(unwrap!(core1_task(led)));
                spawner.spawn(unwrap!(temp_task(1, adc, ts)));
            });
        },
    );

    let executor0 = EXECUTOR0.init(Executor::new());
    executor0.run(|spawner|
    {
        spawner.spawn(unwrap!(core0_task()));
        // spawner.spawn(unwrap!(temp_task(0, adc, ts)));
    });

}

#[embassy_executor::task]
async fn core0_task() 
{
    info!("Hello from core 0");
    loop {
        CHANNEL.send(LedState::On).await;
        Timer::after_millis(100).await;
        CHANNEL.send(LedState::Off).await;
        Timer::after_millis(400).await;

    }
}

#[embassy_executor::task]
async fn temp_task(core: u8, mut adc: Adc<'static, adc::Async>, mut ts: adc::Channel<'static>) 
{
    info!("Temp from core {}", core);
    loop 
    {
        Timer::after_secs(1).await;
        let temp = adc.read(&mut ts).await.unwrap();
        info!("temp: {}C", convert_to_celsius(temp));
    }
}

#[embassy_executor::task]
async fn core1_task(mut led: Output<'static>)
{
    info!("Hello from core 1");
    loop 
    {
        match CHANNEL.receive().await 
        {
            LedState::On => led.set_high(),
            LedState::Off => led.set_low(),
        }

    }
}


fn convert_to_celsius(raw_temp: u16) -> f32 {
    // According to chapter 12.4.6 Temperature Sensor in RP235x datasheet
    let temp = 27.0 - (raw_temp as f32 * 3.3 / 4096.0 - 0.706) / 0.001721;
    let sign = if temp < 0.0 { -1.0 } else { 1.0 };
    let rounded_temp_x10: i16 = ((temp * 10.0) + 0.5 * sign) as i16;
    (rounded_temp_x10 as f32) / 10.0
}