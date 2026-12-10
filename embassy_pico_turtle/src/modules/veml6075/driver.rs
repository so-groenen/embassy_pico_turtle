#![allow(dead_code)]


use embassy_rp::i2c;
use embassy_rp::i2c::Async;
use embassy_rp::i2c::I2c;
use embassy_time::Duration;
use embassy_time::Timer;
  

 

pub const VEML6075_ADDR: u16 = 0x10; // address is fixed



// Fitting coefficients to obtain UVA, UVB and UV Index from the Sensor Data 

const COEF_UVA_A: f32 = 2.22_f32;
const COEF_UVA_B: f32 = 1.33_f32;
const COEF_UVB_C: f32 = 2.95_f32;
const COEF_UVB_D: f32 = 1.74_f32;
const COEF_UVA_RESP: f32 = 0.001461_f32;
const COEF_UVB_RESP: f32 = 0.002591_f32;

const ID_VALUE: u8 = 0x26;





#[repr(u8)]
enum SensorRegister 
{
    UVConf      = 0x00,
    UVaData     = 0x07,
    UVbData     = 0x09,
    UVComp1Data = 0x0A, // holds visible light Compensation data
    UVComp2Data = 0x0B, // holds IR compensation data
    UVid        = 0x0C,
}

#[derive(Clone, Copy, defmt::Format)]
#[repr(u8)]
pub enum IntegrationTime 
{
    IntTime50ms   = 0b000,
    IntTime100ms  = 0b001,
    IntTime200ms  = 0b010,
    IntTime400ms  = 0b011,
    IntTime800ms  = 0b100,
    IntTimeError  = 0b101
}

impl IntegrationTime 
{
    pub fn u8_to_enum(value: u8) -> Option<IntegrationTime>
    {
        match value 
        {
            0b000 => Some(IntegrationTime::IntTime50ms),
            0b001 => Some(IntegrationTime::IntTime100ms),
            0b010 => Some(IntegrationTime::IntTime200ms),
            0b011 => Some(IntegrationTime::IntTime400ms),
            0b100 => Some(IntegrationTime::IntTime800ms),
            _ => None 
        }
    }
}

pub struct Config
{
    pub integration_time: IntegrationTime,
    pub high_dynamics: bool,
    pub active_force: bool,
} 


struct ConfigurationRegister
{
    config: u8
}

impl ConfigurationRegister
{
    const SD_BIT: u16      = 0;
    const UV_AF_BIT: u16   = 1;
    const UV_TRIG_BIT: u16 = 2;
    const HD_BIT: u16      = 3;
    const UV_IT_BIT: u16   = 4;

    fn as_u16(&self) -> u16 
    {
        self.config as u16 
    }
    fn new(config: u8) -> Self 
    {
        ConfigurationRegister {config}
    }
    fn set_integration_time(&mut self, it: IntegrationTime) -> &mut ConfigurationRegister
    {
        self.config &= !(0b111 << Self::UV_IT_BIT);
        self.config |= (it as u8) << Self::UV_IT_BIT;
        self
    }
    fn get_integration_time(&self) -> Option<IntegrationTime>
    {
        let it: u8 = (self.config >> Self::UV_IT_BIT) & 0b111;

        IntegrationTime::u8_to_enum(it)
    }
    fn set_active_force(&mut self, activate_AF: bool) -> &mut ConfigurationRegister
    {
        self.config &= !(1 << Self::UV_AF_BIT); 
        if activate_AF
        {
            self.config |= 1 << Self::UV_AF_BIT; 
        }
        self
    }
    fn set_high_dynamics(&mut self, hd: bool) -> &mut ConfigurationRegister
    {
        self.config &= !(1 << Self::HD_BIT); 
        if hd
        {
            self.config |= 1 << Self::HD_BIT; 
        }
        self 
    }
    fn shutdown_photodiode(&mut self, should_shutdown: bool) -> &mut ConfigurationRegister
    {
        self.config &= !(1 << Self::SD_BIT); 
        if should_shutdown
        {
            self.config |= 1 << Self::SD_BIT; 
        }
        self 
    }
    fn trigger_measurement(&mut self) -> &mut ConfigurationRegister
    {
        self.config |= 1 << Self::UV_TRIG_BIT;
        self 
    }
}


impl From<ConfigurationRegister> for u16 
{
    fn from(register: ConfigurationRegister) -> u16
    {
        register.as_u16()
    }    
}

pub struct Veml6075<'a,T> where  T: i2c::Instance
{
    i2c: I2c<'a, T, Async>,

    // Populated only in AF mode:
    integration_time: Option<IntegrationTime>,

    // hold measurement results
    uva_calc: f32,
    uvb_calc: f32,
}



