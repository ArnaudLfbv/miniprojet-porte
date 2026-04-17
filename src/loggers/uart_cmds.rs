use embassy_stm32::mode;
use embassy_stm32::{usart::Uart, rtc::{self, DateTime}};

use crate::{G_RTC};


use super::*;
use crate::nbr_entries;
use crate::flash_management::{G_FLASH, G_OFFSET, COM_SIZE, FLASH_START};

pub async fn get_number_of_entries_cmd(uart: &mut Uart<'static, mode::Async>) {
    let entries_num_guard = nbr_entries::G_ENTRIES_NUM.lock().await;

    let mut out_buf = [0u8; 64];
    let mut writer = LocalFmtBuffer::new(&mut out_buf);
    if core::fmt::write(&mut writer, format_args!("Number of entries: {}\r\n", *entries_num_guard)).is_err() {
        defmt::info!("UART format error");
        return;
    }
    if let Err(e) = uart.write(writer.as_bytes()).await {
        defmt::info!("UART write error: {:?}", e);
        return;
    }
}

pub async fn get_datas_cmd(uart: &mut Uart<'static, mode::Async>) {
    let mut flash_guard = G_FLASH.lock().await;
    let flash = flash_guard.as_mut().unwrap();

    let mut counter: u32 = FLASH_START;

    while counter < *G_OFFSET.lock().await {
        let mut buffer: [u8; COM_SIZE as usize] = [0; COM_SIZE as usize];
        
        flash.blocking_read(counter, &mut buffer).unwrap();

        let time = DateTime::from(0, 1, 1, rtc::DayOfWeek::Monday, buffer[5] as u8, buffer[6] as u8, buffer[7] as u8, 0).unwrap();
        let mut out_buf = [0u8; 64];
        let mut writer = LocalFmtBuffer::new(&mut out_buf);
        if core::fmt::write(&mut writer, format_args!("Data: {}, Time: {:02}:{:02}:{:02}\r\n", buffer[4], time.hour(), time.minute(), time.second())).is_err() {
            defmt::info!("UART format error");
            return;
        }
        if let Err(e) = uart.write(writer.as_bytes()).await {
            defmt::info!("UART write error: {:?}", e);
            return;
        }
        counter += COM_SIZE;
    }   
}

pub async fn get_rtc_time_cmd(uart: &mut Uart<'static, mode::Async>) {
    let rtc_guard = G_RTC.lock().await;
    let rtc_time_provider = rtc_guard.as_ref().unwrap();
    let now = rtc_time_provider.now().unwrap();

    let mut out_buf = [0u8; 64];
    let mut writer = LocalFmtBuffer::new(&mut out_buf);
    if core::fmt::write(&mut writer, format_args!("Current RTC time: {:02}:{:02}:{:02}\r\n", now.hour(), now.minute(), now.second())).is_err() {
        defmt::info!("UART format error");
        return;
    }
    if let Err(e) = uart.write(writer.as_bytes()).await {
        defmt::info!("UART write error: {:?}", e);
        return;
    }
}

pub async fn get_last_data_cmd(uart: &mut Uart<'static, mode::Async>) {
    let mut flash_guard = G_FLASH.lock().await;
    let flash = flash_guard.as_mut().unwrap();

    if *G_OFFSET.lock().await == FLASH_START {
        let msg = "No data in flash memory\r\n".as_bytes();
        if let Err(e) = uart.write(msg).await {
            defmt::info!("UART write error: {:?}", e);
        }
        return;
    }

    let last_offset = *G_OFFSET.lock().await - COM_SIZE;
    let mut buffer: [u8; COM_SIZE as usize] = [0; COM_SIZE as usize];
    flash.blocking_read(last_offset, &mut buffer).unwrap();

    let time = DateTime::from(0, 1, 1, rtc::DayOfWeek::Monday, buffer[5] as u8, buffer[6] as u8, buffer[7] as u8, 0).unwrap();
    let mut out_buf = [0u8; 64];
    let mut writer = LocalFmtBuffer::new(&mut out_buf);
    if core::fmt::write(&mut writer, format_args!("Last Data: {}, Time: {:02}:{:02}:{:02}\r\n", buffer[4], time.hour(), time.minute(), time.second())).is_err() {
        defmt::info!("UART format error");
        return;
    }
    if let Err(e) = uart.write(writer.as_bytes()).await {
        defmt::info!("UART write error: {:?}", e);
        return;
    }
}