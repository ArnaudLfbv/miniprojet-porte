#![no_std]
#![no_main]

use core::fmt::Write;

use embassy_executor::Spawner;
use embassy_stm32::{exti::{self, ExtiInput}, flash::{self, Flash}, gpio::{Level, Output, OutputType, Pull, Speed}, rtc::{self, DateTime, Rtc, RtcTimeProvider}, time::{Hertz, hz, khz}, timer::{self, low_level::CountingMode, one_pulse::Ext, simple_pwm::PwmPin}, usart::{UartRx, UartTx}};
use embassy_stm32::{bind_interrupts, interrupt};
use embassy_stm32::usart::{self, Uart};
use embassy_stm32::dma;
use embassy_stm32::timer::simple_pwm::SimplePwm;
use embassy_stm32::mode;
use embassy_sync::{mutex::Mutex, blocking_mutex::raw::ThreadModeRawMutex};
use embassy_time::*;
use embassy_futures::{self, select::{self, select}};

use defmt::*;
use {defmt_rtt as _, panic_probe as _};

mod fire_alarm;
use crate::fire_alarm::*;
mod test_sensors;
use crate::test_sensors::*;

// Flash memory global variables
pub static G_FLASH: Mutex<ThreadModeRawMutex, Option<Flash>> = Mutex::new(None);
pub static G_OFFSET: Mutex<ThreadModeRawMutex, u32> = Mutex::new(0x00010000);

// Constants for UART configuration
const LOG_TYPE: LoggerType = LoggerType::UartLogger; // Change to LoggerType::UartLogger to use UART logging 

// Flash memory configuration
const FLASH_START: u32 = 0x0001_0000; // Start of the flash sector to use
const FLASH_END: u32 = 0x0002_0000;   // End of the flash sector to use
const COM_SIZE: u32 = 16; // 4 bytes for signature + 1 byte for door state + 3 bytes for time (hour, minute, second) + 8 bytes padding

// UART global variable
static G_UART: Mutex<ThreadModeRawMutex, Option<Uart<'static, mode::Async>>> = Mutex::new(None);

// Real Time Clock (RTC) global variables
static G_RTC: Mutex<ThreadModeRawMutex, Option<RtcTimeProvider>> = Mutex::new(None);
static G_RTC_DEV: Mutex<ThreadModeRawMutex, Option<Rtc>> = Mutex::new(None);

// Entries number global variable
static G_ENTRIES_NUM: Mutex<ThreadModeRawMutex, u32> = Mutex::new(0);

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
    spawner.spawn(get_datas_task(button).unwrap());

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
    spawner.spawn(update_number_of_entries(a_detection, b_detection).unwrap());

    // Fire alarm task.
    let flame_sensor_pin = p.PA2;
    let alarm_led_pin = p.PD14;
    let buzzer_pin = p.PB9;
    let pwm_pin = PwmPin::new(buzzer_pin, OutputType::PushPull);
    let pwm = SimplePwm::new(p.TIM4, None, None, None, Some(pwm_pin), Hertz(440), CountingMode::EdgeAlignedUp);
    let flame_sensor = ExtiInput::new(flame_sensor_pin, p.EXTI2, Pull::Down, Irqs);
    let alarm_led = Output::new(alarm_led_pin, Level::Low, Speed::Medium);
    spawner.spawn(fire_alarm_task(flame_sensor, pwm, alarm_led).unwrap());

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

