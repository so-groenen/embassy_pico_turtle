//! This example shows how you can use PIO to read one or more `DS18B20`
//! one-wire temperature sensors using parasite power.
//! It applies a strong pullup during conversion, see "Powering the DS18B20" in the datasheet.
//! For externally powered sensors, use the pio_onewire.rs example.

#![no_std]
#![no_main]
use defmt::*;
use embassy_executor::Spawner;
use embassy_rp::{Peri, PeripheralType, bind_interrupts};
use embassy_rp::peripherals::{PIN_3, PIO0};
use embassy_rp::pio::{Common, Instance, InterruptHandler, Pio, PioPin, StateMachine};
use embassy_rp::pio_programs::onewire::{PioOneWire, PioOneWireProgram, PioOneWireSearch};
use embassy_time::{Duration, Timer};
use heapless::Vec;
use {defmt_rtt as _, panic_probe as _};

bind_interrupts!(struct Irqs {
    PIO0_IRQ_0 => InterruptHandler<PIO0>;
});

// struct OneWireThingy<'a, PIO> where PIO: Instance
// {
//     device: Option<u64>,
//     onewire: PioOneWire<'a, PIO,0>
// }

// impl<PIO> OneWireThingy<'_,PIO0> where PIO0: Instance
// {
//     fn new(pio: Pio<'_, PIO0>, gpio: Peri<'static, PIN_3> ) -> Self 
//     {
//         let prg = PioOneWireProgram::new(&mut pio.common);
//         let mut onewire = PioOneWire::new(&mut pio.common, pio.sm0, gpio, &prg);
//         Self { device: None, onewire }
//     }
//     fn scan(&mut self)
//     {
//         let mut search = PioOneWireSearch::new();
//         if !search.is_finished() 
//         {
//             if let Some(address) = search.next(&mut onewire).await 
//             {
//                 if crc8(&address.to_le_bytes()) == 0 {
//                     info!("Found address: {:x}", address);
//                     let _ = device.insert(address);
//                 } else {
//                     warn!("Found invalid address: {:x}", address);
//                 }
//             }
//         }
//     }
// }

