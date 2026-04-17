use embassy_sync::{mutex::Mutex, blocking_mutex::raw::ThreadModeRawMutex};
use embassy_stm32::{exti::ExtiInput, mode};
use embassy_futures::select::{self, select};
use embassy_time::{Duration, with_timeout};
use defmt::*;

// Entries number global variable
pub static G_ENTRIES_NUM: Mutex<ThreadModeRawMutex, u32> = Mutex::new(0);

enum EntryState {
    Idle,
    SensorA,
    SensorB,
}

#[embassy_executor::task]
pub async fn update_number_of_entries(mut a_detection: ExtiInput<'static, mode::Async>, mut b_detection: ExtiInput<'static, mode::Async>) {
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