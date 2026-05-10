use embassy_rp::Peri;
use embassy_rp::pio::{Common, Instance, PioPin, StateMachine};
use embassy_rp::pio_programs::onewire::{PioOneWire, PioOneWireProgram, PioOneWireSearch};
 

use embassy_time::{Duration, Timer, };
use {defmt_rtt as _, panic_probe as _};


// https://www.analog.com/media/en/technical-documentation/data-sheets/ds18b20.pdf

pub struct OneWire<'a, PIO, const SM: usize> where PIO: Instance // SM: Pio State machine number
{
    onewire: PioOneWire<'a, PIO, SM>,
    device: Option<u64>,
    device_addr: Option<[u8; 8]>,
    conversion_time: Duration
}

#[allow(dead_code)]
#[repr(u8)]
enum Commands
{
    SearchROM = 0xF0,
    ReadROM = 0x33,
    MatchROM = 0x55,
    SkipROM = 0xCC,
    ConvertT = 0x44,
    ReadScratch = 0xBE,
    WriteScratch = 0x4E,
    CopyScratch = 0x48,
}

#[allow(dead_code)]
#[repr(u8)]
#[derive(Clone,Copy, defmt::Format)]
pub enum Resolution
{
    R9bit = 0x00,
    R10bit = 0x20,
    R11bit = 0x40,
    R12bit = 0x60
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
    fn to_resolution(config: u8) -> Resolution
    {
        match (config >> 5) & 0b11 // Figure 10. Configuration Register page 9
        {
            0b00 => Resolution::R9bit,
            0b01 => Resolution::R10bit,
            0b10 => Resolution::R11bit,
            0b11 => Resolution::R12bit,
            _ => unreachable!("output is 2bit"),
        }   
    }

    fn get_conversion_time(resolution: Resolution) -> Duration
    {
        match resolution
        {
            Resolution::R9bit => Duration::from_millis(94),
            Resolution::R10bit => Duration::from_millis(188),
            Resolution::R11bit => Duration::from_millis(375),
            Resolution::R12bit => Duration::from_millis(750),
        }
    }

    pub fn new(gpio: Peri<'a, impl PioPin>, pio_handle: &mut Common<'a, PIO>, sm: StateMachine<'a, PIO,SM>) -> Self
    {
        let prg             = PioOneWireProgram::new(pio_handle);
        let onewire         = PioOneWire::new(pio_handle, sm, gpio, &prg);
        let conversion_time = OneWire::<PIO,SM>::get_conversion_time(Resolution::R12bit);

        Self { onewire, device: None, device_addr: None, conversion_time }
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
    pub async fn set_resolution(&mut self, resolution: Resolution) -> Result<(), OneWireError>
    {
        let dummy = resolution as u8;
        match self.device_addr
        {
            Some(_) => 
            {
                // Start new communication to match address then ask to measure temp
                self.onewire.reset().await;
                self.onewire.write_bytes(&[Commands::WriteScratch as u8]).await;  
                self.onewire.write_bytes(&[dummy,dummy,resolution as u8]).await; //write dummy fake LSB & MSB temperatures
 
                // Start new communication, match address then ask to read temp
                self.onewire.reset().await;
                self.onewire.write_bytes(&[Commands::CopyScratch as u8]).await; 

                self.conversion_time = OneWire::<PIO, SM>::get_conversion_time(resolution);
            }
            None => return Err(OneWireError::NoDevice)
        }
        Ok(())
    }
    pub async fn get_resolution(&mut self) -> Result<Resolution, OneWireError>
    {
        match self.device_addr
        {
            Some(_) => 
            {
                // Start new communication to match address then ask to measure temp
                self.onewire.reset().await;
                self.onewire.write_bytes(&[Commands::SkipROM as u8, Commands::ReadScratch as u8]).await;  
                let mut data = [0; 9];
                self.onewire.read_bytes(&mut data).await;
                if crc8(&data) == 0  // See: Figure 9. DS18B20 Memory Map; page 8
                {
                    //data[0] & data[1] are LSB & MSB or temperature
                    //need bit 6 & 5 (see Figure 10. Configuration Register)
                    let resolution       = OneWire::<PIO, SM>::to_resolution(data[2]);
                    self.conversion_time = OneWire::<PIO, SM>::get_conversion_time(resolution);

                    Ok(resolution) 
                }
                else
                {
                    Err(OneWireError::ReadFail(data))
                }
                
            }
            None => return Err(OneWireError::NoDevice)
        }
    }
    pub async fn read_async_temp_parasite(&mut self) -> Result<f32, OneWireError>
    {
        match self.device_addr
        {
            Some(device_addr) => 
            {
                // Start new communication to match address then ask to measure temp
                self.onewire.reset().await;
                self.onewire.write_bytes(&[Commands::MatchROM as u8]).await;  
                self.onewire.write_bytes(&device_addr).await;

                // 750 ms delay required for default 12-bit resolution.
                // pull up so as to feed electricity via the data line and use OneWire internal capacitor
                self.onewire.write_bytes_pullup(&[Commands::ConvertT as u8], Duration::from_millis(750)).await;

                // Start new communication, match address then ask to read temp
                self.onewire.reset().await;
                self.onewire.write_bytes(&[Commands::MatchROM as u8]).await; 
                self.onewire.write_bytes(&device_addr).await;
                self.onewire.write_bytes(&[Commands::ReadScratch as u8]).await;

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
    pub async fn read_async_temp(&mut self) -> Result<f32, OneWireError>
    {
        match self.device_addr
        {
            Some(_) => 
            {
                // Start new communication to match address then ask to measure temp
                self.onewire.reset().await;
                self.onewire.write_bytes(&[Commands::SkipROM as u8, Commands::ConvertT as u8]).await;  
                Timer::after_millis(750).await;
                
                // Start new communication, match address then ask to read temp
                self.onewire.reset().await;
                // self.onewire.write_bytes(&[Commands::MatchROM as u8]).await; 
                // self.onewire.write_bytes(&device_addr).await;
                self.onewire.write_bytes(&[Commands::SkipROM as u8, Commands::ReadScratch as u8]).await;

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