struct OneWire<'a, PIO> where PIO: Instance
{
    onewire: PioOneWire<'a, PIO, 0>,
    device: Option<u64>,
    device_addr: Option<[u8; 8]>,
}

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
    #[inline(always)]
    fn set_device_addr(&mut self)
    {
        self.device_addr = Some(self.device.map(|v| v.to_le_bytes())
                                                .unwrap_or_default());
    }
    async fn scan(&mut self) -> Result<u64, OneWireError>
    {
        let mut search = PioOneWireSearch::new();
        if !search.is_finished() 
        {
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
        }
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

#[embassy_executor::task]
async fn measure_temp(gpio: Peri<'static, PIN_3>, mut pio: Pio<'static, PIO0>)
{
    // let mut pio = Pio::new(p.PIO0, Irqs);

    let mut krkr = OneWire::new(gpio, &mut pio.common, pio.sm0);

    match krkr.scan().await
    {
        Ok(address) => info!("Found at addr: {:02x}", address),
        Err(e)      => info!("No device found") 
    }

    // let prg = PioOneWireProgram::new(&mut pio.common);
    // let mut onewire = PioOneWire::new(&mut pio.common, pio.sm0, gpio, &prg);

    // info!("Starting onewire search");

    // let mut device: Option<u64> = None;
    // let mut search = PioOneWireSearch::new();
    // // for _ in 0..10 
    // // {
    // if !search.is_finished() 
    // {
    //     if let Some(address) = search.next(&mut onewire).await 
    //     {
    //         if crc8(&address.to_le_bytes()) == 0 {
    //             info!("Found address: {:x}", address);
    //             let _ = device.insert(address);
    //         } else {
    //             warn!("Found invalid address: {:x}", address);
    //         }
    //     }
    // }
    // // }
    // match device
    // {
    //     Some(_) => info!("Search done, found devices"),
    //     None    => info!("No device found"),
        
    // };

    loop
    {
        if let Ok(temp_celsius) = krkr.read_temp().await
        {
            info!("Got: {:?}", temp_celsius)
        }
        // if device.is_some()
        // {
        //     let device_id_addr = device.map(|v| v.to_le_bytes())
        //                                 .unwrap_or_default();
            
        //     onewire.reset().await;
        //     onewire.write_bytes(&[0x55]).await; // Match rom
        //     onewire.write_bytes(&device_id_addr).await;
        //     // 750 ms delay required for default 12-bit resolution.
        //     onewire.write_bytes_pullup(&[0x44], Duration::from_millis(750)).await;

        //     onewire.reset().await;
        //     onewire.write_bytes(&[0x55]).await; // Match rom
        //     onewire.write_bytes(&device_id_addr).await;
        //     onewire.write_bytes(&[0xBE]).await; // Read scratchpad

        //     let mut data = [0; 9];
        //     onewire.read_bytes(&mut data).await;
        //     if crc8(&data) == 0 {
        //         let temp = ((data[1] as i16) << 8 | data[0] as i16) as f32 / 16.;
        //         info!("Read device {:x}: {} deg C", device, temp);
        //     } else {
        //         warn!("Reading device {:x} failed. {:02x}", device, data);
        //     }
        // }
 
    }
}

#[embassy_executor::main]
async fn main(spawner: Spawner) {
    let p = embassy_rp::init(Default::default());

    let pio = Pio::new(p.PIO0, Irqs);


    spawner.spawn(unwrap!(measure_temp(p.PIN_3, pio)));

    loop
    {
        Timer::after(Duration::from_secs(1)).await;
    }
    // let mut pio = Pio::new(p.PIO0, Irqs);

    // let prg = PioOneWireProgram::new(&mut pio.common);
    // let mut onewire = PioOneWire::new(&mut pio.common, pio.sm0, p.PIN_3, &prg);

    // info!("Starting onewire search");

    // let mut device: Option<u64> = None;
    // let mut search = PioOneWireSearch::new();
    // // for _ in 0..10 
    // // {
    // if !search.is_finished() 
    // {
    //     if let Some(address) = search.next(&mut onewire).await 
    //     {
    //         if crc8(&address.to_le_bytes()) == 0 {
    //             info!("Found address: {:x}", address);
    //             let _ = device.insert(address);
    //         } else {
    //             warn!("Found invalid address: {:x}", address);
    //         }
    //     }
    // }
    // // }
    // match device
    // {
    //     Some(_) => info!("Search done, found devices"),
    //     None    => info!("No device found"),
        
    // };

    // loop
    // {
    //     if device.is_some()
    //     {
    //         let device_id_addr  = device.map(|v| v.to_le_bytes())
    //                                     .unwrap_or_default();
            
    //         onewire.reset().await;
    //         onewire.write_bytes(&[0x55]).await; // Match rom
    //         onewire.write_bytes(&device_id_addr).await;
    //         // 750 ms delay required for default 12-bit resolution.
    //         onewire.write_bytes_pullup(&[0x44], Duration::from_millis(750)).await;

    //         onewire.reset().await;
    //         onewire.write_bytes(&[0x55]).await; // Match rom
    //         onewire.write_bytes(&device_id_addr).await;
    //         onewire.write_bytes(&[0xBE]).await; // Read scratchpad

    //         let mut data = [0; 9];
    //         onewire.read_bytes(&mut data).await;
    //         if crc8(&data) == 0 {
    //             let temp = ((data[1] as i16) << 8 | data[0] as i16) as f32 / 16.;
    //             info!("Read device {:x}: {} deg C", device, temp);
    //         } else {
    //             warn!("Reading device {:x} failed. {:02x}", device, data);
    //         }
    //     }
 
    // }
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
