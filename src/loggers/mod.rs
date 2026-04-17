use embassy_stm32::{exti::ExtiInput};
use embassy_stm32::mode;
use core::fmt::Write;

pub mod defmt_logger;
pub mod uart_logger;
pub mod uart_cmds;

// Constants for UART configuration
const LOG_TYPE: LoggerType = LoggerType::UartLogger; // Change to LoggerType::UartLogger to use UART logging 

pub enum LoggerType{
    DefmtLogger,
    UartLogger,
}

struct LocalFmtBuffer<'a> {
    buf: &'a mut [u8],
    pos: usize,
}

impl<'a> LocalFmtBuffer<'a> {
    fn new(buf: &'a mut [u8]) -> Self {
        Self { buf, pos: 0 }
    }

    fn as_bytes(&self) -> &[u8] {
        &self.buf[..self.pos]
    }
}

impl<'a> Write for LocalFmtBuffer<'a> {
    fn write_str(&mut self, s: &str) -> core::fmt::Result {
        let bytes = s.as_bytes();
        let remaining = self.buf.len().saturating_sub(self.pos);
        if bytes.len() > remaining {
            return Err(core::fmt::Error);
        }
        self.buf[self.pos..self.pos + bytes.len()].copy_from_slice(bytes);
        self.pos += bytes.len();
        Ok(())
    }
}

// Logger Task. 
// This task is triggered by the button and is used to read data from flash memory and send it through defmt or UART when selected.
#[embassy_executor::task]
pub async fn get_datas_task(mut button: ExtiInput<'static, mode::Async>) -> ! {
    loop {
        match LOG_TYPE {
            LoggerType::DefmtLogger => defmt_logger::defmt_logger_fn(&mut button).await,
            LoggerType::UartLogger => uart_logger::uart_logger_fn().await,
        }
    }
}