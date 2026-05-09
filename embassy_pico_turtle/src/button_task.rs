use embassy_futures::select::{self, Either};
use embassy_rp::gpio::Input;
use embassy_time::{Duration, Timer};

use crate::{channels::DisplayCommandChannel, types::{DisplayCommand, DisplayMode, State}};


const DISPLAY_SLEEP_TIME: Duration = Duration::from_secs(10);


#[embassy_executor::task]
pub async fn button_task(mut button: Input<'static>, commands: &'static DisplayCommandChannel)
{
    let first_mode  = DisplayMode::SensorText(State::OnEnter);
    let mut current = first_mode;
    commands.send(DisplayCommand::Next(current)).await;

    loop
    {
        // Break the loop only when sleep mode
        loop
        {
            match select::select(Timer::after(DISPLAY_SLEEP_TIME), button.wait_for_falling_edge()).await
            {
                Either::First(_)  => 
                {
                    defmt::info!("*BUTTON_TASK: Got to sleep");
                    commands.send(DisplayCommand::Sleep).await;
                    break;
                }
                Either::Second(_) =>
                {
                    defmt::info!("*BUTTON_TASK: Go Next");
                    current = current.next_active();
                    commands.send(DisplayCommand::Next(current)).await;
                    Timer::after_millis(250).await;
                }
            }
        }

        // Wait for Wake Up push!!!
        button.wait_for_falling_edge().await;
        defmt::info!("*BUTTON_TASK: Wake up!");
        commands.send(DisplayCommand::WakeUp(first_mode)).await;
        Timer::after_millis(100).await;
    }
}   