#[derive(Clone, Copy, defmt::Format)]
pub enum Veml6075Errors 
{
    I2cErr(i2c::Error),
    // CheckSumErr,
    WrongId,
    Inactive,
    TimeOutErr,
}



impl From<i2c::Error> for Veml6075Errors 
{
    fn from(value: i2c::Error) -> Self
    {
        Veml6075Errors::I2cErr(value)    
    }    
}

impl<'a,T> Veml6075<'a,T> where  T: i2c::Instance
{   
    pub fn new(i2c: I2c<'a, T, Async>) -> Self
    {
        Self
        { 
            i2c, 
            integration_time: None,

            // hold measurement results
            uva_calc: 0_f32,
            uvb_calc: 0_f32,
        }
    }

    async fn write_to_uv_sensor_register(&mut self, uv_register: SensorRegister, value: u16, timeout: Duration) -> Result<(), Veml6075Errors>
    {
        let mut buffer = [0_u8; 3];
        buffer[0]      = uv_register as u8;
        buffer[1]      = (value as u8) & 0xff;
        buffer[2]      = (value >> 8) as u8;

        let futur_event = self.i2c.write_async(VEML6075_ADDR, buffer);

        match embassy_time::with_timeout(timeout, futur_event).await
        {
            Ok(Ok(_))  => Ok(()),
            Ok(Err(e)) => Err(Veml6075Errors::from(e)),
            Err(_)    =>  Err(Veml6075Errors::TimeOutErr),
        }
    }



    async fn read_from_uv_sensor_register(&mut self, uv_register: SensorRegister, timeout: Duration) -> Result<u16, Veml6075Errors>
    {
        let mut buffer  = [0_u8; 2]; 
        let futur_event = self.i2c.write_read_async(VEML6075_ADDR, [uv_register as u8], &mut buffer);

        match embassy_time::with_timeout(timeout, futur_event).await
        {
            Ok(Ok(_))  => (),
            Ok(Err(e)) => return Err(Veml6075Errors::from(e)),
            Err(_)     =>  return Err(Veml6075Errors::TimeOutErr),
            
        };
        let value = ((buffer[0] as u16) & 0xff) | ((buffer[1] as u16) << 8);
        
        Ok(value)
    }


    pub async fn init(&mut self, timeout: Duration, config: &Config) -> Result<(), Veml6075Errors>
    {
        // shutdown photo diode before messing with the sensor register
        self.disable_photodiode(true, timeout).await?;
        if config.active_force
        {
            self.integration_time = Some(config.integration_time);
        }
        
        // Read Device ID:
        let id = self.read_from_uv_sensor_register(SensorRegister::UVid, timeout).await?;
        if id != (ID_VALUE as u16)
        {
            return Err(Veml6075Errors::WrongId);
        }

        // update UV sensor register with our configuration & enable photo diode 
        let mut uv_configuration = ConfigurationRegister::new(0);
        uv_configuration//.shutdown_photodiode(false) -> shutdown is default 
                        .set_high_dynamics(config.high_dynamics)
                        .set_active_force(config.active_force)
                        .set_integration_time(config.integration_time);

        self.write_to_uv_sensor_register(SensorRegister::UVConf, uv_configuration.into(), timeout).await?;
        Ok(())
    }
     
    // reads config register from uv sensor, then allow us to modify it using the ConfigRegister helper struct & lambdas
    // then send it back!
    #[inline(always)]
    async fn modify_config_register_inplace(&mut self, timeout: Duration, my_lambda: impl Fn(&mut ConfigurationRegister) ->  &mut ConfigurationRegister) -> Result<(), Veml6075Errors>
    {
        let config_register: u16 = self.read_from_uv_sensor_register(SensorRegister::UVConf, timeout).await?;
        let mut config_register  = ConfigurationRegister::new(config_register as u8);
 
        my_lambda(&mut config_register);

        self.write_to_uv_sensor_register(SensorRegister::UVConf, config_register.into(), timeout).await?;

        Ok(())
    }
  

    pub async fn make_measurement(&mut self, timeout: Duration) -> Result<(), Veml6075Errors>
    {
        // if active force mode is ON => integration_time is populated, so that we can measure right away
        // if it off we let the sensor do its thing and simply read the registers periodically
        if let Some(integration_time) = &self.integration_time
        {
            let integration_time_ms = match integration_time
            {
                IntegrationTime::IntTime50ms  => 50_f32,
                IntegrationTime::IntTime100ms => 100_f32,
                IntegrationTime::IntTime200ms => 200_f32,
                IntegrationTime::IntTime400ms => 400_f32,
                IntegrationTime::IntTime800ms => 800_f32,
                _ => 1000_f32, // We default to 1000 ms, but we shouldn't reach here!
            };


            self.modify_config_register_inplace(timeout, |sensor_config_reg| sensor_config_reg.trigger_measurement()).await?;
            
            // let config: u16 = self.read_from_uv_sensor_register(SensorRegister::UVConf, timeout).await?;
            // let mut config  = ConfigurationRegister::new(config as u8);
            // config.trigger_measurement();

            // let state = config.as_u16() as u8;
            // // send trigger to UV sensor
            // self.write_to_uv_sensor_register(SensorRegister::UVConf, config.into(), timeout).await?;
            // defmt::debug!("VEML6075 Trigger send. Conf register State: {:08b}", state);

            // wait ("integration time" + 50%) ms after triggering a measurement
            // 1.1 - 1.2 is not enough ! 
            Timer::after_millis((integration_time_ms * 1.5_f32) as u64).await;
        }

        let uva     = self.read_from_uv_sensor_register(SensorRegister::UVaData, timeout).await? as f32;
        let uvb     = self.read_from_uv_sensor_register(SensorRegister::UVbData, timeout).await? as f32;
        let uvcomp1 = self.read_from_uv_sensor_register(SensorRegister::UVComp1Data, timeout).await? as f32;
        let uvcomp2 = self.read_from_uv_sensor_register(SensorRegister::UVComp2Data, timeout).await? as f32;

        defmt::debug!("VEML6075: uva({}), uvb({}), uvcomp1({}), uvcomp2({})", uva, uvb, uvcomp1, uvcomp2);

        self.uva_calc = (uva - (COEF_UVA_A * uvcomp1 as f32) - (COEF_UVA_B * uvcomp2 as f32)).max(0_f32);
        self.uvb_calc = (uvb - (COEF_UVB_C * uvcomp1 as f32) - (COEF_UVB_D * uvcomp2 as f32)).max(0_f32);

        Ok(())
    }

   
    pub async fn disable_photodiode(&mut self, should_disable: bool, timeout: Duration) -> Result<(), Veml6075Errors>
    {
        self.modify_config_register_inplace(timeout, |config| config.shutdown_photodiode(should_disable)).await?;

        // let config_register: u16 = self.read_from_uv_sensor_register(SensorRegister::UVConf, timeout).await?;
        // let mut config_register  = ConfigurationRegister::new(config_register as u8);
        // config_register.shutdown_photodiode(should_disable);

        // self.write_to_uv_sensor_register(SensorRegister::UVConf, config_register.into(), timeout).await?;

        Ok(())
    }
    pub async fn set_active_force(&mut self, int_time_opt: Option<IntegrationTime>, timeout: Duration) -> Result<(), Veml6075Errors>
    {


        // let config_register: u16 = self.read_from_uv_sensor_register(SensorRegister::UVConf, timeout).await?;
        // let mut config_register  = ConfigurationRegister::new(config_register as u8);
 
        match &int_time_opt 
        {
            Some(int_time) => 
            {
                self.modify_config_register_inplace(timeout, |config| 
                    config.set_active_force(true)
                          .set_integration_time(*int_time)
                ).await?;

                // config_register.set_active_force(true);
                // config_register.set_integration_time(*it);
            }
            None => 
            {
                self.modify_config_register_inplace(timeout, |config| config.set_active_force(false)).await?;
                // config_register.set_active_force(false);
            },
        };
 
        self.integration_time = int_time_opt;
        // self.write_to_uv_sensor_register(SensorRegister::UVConf, config_register.into(), timeout).await?;

        Ok(())
    }

    pub async fn set_integration_time(&mut self, it: IntegrationTime, timeout: Duration) -> Result<(), Veml6075Errors>
    {
        // if let Some(int_time) =  &mut self.integration_time
        // {
        //     *int_time = it;
        // }

        self.modify_config_register_inplace(timeout, |config| config.set_integration_time(it)).await?;


        // let config_register: u16 = self.read_from_uv_sensor_register(SensorRegister::UVConf, timeout).await?;
        // let mut config_register  = ConfigurationRegister::new(config_register as u8);
        // config_register.set_integration_time(it);

        // self.write_to_uv_sensor_register(SensorRegister::UVConf, config_register.into(), timeout).await?;

        Ok(())
    }


    pub async fn get_integration_time(&mut self, timeout: Duration) -> Result< Option<IntegrationTime> , Veml6075Errors>
    {
        let config_register: u16 = self.read_from_uv_sensor_register(SensorRegister::UVConf, timeout).await?;
        let config_register      = ConfigurationRegister::new(config_register as u8);
  
        Ok(config_register.get_integration_time())
    }
 
    pub fn get_uva(&self) -> f32 
    {
        self.uva_calc
    }
    pub fn get_uvb(&self) -> f32 
    {
        self.uvb_calc
    }
    pub fn get_uv_index(&self) -> f32 
    {
        0.5_f32 * (self.uva_calc*COEF_UVA_RESP + self.uvb_calc*COEF_UVB_RESP)
    }
}

 