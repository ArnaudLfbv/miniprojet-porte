use embassy_sync::{mutex::Mutex, blocking_mutex::raw::ThreadModeRawMutex};
use embassy_stm32::mode;
use embassy_stm32::usart::Uart;

use crate::fire_alarm;
use crate::loggers::uart_cmds::*;

// UART global variable
pub static G_UART: Mutex<ThreadModeRawMutex, Option<Uart<'static, mode::Async>>> = Mutex::new(None);

pub async fn uart_logger_fn() -> () {
    let mut uart_guard = G_UART.lock().await;
    let uart = uart_guard.as_mut().unwrap();

    let mut buffer = [0; 64 as usize];
    let read_len = match uart.read_until_idle(&mut buffer).await {
        Ok(n) => n,
        Err(e) => {
            defmt::info!("UART read error: {:?}", e);
            return;
        }
    };

    match buffer {
        _ if read_len >= "read_all".as_bytes().len() && buffer[.."read_all".as_bytes().len()] == "read_all".as_bytes()[..] => {
            defmt::info!("Received command to read all data from flash");
            get_datas_cmd(uart).await;
        },
        _ if read_len >= "get_entries_num".as_bytes().len() && buffer[.."get_entries_num".as_bytes().len()] == "get_entries_num".as_bytes()[..] => {
            defmt::info!("Received command to get number of entries");
            get_number_of_entries_cmd(uart).await;
        },
        _ if read_len >= "get_rtc_time".as_bytes().len() && buffer[.."get_rtc_time".as_bytes().len()] == "get_rtc_time".as_bytes()[..] => {
            defmt::info!("Received command to get current RTC time");
            get_rtc_time_cmd(uart).await;
        },
        _ if read_len >= "get_last_data".as_bytes().len() && buffer[.."get_last_data".as_bytes().len()] == "get_last_data".as_bytes()[..] => {
            defmt::info!("Received command to get last data entry");
            get_last_data_cmd(uart).await;
        },
        _ if read_len >= "test_alarm".as_bytes().len() && buffer[.."test_alarm".as_bytes().len()] == "test_alarm".as_bytes()[..] => {
            defmt::info!("Received command to toggle test alarm");
            fire_alarm::toggle_test_alarm().await;
        },
        _ => {
            defmt::info!("Received unknown command: {:?}", &buffer[..read_len]);
            return;
        }
    }
}