use embassy_rp::i2c;
use embassy_rp::i2c::Async;
use embassy_rp::i2c::I2c;
use embassy_time::Timer;

// https://cdn-shop.adafruit.com/datasheets/1899_HTU21D.pdf

pub struct Htu21d<'a,T> where  T: i2c::Instance
{
    i2c: I2c<'a, T, Async>,
    buff: [u8; 2],
}

impl<'a,T> Htu21d<'a,T> where  T: i2c::Instance
{   
    pub const HTU21D_ADDR: u16       = 0x40;
    pub const TRIGGER_TEMP_HOLD: u8  = 0xE3;
    pub const TRIGGER_HMDTY_HOLD: u8 = 0xE5;
    pub const SOFT_RESET: u8         = 0xFE;
    pub const STATUS_MASK: u8        = 0x03;
    pub fn new(i2c: I2c<'a, T, Async>) -> Self
    {
        Self { i2c, buff: [0_u8; 2] }
    }
    pub async fn init(&mut self) -> Result<(), i2c::Error>
    {
        self.i2c.write_async(Htu21d::<T>::HTU21D_ADDR, [Htu21d::<T>::SOFT_RESET]).await?;
        Timer::after_millis(15).await;
        Ok(())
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
    pub async fn read_async_temp(&mut self) -> Result<f32, i2c::Error>
    {
        self.i2c.write_read_async(Htu21d::<T>::HTU21D_ADDR, [Htu21d::<T>::TRIGGER_TEMP_HOLD], &mut self.buff).await?;

        let s_temp = ((self.buff[1] & !Htu21d::<T>::STATUS_MASK) as u16) | ((self.buff[0] as u16) << 8);
                      // (LSB & (11111100) | MSB<<8 )
        Ok(Htu21d::<T>::signal_to_temp(s_temp))
    }
    pub async fn read_async_humidity(&mut self) -> Result<f32, i2c::Error>
    {
        self.i2c.write_read_async(Htu21d::<T>::HTU21D_ADDR, [Htu21d::<T>::TRIGGER_HMDTY_HOLD], &mut self.buff).await?;

        let s_temp = ((self.buff[1] & !Htu21d::<T>::STATUS_MASK) as u16) | ((self.buff[0] as u16) << 8);
                      // (LSB & (11111100)                               | MSB << 8 )
        Ok(Htu21d::<T>::signal_to_humidity(s_temp))
    }
}

