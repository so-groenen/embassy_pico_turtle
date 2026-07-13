//! This example shows how you can use PIO to read one or more `DS18B20`
//! one-wire temperature sensors using parasite power.
//! It applies a strong pullup during conversion, see "Powering the DS18B20" in the datasheet.
//! For externally powered sensors, use the pio_onewire.rs example.

#![no_std]
#![no_main]
use defmt::*;
use embassy_executor::Spawner;
use embassy_rp::gpio::Output;
use embassy_rp::spi::{self, Async, Spi};
use embassy_rp::{Peri, bind_interrupts};
use embassy_rp::peripherals::{PIN_3, PIO0};
use embassy_rp::pio::{Common, Instance, InterruptHandler, Pio, StateMachine};
use embassy_rp::pio_programs::onewire::{PioOneWire, PioOneWireProgram, PioOneWireSearch};
use embassy_sync::blocking_mutex::raw::ThreadModeRawMutex;
use embassy_sync::mutex::Mutex;

use embassy_time::{Delay, Duration, Timer};
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
});
 
struct OneWire<'a, PIO> where PIO: Instance
{
    onewire: PioOneWire<'a, PIO, 0>,
    device: Option<u64>,
    device_addr: Option<[u8; 8]>,
}


#[derive(Debug, PartialEq, Eq)]
#[derive(defmt::Format)]
enum OneWireError
{
    NoDevice,
    InvalidAdress(u64),
    ReadFail([u8; 9])
}

impl<'a, PIO: Instance> OneWire<'a, PIO>
{
    fn new(gpio: Peri<'a, PIN_3>, pio_handle: &mut Common<'a, PIO>, sm: StateMachine<'a, PIO,0>) -> Self
    {
        let prg     = PioOneWireProgram::new(pio_handle);
        let onewire = PioOneWire::new(pio_handle, sm, gpio, &prg);

        Self { onewire, device: None, device_addr: None }
    }
    fn reset(&mut self)
    {
        self.device      = None;
        self.device_addr = None;
    }
    #[inline(always)]
    fn set_device_addr(&mut self)
    {
        self.device_addr = Some(self.device.map(|v| v.to_le_bytes())
                                                .unwrap_or_default());
    }
    async fn scan(&mut self) -> Result<u64, OneWireError>
    {
        self.reset();
        let mut search = PioOneWireSearch::new();
        // if !search.is_finished() 
        // {
        if let Some(address) = search.next(&mut self.onewire).await 
        {
            if crc8(&address.to_le_bytes()) == 0 
            {
                let _ = self.device.insert(address);
                self.set_device_addr();
                return self.device.ok_or(OneWireError::NoDevice);
            }
            else 
            {
                return Err(OneWireError::InvalidAdress(address));
            }
        }
        // }
        self.device.ok_or(OneWireError::NoDevice)
    }
    async fn read_temp(&mut self) -> Result<f32, OneWireError>
    {
        match self.device_addr
        {
            Some(device_addr) => 
            {
                self.onewire.reset().await;
                self.onewire.write_bytes(&[0x55]).await; // Match rom
                self.onewire.write_bytes(&device_addr).await;
                // 750 ms delay required for default 12-bit resolution.
                self.onewire.write_bytes_pullup(&[0x44], Duration::from_millis(750)).await;

                self.onewire.reset().await;
                self.onewire.write_bytes(&[0x55]).await; // Match rom
                self.onewire.write_bytes(&device_addr).await;
                self.onewire.write_bytes(&[0xBE]).await; // Read scratchpad

                let mut data = [0; 9];
                self.onewire.read_bytes(&mut data).await;
                if crc8(&data) == 0 
                {
                    let temp = ((data[1] as i16) << 8 | data[0] as i16) as f32 / 16.;
                    Ok(temp)
                }
                else
                {
                    Err(OneWireError::ReadFail(data))
                }
            }
            None => Err(OneWireError::NoDevice)
        }
    }
}

type OneWireDataGpio = Peri<'static, PIN_3>;

#[embassy_executor::task]
async fn scan_and_measure_temp(gpio: OneWireDataGpio, mut pio: Pio<'static, PIO0>)
{
    let mut onewire = OneWire::new(gpio, &mut pio.common, pio.sm0);

    match onewire.scan().await
    {
        Ok(address) => info!("Found at addr: {:02x}", address),
        Err(e)      => 
        {
            warn!("Error: {:?}", e);
            return;
        } 
    }


    loop
    {
        match onewire.read_temp().await
        {
            Ok(temp_celsius) => info!("Got: {:?} °C", temp_celsius),
            Err(e)           => warn!("Could not read temp: {:?}", e)
        }        

        if let Err(e) = onewire.scan().await
        {
            error!("Probe disconnected, aborting: {:?}", e);
            return;
        }
    }
}

type OneWireMutex<PIO> = Mutex<ThreadModeRawMutex, Option<OneWire<'static, PIO>>>;
static ONEWIRE: OneWireMutex<PIO0>   = Mutex::new(None);



#[embassy_executor::task]
async fn check_activity(onewire: &'static OneWireMutex<PIO0>, delay_s: u64)
{
    loop
    {
        {
            let mut onewire_unlocked = onewire.lock().await;
            if let Some(onewire) = onewire_unlocked.as_mut()
            {
                match onewire.scan().await
                {
                    Err(e) => error!("Probe disconnected: {:?}", e),
                    Ok(_)  => info!("Check: OK")
                }
            }
        }   // unlocked!
        Timer::after_secs(delay_s).await
    }
}

#[embassy_executor::task]
async fn measure_continuously(onewire: &'static OneWireMutex<PIO0>, delay_s: u64)
{
    loop
    {
        {
            let mut onewire_unlocked = onewire.lock().await;
            if let Some(onewire)     = onewire_unlocked.as_mut()
            {
                match onewire.read_temp().await
                {
                    Ok(temp_celsius) => info!("Got: {:?} °C", temp_celsius),
                    Err(e)           => warn!("Could not read temp: {:?}", e)
                }        
            }
        }   // unlocked!

        Timer::after_secs(delay_s).await
    }
}

 


const MONITOR_ASYNC: bool = true;
#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    info!("Measuring & checking for disconnect");

    let mut pio     = Pio::new(p.PIO0, Irqs);
    
    if MONITOR_ASYNC
    {
        let mut onewire = OneWire::new(p.PIN_3, &mut pio.common, pio.sm0);
        if let Err(e) = onewire.scan().await
        {
            error!("Probe disconnected: {:?}", e);
        }

        {
            *(ONEWIRE.lock().await) = Some(onewire);
        }
        spawner.spawn(unwrap!(measure_continuously(&ONEWIRE, 1)));
        spawner.spawn(unwrap!(check_activity(&ONEWIRE, 5)));    
    }
    else
    {
        spawner.spawn(unwrap!(scan_and_measure_temp(p.PIN_3, pio)));
    }

    loop
    {
        Timer::after(Duration::from_secs(1)).await;
    }
}

fn crc8(data: &[u8]) -> u8 {
    let mut crc = 0;
    for b in data {
        let mut data_byte = *b;
        for _ in 0..8 {
            let temp = (crc ^ data_byte) & 0x01;
            crc >>= 1;
            if temp != 0 {
                crc ^= 0x8C;
            }
            data_byte >>= 1;
        }
    }
    crc
}
