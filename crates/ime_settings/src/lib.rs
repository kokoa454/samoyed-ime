pub mod assets;
pub mod constants;
pub mod drawing;
pub mod message_box;
pub mod model;
mod settings;
mod settings_controls;

pub use model::{ImeSettings, InputStyle, KanaLayout};

/// 設定画面を表示する。
///
/// 戻り値:
/// * `windows::core::Result<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
pub fn run_settings() -> windows::core::Result<()> {
    settings::run_settings()
}
