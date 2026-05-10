#![allow(unused)]
//https://cdn-shop.adafruit.com/datasheets/1899_HTU21D.pdf

//CRC polyonomial: X8 + X5+ X4+ 1 
//powers: 876543210 
//bits:   100110001


//input example + 8 bit padding: 
// input:   01010110 | 00000000 
// divisor: 100110001 

// if leftmost input is 0 do nothing, else input = input ^ divisor (all numbers above divisor' 1 are toggled)
// then divisor = divisor >> 1
// do this 8 times.
// Pseudo code:
//
// in: input;
// out: crc_value;
//
// for n = 8..0; do
// if (input & (1 << n))
// {
//    input ^= divisor;
//    divisor >> 1;
//  }
// crc_value = input

const DIVISOR:  u16 = (1<<8) | (1<<5) | (1<<4) | (1<<0);  
const LEFTMOST: u16 = (1<<8);  

fn checksum8(input: u8) -> u8
{
    let mut crc = (input as u16) << 8;
    let mut div = DIVISOR  << 7;
    let mut lm  = LEFTMOST << 7;
    for _ in 0..8
    {   
        if (crc & lm) != 0
        {
            crc ^= div;
        }
        div >>= 1;
        lm >>= 1;
    }
    (crc & 0xFF) as u8
}


pub fn crc8(input: &[u8]) -> u8
{
    let mut crc = 0;
    for byte in input
    {
        crc  = checksum8(crc ^ *byte);
    }
    crc
}

 
 

#[cfg(test)]
mod tests 
{
    use super::*;
 
    //https://cdn-shop.adafruit.com/datasheets/1899_HTU21D.pdf
    // page 15
    #[test]
    fn test() 
    {
        let test1: u8  = 0xDC;
        let result: u8 = 0x79;

        assert_eq!(result, crc8(&[test1]));
    }

    #[test]
    fn test_temp() 
    {
        let temp: u16  = 0x683A; // 24.7°C
        let byte1 = (temp >> 8) as u8;
        let byte2 = (temp & 0xFF) as u8;
            
        let result: u8 = 0x7C;

        assert_eq!(result, crc8(&[byte1, byte2]));
    }

    #[test]
    fn test_hmdty() 
    {
        let hmdty: u16  = 0x4E85;// 32.3%RH
        let byte1 = (hmdty >> 8) as u8;
        let byte2 = (hmdty & 0xFF) as u8;
            
        let result: u8 = 0x6B;

        assert_eq!(result, crc8(&[byte1, byte2]));
    }
}