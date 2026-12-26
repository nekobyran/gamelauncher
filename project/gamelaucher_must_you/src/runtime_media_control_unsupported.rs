use crate::runtime_overlay::{RuntimeAudioState, RuntimeBrightnessState};

#[derive(Default)]
pub struct RuntimeMediaControl;

impl RuntimeMediaControl {
    pub fn read_audio(&self, process_id: u32) -> Result<RuntimeAudioState, String> {
        Ok(RuntimeAudioState {
            process_id,
            reason: "当前平台尚未接入运行时音频控制。".into(),
            ..RuntimeAudioState::default()
        })
    }

    pub fn set_audio_volume(
        &mut self,
        _process_id: u32,
        _volume: f64,
    ) -> Result<RuntimeAudioState, String> {
        Err("当前平台尚未接入运行时音频控制。".into())
    }

    pub fn read_brightness(&self, _game_window: isize) -> Result<RuntimeBrightnessState, String> {
        Ok(RuntimeBrightnessState {
            reason: "当前平台尚未接入运行时亮度控制。".into(),
            ..RuntimeBrightnessState::default()
        })
    }

    pub fn set_brightness(
        &mut self,
        _game_window: isize,
        _brightness: f64,
    ) -> Result<RuntimeBrightnessState, String> {
        Err("当前平台尚未接入运行时亮度控制。".into())
    }

    pub fn restore_all(&mut self) -> Result<(), String> {
        Ok(())
    }
}
