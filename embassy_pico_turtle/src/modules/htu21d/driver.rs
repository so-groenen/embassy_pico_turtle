#![allow(dead_code)]


use embassy_rp::i2c;
use embassy_rp::i2c::Async;
use embassy_rp::i2c::I2c;
use embassy_time::Duration;
use embassy_time::Timer;
use embassy_time::with_timeout;
 
use super::checksum::crc8;

// https://cdn-shop.adafruit.com/datasheets/1899_HTU21D.pdf


const HTU21D_ADDR: u16 = 0x40; // address is fixed
const STATUS_MASK: u8  = 0x03; // the two LSB bits contain status temperature vs humidity 


#[repr(u8)]
enum Commands 
{
    TriggerTempHold  = 0xE3,
    TriggerHmdtyHold = 0xE5,
    WriteUserRegister = 0xE6,
    ReadUserRegister = 0xE7,
    SoftReset        = 0xFE,
}

pub struct Htu21d<'a,T> where  T: i2c::Instance
{
    i2c: I2c<'a, T, Async>,
    buff: [u8; 3], // holds: temp/hmdty MSB, LSB and checksum
    is_active: bool,
}

#[derive(Clone, Copy, defmt::Format)]
pub enum Htu21Errors 
{
    I2cErr(i2c::Error),
    CheckSumErr,
    Inactive,
    TimeOutErr,
}

impl From<i2c::Error> for Htu21Errors 
{
    fn from(value: i2c::Error) -> Self
    {
        Htu21Errors::I2cErr(value)    
    }    
}

impl<'a,T> Htu21d<'a,T> where  T: i2c::Instance
{   
    pub fn new(i2c: I2c<'a, T, Async>) -> Self
    {
        Self
        { 
            i2c, 
            buff: [0_u8; 3],
            is_active: false 
        }
    }
    pub async fn init(&mut self, timeout: Duration) -> Result<(), Htu21Errors>
    {
        let fut = self.i2c.write_async(HTU21D_ADDR, [Commands::SoftReset as u8]);

        match embassy_time::with_timeout(timeout, fut).await
        {
            Ok(Ok(_))  => (),
            Ok(Err(e)) => 
            {
                self.is_active = false;
                return Err(Htu21Errors::from(e));
            },
            Err(_)    => 
            {       
                self.is_active = false;
                return Err(Htu21Errors::TimeOutErr);
            }
        };

        Timer::after_millis(15).await;
        self.is_active = true;
        Ok(())
    }
    #[inline]
    pub fn is_active(&self) -> bool 
    {
        self.is_active
    } 
    #[inline(always)]
    fn signal_to_temp(s_temp: u16) -> f32
    {
        -46.85_f32 + (175.72_f32 * (s_temp as f32 / 65536_f32))
    }

    #[inline(always)]
    fn signal_to_humidity(s_rh: u16) -> f32 
    {
        -6_f32 + (125_f32 * (s_rh as f32 / 65536_f32))
    }

    pub async fn read_async_temp(&mut self, timeout: Duration) -> Result<f32, Htu21Errors>
    {
        if !self.is_active 
        {
            return Err(Htu21Errors::Inactive);
        }

        let fut = self.i2c.write_read_async(HTU21D_ADDR, [Commands::TriggerTempHold as u8], &mut self.buff);

        match embassy_time::with_timeout(timeout, fut).await
        {
            Ok(Ok(_))  => (),
            Ok(Err(e)) => 
            {
                self.is_active = false;
                return Err(Htu21Errors::from(e));
            },
            Err(_)    => 
            {       
                self.is_active = false;
                return Err(Htu21Errors::TimeOutErr);
            }
        };

        self.i2c.write_read_async(HTU21D_ADDR, [Commands::TriggerTempHold as u8], &mut self.buff).await?;

        if is_crc8_valid(&self.buff)
        {
            let s_temp = ((self.buff[1] & !STATUS_MASK) as u16) | ((self.buff[0] as u16) << 8);
            return Ok(Htu21d::<T>::signal_to_temp(s_temp))
        }
        Err(Htu21Errors::CheckSumErr)
    }
    pub async fn read_async_humidity(&mut self, timeout: Duration) -> Result<f32, Htu21Errors>
    {
        if !self.is_active 
        {
            return Err(Htu21Errors::Inactive);
        }

        let fut = self.i2c.write_read_async(HTU21D_ADDR, [Commands::TriggerHmdtyHold as u8], &mut self.buff);

        match embassy_time::with_timeout(timeout, fut).await
        {
            Ok(Ok(_))  => (),
            Ok(Err(e)) => 
            {
                self.is_active = false;
                return Err(Htu21Errors::from(e));
            },
            Err(_)    => 
            {       
                self.is_active = false;
                return Err(Htu21Errors::TimeOutErr);
            }
        };


        if is_crc8_valid(&self.buff)
        {
            let s_hmdty = ((self.buff[1] & !STATUS_MASK) as u16) | ((self.buff[0] as u16) << 8);
            return Ok(Htu21d::<T>::signal_to_humidity(s_hmdty));
        }
        Err(Htu21Errors::CheckSumErr)
    }
}

#[inline(always)]
fn is_crc8_valid(data: &[u8; 3]) -> bool 
{
    // data[0] & data[1] contains temperature MSB&LSB
    // data[2] contains the checksum
    crc8(&data[..2]) == data[2]
}