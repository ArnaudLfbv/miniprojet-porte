use embassy_stm32::{exti::ExtiInput, gpio::Output, timer::simple_pwm::SimplePwm, time::Hertz};
use embassy_stm32::mode;
use embassy_sync::{mutex::Mutex, blocking_mutex::raw::ThreadModeRawMutex};
use embassy_time::Timer;
use defmt::*;

// Test alarm global variable
pub(crate) static G_TEST_ALARM: Mutex<ThreadModeRawMutex, bool> = Mutex::new(false);

pub async fn toggle_test_alarm() {
    let mut test_alarm_guard = G_TEST_ALARM.lock().await;
    *test_alarm_guard = !*test_alarm_guard;
}

// Fire alarm task.
#[embassy_executor::task] 
pub async fn fire_alarm_task(mut flame_sensor: ExtiInput<'static, mode::Async>, mut pwm: SimplePwm<'static, embassy_stm32::peripherals::TIM4>, led_pin: Output<'static>) -> ! {
    loop {
        if flame_sensor.is_high() || *G_TEST_ALARM.lock().await == true {
             defmt::info!("Flame detected! Activating fire alarm...");
            pwm.set_frequency(Hertz(415));
            {
                let mut buzzer = pwm.ch4();
                buzzer.enable();
                buzzer.set_duty_cycle_percent(1);
                Timer::after_millis(100).await;
            }
            pwm.set_frequency(Hertz(329));
            Timer::after_millis(400).await;

        } else {
            let mut buzzer = pwm.ch4();
            buzzer.disable();
        }
        Timer::after_secs(1).await;
    }
}