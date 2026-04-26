use embassy_rp::{Peri, adc::{Adc, Async, Channel, Error}, peripherals::ADC_TEMP_SENSOR};


pub struct AdcCoreTempSensor<'a>
{
    adc: Adc<'a, Async>,
    adc_temp_sensor: Channel<'a>,
}
impl<'a> AdcCoreTempSensor<'a> 
{
    const MAX_VOLT: f32   = 3.3_f32;
    const MAX_12BITS: f32 = 4096.0_f32;

    pub fn new(adc: Adc<'static,Async>, adc_temp: Peri<'a, ADC_TEMP_SENSOR>) -> Self
    {
        let adc_temp_sensor = Channel::new_temp_sensor(adc_temp);
        Self { adc, adc_temp_sensor }
    }   
    #[inline(always)] 
    pub async fn read_async_temp(&mut self) -> Result<f32,Error>
    {
        let adc_val = self.adc.read(&mut self.adc_temp_sensor).await?;
        let voltage = (adc_val as f32) * (AdcCoreTempSensor::MAX_VOLT / AdcCoreTempSensor::MAX_12BITS);
        let temp_c  = 27.0 - (voltage - 0.706) / 0.001721; //(rp2350 datasheet: 12.4.6. Temperature sensor (p1074)) 
        Ok(temp_c)
    }
}