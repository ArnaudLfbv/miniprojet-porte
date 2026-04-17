use embassy_stm32::{exti::ExtiInput, timer::simple_pwm::SimplePwm};
use embassy_stm32::mode;
use embassy_time::Timer;
use defmt::*;

// Test tasks for sensors, buzzer, and laser emitter. These can be used to verify the functionality of each component independently.
#[embassy_executor::task]
pub async fn test_sensors(mut sensor: ExtiInput<'static, mode::Async>) -> ! {
    loop {
        sensor.wait_for_falling_edge().await;
        info!("Sensor state changed: {} (supposed being low)", sensor.is_high());
        sensor.wait_for_rising_edge().await;
         info!("Sensor state changed: {} (supposed being high)", sensor.is_high());
    }
}

#[embassy_executor::task]
pub async fn test_buzzer(mut pwm: SimplePwm<'static, embassy_stm32::peripherals::TIM3>) -> ! {
    let mut buzzer = pwm.ch1();


    loop {
        buzzer.enable();
        buzzer.set_duty_cycle_percent(0);
        //pwm.set_frequency(freq);
        Timer::after_secs(1).await;
        buzzer.disable();
        buzzer.enable();
        buzzer.set_duty_cycle(0);
        Timer::after_secs(1).await;
        buzzer.disable();

    }
}

#[embassy_executor::task]
pub async fn test_laser_emit(mut input: ExtiInput<'static, mode::Async>) -> ! {
    // Laser emitter test code would go here
    loop {
        input.wait_for_falling_edge().await;
        Timer::after_secs(1).await;
        defmt::info!("Laser emitter test task running, waiting for input...");
    }   
}