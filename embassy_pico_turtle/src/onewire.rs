use embassy_rp::{Peri, PeripheralType};
use embassy_rp::peripherals::{PIN_3};
use embassy_rp::pio::{Common, Instance, PioPin, StateMachine};
use embassy_rp::pio_programs::onewire::{PioOneWire, PioOneWireProgram, PioOneWireSearch};
 

use embassy_time::{Duration, };
use {defmt_rtt as _, panic_probe as _};



pub struct OneWire<'a, PIO, const SM: usize> where PIO: Instance // SM: Pio State machine number
{
    onewire: PioOneWire<'a, PIO, SM>,
    device: Option<u64>,
    device_addr: Option<[u8; 8]>,
}


#[derive(Debug, PartialEq, Eq)]
#[derive(defmt::Format)]
pub enum OneWireError
{
    NoDevice,
    InvalidAdress(u64),
    ReadFail([u8; 9])
}

impl<'a, PIO: Instance, const SM: usize> OneWire<'a, PIO, SM>
{
    pub fn new(gpio: Peri<'a, impl PioPin>, pio_handle: &mut Common<'a, PIO>, sm: StateMachine<'a, PIO,SM>) -> Self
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
    pub async fn scan(&mut self) -> Result<u64, OneWireError>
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
    pub async fn read_async_temp(&mut self) -> Result<f32, OneWireError>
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
