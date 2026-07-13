use embassy_rp::peripherals::{I2C0, PIO1};
use embassy_time::{Duration, Instant, Timer};
use num_traits::float::FloatCore;

use crate::modules::{adc_core_temp_sensor::AdcCoreTempSensor, channels::SensorPublisher, htu21d::Htu21d, onewire::{Resolution, OneWire}, types::SensorData};


const SENSOR_DELAY_TIME:  Duration = Duration::from_secs(2);
const I2C_TIMEOUT:  Duration       = Duration::from_millis(500);
const PIO_STATEMACHINE: usize      = 1;
pub const SENSOR_ERRVAL: f32       = f32::MIN;


trait Precision 
{
    fn round_with(self, n: u32) -> Self;
}

impl Precision for f32
{
    fn round_with(self, n: u32) -> Self
    {
        let p = 10_u32.pow(n) as f32;
        (self * p).round() / p
    }
}

////// SENSOR TASK //////

#[embassy_executor::task]
pub async fn sensor_task(publisher: SensorPublisher, mut htu21: Htu21d<'static, I2C0>, mut onewire: OneWire<'static, PIO1, PIO_STATEMACHINE>, mut core_temp_sensor: AdcCoreTempSensor<'static>) //onewire: &'static mut OneWire<'static,PIO0>
{
    defmt::info!("*SENSOR_TASK: START");
    let start = Instant::now();

    match htu21.init(I2C_TIMEOUT).await
    {
        Ok(_)  => defmt::info!("*SENSOR_TASK: htu21 init success"),
        Err(e) => defmt::error!("*SENSOR_TASK: htu21 init error: {:?}", e),
    }


    defmt::info!("*SENSOR_TASK: try init onewire:");
    if let Err(e) = onewire.scan().await
    {
        defmt::error!("*SENSOR_TASK: Probe disconnected: {:?}", e);
        return;
    }
    defmt::info!("*SENSOR_TASK: onewire init success");

    match onewire.get_resolution().await // This will automatically set the conversion timer to match the resolution. By default: 12bit => 750ms
    {
        Ok(res) => defmt::info!("SENSOR_TASK: OneWire Resolution: {:?}", res),
        Err(e)  => defmt::warn!("SENSOR_TASK: OneWire Resolution fail: {:?}", e),
    }

    
    loop 
    {   
        let onewire_temp = onewire.read_async_temp().await.unwrap_or_else(|e|
        {
            defmt::warn!("*SENSOR_TASK: Probe (One wire)  temperature error: {:?}",e);
            SENSOR_ERRVAL
        });
        let core_temp    = core_temp_sensor.read_async_temp().await.unwrap_or_else(|e|
        {
            defmt::warn!("*SENSOR_TASK: Core (ADC): temperature error: {:?}",e);
            SENSOR_ERRVAL

        });
        let ext_temp     = match htu21.read_async_temp(I2C_TIMEOUT).await
        {
            Ok(value) => value,
            Err(e) =>  
            {
                defmt::warn!("*SENSOR_TASK: External (I2C) temperature error: {:?}",e);
                if !htu21.is_active()
                {
                    match htu21.init(I2C_TIMEOUT).await
                    {
                        Ok(_) =>   defmt::info!("HTU21 init trial success"),
                        Err(e) =>  defmt::warn!("HTU21 init trial fail: {:?}", e ),
                    }
                }
                SENSOR_ERRVAL
            }
        };


        let humidity = match htu21.read_async_humidity(I2C_TIMEOUT).await
        {
            Ok(value) => value,
            Err(e) =>  
            {
                defmt::warn!("*SENSOR_TASK: External (I2C) temperature error: {:?}",e);
                if !htu21.is_active()
                {
                    match htu21.init(I2C_TIMEOUT).await
                    {
                        Ok(_) =>   defmt::info!("HTU21 init trial success"),
                        Err(e) =>  defmt::warn!("HTU21 init trial fail: {:?}", e ),
                    }
                }
                SENSOR_ERRVAL
            }
        };

        defmt::info!("*SENSOR_TASK: One Wire temperature: {}°C", onewire_temp);
        defmt::info!("*SENSOR_TASK: Core temperature: {}°C", core_temp);
        defmt::info!("*SENSOR_TASK: Ext temperature: {}°C", ext_temp);
        defmt::info!("*SENSOR_TASK: Relative humidity {}%", humidity);

        let uptime       = Instant::now();
        let uptime       = uptime.duration_since(start);
        let sensor_data  = SensorData::new(
            uptime,
            onewire_temp.round_with(2),
            core_temp.round_with(2),
            ext_temp.round_with(2),
            humidity.round_with(2));
        // sender.send(sensor_data).await;
        publisher.publish_immediate(sensor_data);

        Timer::after(SENSOR_DELAY_TIME).await;
    }
}
