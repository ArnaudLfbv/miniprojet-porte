#![no_std]
#![no_main]

use embassy_executor::Spawner;
use embassy_stm32::{exti::{self, ExtiInput}, flash::{self, Flash}, gpio::{Level, Output, OutputType, Pull, Speed}, rtc::{self, DateTime, Rtc, RtcTimeProvider}, time::Hertz, timer::{low_level::CountingMode, simple_pwm::PwmPin}};
use embassy_stm32::{bind_interrupts, interrupt};
use embassy_stm32::usart::{self, Uart};
use embassy_stm32::dma;
use embassy_stm32::timer::simple_pwm::SimplePwm;
use embassy_stm32::mode;
use embassy_sync::{mutex::Mutex, blocking_mutex::raw::ThreadModeRawMutex};
use embassy_time::*;

use defmt::*;
use {defmt_rtt as _, panic_probe as _};

mod fire_alarm;
mod test_sensors;
mod flash_management;
mod nbr_entries;
mod loggers;

use loggers::{uart_logger::G_UART};
use flash_management::{erase_flash_sector, set_offset, G_FLASH, G_OFFSET, COM_SIZE, FLASH_END, FLASH_START};

// Real Time Clock (RTC) global variables
static G_RTC: Mutex<ThreadModeRawMutex, Option<RtcTimeProvider>> = Mutex::new(None);
static G_RTC_DEV: Mutex<ThreadModeRawMutex, Option<Rtc>> = Mutex::new(None);

bind_interrupts!(
    pub struct Irqs {
        EXTI0 => exti::InterruptHandler<interrupt::typelevel::EXTI0>;
        EXTI1 => exti::InterruptHandler<interrupt::typelevel::EXTI1>;
        EXTI2 => exti::InterruptHandler<interrupt::typelevel::EXTI2>;
        EXTI3 => exti::InterruptHandler<interrupt::typelevel::EXTI3>;
        EXTI9_5 => exti::InterruptHandler<interrupt::typelevel::EXTI9_5>;
        FLASH => flash::InterruptHandler;
        USART1 => usart::InterruptHandler<embassy_stm32::peripherals::USART1>;
        DMA2_STREAM5 => dma::InterruptHandler<embassy_stm32::peripherals::DMA2_CH5>;
        DMA2_STREAM7 => dma::InterruptHandler<embassy_stm32::peripherals::DMA2_CH7>;
    }
);

#[derive(Format)]
struct DoorDataHandler {
    signature: u32,
    timestamp: DateTime,
    door_state: bool,
}

impl DoorDataHandler {
    fn new(timestamp: DateTime, door_state: bool) -> Self {
        Self {
            signature: 0xDEADBEEF,
            timestamp,
            door_state,
        }
    }
}

