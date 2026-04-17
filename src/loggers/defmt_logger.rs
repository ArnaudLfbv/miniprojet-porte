use embassy_stm32::mode;
use embassy_stm32::{exti::ExtiInput, rtc::{self, DateTime}};
use embassy_time::Timer;

use crate::flash_management::{G_FLASH, G_OFFSET, COM_SIZE};

pub async fn defmt_logger_fn(button: &mut ExtiInput<'static, mode::Async>) {
    button.wait_for_high().await;
    let mut flash_guard = G_FLASH.lock().await;
    let flash = flash_guard.as_mut().unwrap();

    let mut counter: u32 = 0x0001_0000;

    defmt::info!("counter = {}", counter);
    defmt::info!("offset = {}", *G_OFFSET.lock().await);
    while counter < *G_OFFSET.lock().await {

        let mut buffer: [u8; COM_SIZE as usize] = [15; COM_SIZE as usize];
        // defmt::info!("Reading at : {:#08x}", ADDR + counter);
        flash.blocking_read(counter, &mut buffer).unwrap();
        let time = DateTime::from(0, 1, 1, rtc::DayOfWeek::Monday, buffer[5] as u8, buffer[6] as u8, buffer[7] as u8, 0).unwrap();
        defmt::info!("New Info coming: {}, time = {:02}:{:02}:{:02}", buffer[4], time.hour(), time.minute(), time.second());
        counter += COM_SIZE;
    }
    Timer::after_secs(1).await;
}