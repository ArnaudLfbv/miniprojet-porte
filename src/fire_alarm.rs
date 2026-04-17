use embassy_stm32::{exti::ExtiInput, gpio::Output, timer::simple_pwm::SimplePwm, time::Hertz};
use embassy_stm32::mode;
use embassy_sync::{mutex::Mutex, blocking_mutex::raw::ThreadModeRawMutex};
use embassy_time::Timer;

// Test alarm global variable
pub static G_TEST_ALARM: Mutex<ThreadModeRawMutex, bool> = Mutex::new(false);

pub async fn toggle_test_alarm() {
    let mut test_alarm_guard = G_TEST_ALARM.lock().await;
    *test_alarm_guard = !*test_alarm_guard;
}

enum BuzzState {
    On,
    Off,
}

// Fire alarm task.
#[embassy_executor::task] 
pub async fn fire_alarm_task(flame_sensor: ExtiInput<'static, mode::Async>, mut pwm: SimplePwm<'static, embassy_stm32::peripherals::TIM4>, mut led_pin: Output<'static>) -> ! {
    loop {
        if flame_sensor.is_high() || *G_TEST_ALARM.lock().await == true {
            defmt::info!("Flame detected! Activating fire alarm...");
            led_pin.set_high();
            pwm = toggle_buzzer(pwm, BuzzState::On).await;
            pwm.set_frequency(Hertz(415));
            Timer::after_millis(100).await;
            pwm.set_frequency(Hertz(329));
            Timer::after_millis(400).await;
            led_pin.set_low();
            pwm.set_frequency(Hertz(415));
            Timer::after_millis(100).await;
            pwm.set_frequency(Hertz(329));
            Timer::after_millis(400).await;
        } else {
            pwm = toggle_buzzer(pwm, BuzzState::Off).await;
        }
        Timer::after_secs(1).await;
    }
}

async fn toggle_buzzer(mut pwm: SimplePwm<'static, embassy_stm32::peripherals::TIM4>, state: BuzzState)  -> SimplePwm<'static, embassy_stm32::peripherals::TIM4> {
    match state {
        BuzzState::On => {
            let mut buzzer = pwm.ch4();
            buzzer.enable();
            buzzer.set_duty_cycle_percent(1);
        }
        BuzzState::Off => {
            let mut buzzer = pwm.ch4();
            buzzer.disable();
        }
    }
    pwm
}