#[embassy_executor::main]
async fn main(spawner: Spawner) -> ! {
    let mut config = embassy_stm32::Config::default();
    config.rcc.ls = embassy_stm32::rcc::LsConfig::default();

    let p = embassy_stm32::init(config);

    {
        let uart_tx_pin = p.PA9;
        let uart_rx_pin = p.PA10;

        let mut flash = G_FLASH.lock().await;
        *flash = Some(Flash::new(p.FLASH, Irqs));

        let mut rtc = G_RTC.lock().await;
        let (rtc_dev, rtc_time_provider) = Rtc::new(p.RTC, rtc::RtcConfig::default());
        *rtc = Some(rtc_time_provider);
        let mut rtc_g = G_RTC_DEV.lock().await;
        *rtc_g = Some(rtc_dev);

        let mut uart_guard = G_UART.lock().await;
        let uart = Uart::new(p.USART1, uart_rx_pin, uart_tx_pin, p.DMA2_CH7, p.DMA2_CH5, Irqs, usart::Config::default()).unwrap();
        *uart_guard = Some(uart);
    }
    set_offset().await;

    // Get Data Task. Button is used to trigger the reading of the flash memory and the sending of data through defmt when selected.
    let button_pin = p.PA0;
    let button = ExtiInput::new(button_pin, p.EXTI0, Pull::Down, Irqs);
    spawner.spawn(loggers::get_datas_task(button).unwrap());

    // Sensor Triggering Task.
    // let door_sensor_pin = p.PA1;
    // let state_led = Output::new(p.PD13, Level::High, Speed::Medium);
    // let sensor = ExtiInput::new(door_sensor_pin, p.EXTI1, Pull::Down, Irqs);
    // spawner.spawn(sensor_triggering_task(sensor, state_led).unwrap());

    // Updating number of entries task.
    let a_detection_pin = p.PB3;
    let b_detection_pin = p.PB5;
    let a_detection = ExtiInput::new(a_detection_pin, p.EXTI3, Pull::Down, Irqs);
    let b_detection = ExtiInput::new(b_detection_pin, p.EXTI5, Pull::Down, Irqs);
    spawner.spawn(nbr_entries::update_number_of_entries(a_detection, b_detection).unwrap());

    // Fire alarm task.
    let flame_sensor_pin = p.PA2;
    let alarm_led_pin = p.PD14;
    let buzzer_pin = p.PB9;
    let pwm_pin = PwmPin::new(buzzer_pin, OutputType::PushPull);
    let pwm = SimplePwm::new(p.TIM4, None, None, None, Some(pwm_pin), Hertz(440), CountingMode::EdgeAlignedUp);
    let flame_sensor = ExtiInput::new(flame_sensor_pin, p.EXTI2, Pull::Down, Irqs);
    let alarm_led = Output::new(alarm_led_pin, Level::Low, Speed::Medium);
    spawner.spawn(fire_alarm::fire_alarm_task(flame_sensor, pwm, alarm_led).unwrap());

    // Testing task.
    // let sensor_test_pin = p.PB3;
    // let sensor_test = ExtiInput::new(sensor_test_pin, p.EXTI3, Pull::Down, Irqs);
    // spawner.spawn(test_sensors(sensor_test).unwrap());

    // Ensure the main task does not exit, otherwise the executor will stop and all tasks will be halted.
    let mut witness_led = Output::new(p.PD12, Level::Low, Speed::Medium);
    loop {
        Timer::after_secs(1).await;
        witness_led.toggle();
    }
}


// Sensor Triggering Task. 
// This task is triggered by the change of state of the door sensor and is used to write data in flash memory.
#[embassy_executor::task]
async fn sensor_triggering_task(mut sensor: ExtiInput<'static, mode::Async>, mut state_led: Output<'static>) -> ! {
    info!("Task commencée");

    let rtc_time_provider ={
        let mut guard = G_RTC.lock().await;
        guard.take().unwrap()
    };

    loop {
        sensor.wait_for_any_edge().await;
        info!("Door State changed");
        state_led.toggle();
        write_on_memory(DoorDataHandler::new(rtc_time_provider.now().unwrap(), sensor.is_high())).await.unwrap_or_else(|_e| {
            error!("Writing on flash memory is impossible");
        });
        Timer::after_millis(100).await;
    }
}



async fn write_on_memory(door_state: DoorDataHandler) -> Result<(), flash::Error> {
    let mut flash_guard = G_FLASH.lock().await;
    let flash_mem = flash_guard.as_mut().unwrap();

    let mut offset = G_OFFSET.lock().await;
    let data = [0xDE, 0xAD, 0xBE, 0xEF,
        door_state.door_state as u8, 
                        door_state.timestamp.hour() as u8, 
                        door_state.timestamp.minute() as u8, 
                        door_state.timestamp.second() as u8]; 

    if *offset >= FLASH_END {
        error!("Flash memory is full, erasing sector...");
        erase_flash_sector(FLASH_START).await?;
        *offset = FLASH_START; // Reset offset to the start of the sector
    }

    match flash_mem.write(*offset, &data).await { 
        Err(e) => return Err(e),
        Ok(_) => {
            info!("Data written in memory");
            *offset += COM_SIZE;
            return Ok(())}, 
    };
}