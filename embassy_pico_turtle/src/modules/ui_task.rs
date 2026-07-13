use embassy_futures::select::{self, Either};
use embassy_rp::gpio::Input;
use embassy_time::{Duration, Timer};

use crate::modules::{channels::DisplayCommandSignal, types::{DisplayCommand, DisplayMode, DisplayState}};


const DISPLAY_SLEEP_TIME: Duration = Duration::from_secs(15);
const DEBOUNCE_DELAY: Duration     = Duration::from_millis(200);
const FIRST_MODE: DisplayMode      = DisplayMode::SensorText(DisplayState::OnEnter);


#[embassy_executor::task]
pub async fn ui_button_task(mut button: Input<'static>, commands: &'static DisplayCommandSignal)
{
    defmt::info!("*BUTTON_TASK: START");

    let mut current = FIRST_MODE;
    commands.signal(DisplayCommand::Next(current));

    loop
    {
        // Break inner loop only when sleep mode
        loop
        {
            match select::select(Timer::after(DISPLAY_SLEEP_TIME), button.wait_for_falling_edge()).await
            {
                Either::First(_)  => 
                {
                    current = DisplayMode::Sleeping;
                    defmt::info!("*BUTTON_TASK: {}", current);
                    commands.signal(DisplayCommand::Sleep);
                    break;
                }
                Either::Second(_) =>
                {
                    // defmt::info!("*BUTTON_TASK: Go Next {}");
                    current = current.next_active();
                    defmt::info!("*BUTTON_TASK: Go Next: {}", current);
                    commands.signal(DisplayCommand::Next(current));
                    Timer::after(DEBOUNCE_DELAY).await;
                }
            }
        }

        // Wait for Wake Up push!!!
        current = current.next_active();

        button.wait_for_falling_edge().await;
                
        defmt::info!("*BUTTON_TASK: Wake up: {}", current);
        commands.signal(DisplayCommand::WakeUp(current));
        Timer::after(DEBOUNCE_DELAY).await;
    }
}   