async fn set_offset() {
    let local_offset =  find_last_offset().await.unwrap_or_else(|_e| {
        error!("Finding last offset is impossible");
        0x00010000
    });
    let mut offset = G_OFFSET.lock().await;
    *offset = local_offset;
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

enum EntryState {
    Idle,
    SensorA,
    SensorB,
}

#[embassy_executor::task]
async fn update_number_of_entries(mut a_detection: ExtiInput<'static, mode::Async>, mut b_detection: ExtiInput<'static, mode::Async>) {
    let mut state = EntryState::Idle;
    
    loop {
        match state {
            EntryState::Idle => {
                match select(a_detection.wait_for_rising_edge(), b_detection.wait_for_rising_edge()).await {
                    select::Either::First(_) => {
                        state = EntryState::SensorA;
                        info!("Sensor A triggered, waiting for Sensor B...");
                    }
                    select::Either::Second(_) => {
                        state = EntryState::SensorB;
                        info!("Sensor B triggered, waiting for Sensor A...");
                    }
                }
            },
            EntryState::SensorA => {
                 match with_timeout(Duration::from_secs(5), b_detection.wait_for_rising_edge()).await {
                    Ok(_) => {
                        let mut entries_num_guard = G_ENTRIES_NUM.lock().await;
                        *entries_num_guard += 1;
                        info!("Number of entries updated: {}", *entries_num_guard);
                    },
                    Err(_) => info!("Timeout waiting for Sensor B, entry not counted"),
                };
                state = EntryState::Idle;
            },
            EntryState::SensorB => {
                match with_timeout(Duration::from_secs(5), a_detection.wait_for_rising_edge()).await {
                    Ok(_) => {
                        let mut entries_num_guard = G_ENTRIES_NUM.lock().await;
                        if *entries_num_guard > 0 {
                            *entries_num_guard -= 1;
                            info!("Number of entries updated: {}", *entries_num_guard);
                        } else {
                            info!("Number of entries is already zero, cannot decrement");
                        }
                    },
                    Err(_) => info!("Timeout waiting for Sensor A, exit not counted"),
                };
                state = EntryState::Idle;
            },
        }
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

enum LoggerType{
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
            LoggerType::DefmtLogger => defmt_logger_fn(&mut button).await,
            LoggerType::UartLogger => uart_logger_fn().await,
        }
    }
}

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

pub async fn uart_logger_fn() -> (){
    let mut uart_guard = G_UART.lock().await;
    let uart = uart_guard.as_mut().unwrap();
    defmt::info!("UART Logger Task started");

    let cmd = "read_all".as_bytes();

    let mut buffer = [0; 64 as usize];
    let read_len = match uart.read_until_idle(&mut buffer).await {
        Ok(n) => n,
        Err(e) => {
            defmt::info!("UART read error: {:?}", e);
            return;
        }
    };

    match buffer {
        cmd if read_len >= "read_all".as_bytes().len() && buffer[.."read_all".as_bytes().len()] == "read_all".as_bytes()[..] => {
            defmt::info!("Received command to read all data from flash");
            get_datas_cmd(uart).await;
        },
        cmd if read_len >= "get_entries_num".as_bytes().len() && buffer[.."get_entries_num".as_bytes().len()] == "get_entries_num".as_bytes()[..] => {
            defmt::info!("Received command to get number of entries");
            get_number_of_entries_cmd(uart).await;
        },
        cmd if read_len >= "get_rtc_time".as_bytes().len() && buffer[.."get_rtc_time".as_bytes().len()] == "get_rtc_time".as_bytes()[..] => {
            defmt::info!("Received command to get current RTC time");
            get_rtc_time_cmd(uart).await;
        },
        cmd if read_len >= "get_last_data".as_bytes().len() && buffer[.."get_last_data".as_bytes().len()] == "get_last_data".as_bytes()[..] => {
            defmt::info!("Received command to get last data entry");
            get_last_data_cmd(uart).await;
        },
        cmd if read_len >= "test_alarm".as_bytes().len() && buffer[.."test_alarm".as_bytes().len()] == "test_alarm".as_bytes()[..] => {
            defmt::info!("Received command to toggle test alarm");
            toggle_test_alarm().await;
        },
        _ => {
            defmt::info!("Received unknown command: {:?}", &buffer[..read_len]);
            return;
        }
    }
}

pub async fn get_number_of_entries_cmd(uart: &mut Uart<'static, mode::Async>) {
    // let guard = G_UART.lock().await;
    // let uart = guard.as_ref().unwrap();

    
    let entries_num_guard = G_ENTRIES_NUM.lock().await;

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
    // let mut uart_guard = G_UART.lock().await;
    // let uart = uart_guard.as_mut().unwrap();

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





// Flash memory management functions. 
// These functions handle the writing of data to flash memory, erasing sectors when necessary, and finding the last written offset in flash memory.
async fn erase_flash_sector(start_offset: u32) -> Result<(), flash::Error> {
    let mut flash_guard = G_FLASH.lock().await;
    let flash = flash_guard.as_mut().unwrap();

    // Choose sector size based on flash bank1 layout for this STM32 device.
    // Offsets are relative to FLASH base, not absolute addresses.
    let sector_size = if start_offset < 0x0001_0000 {
        16 * 1024
    } else if start_offset < 0x0002_0000 {
        64 * 1024
    } else if start_offset < 0x0008_0000 {
        128 * 1024
    } else {
        return Err(flash::Error::Unaligned);
    };

    let end_offset = start_offset + sector_size;
    info!("Erasing flash sector from {:#08x} to {:#08x}", start_offset, end_offset);
    flash.erase(start_offset, end_offset).await
}

async fn find_last_offset() -> Result<u32, flash::Error> {
    info!("Finding last offset in flash memory...");
    let mut flash_guard = G_FLASH.lock().await;
    let flash = flash_guard.as_mut().unwrap();

    let mut offset = 0x0001_0000; // Start of the sector to check
    while offset < 0x0002_0000 { // End of the sector
        let mut buffer: [u8; 4] = [0; 4];
        flash.blocking_read(offset, &mut buffer).unwrap();
        defmt::info!("Checking offset {:#08x}: read signature = {:#08x}", offset, buffer[0] as u32 | (buffer[1] as u32) << 8 | (buffer[2] as u32) << 16 | (buffer[3] as u32) << 24);
        if buffer != [0xde, 0xad, 0xbe, 0xef] { // Signature not found, this is the first empty slot
            return Ok(offset);
        }
        offset += COM_SIZE;
    }
    info!("Flash sector full, erasing entire sector");
    flash.erase(FLASH_START, FLASH_END).await?;
    Ok(FLASH_START)
}