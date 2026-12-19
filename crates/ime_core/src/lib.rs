mod composition;
mod connection_costs;
mod dictionary;
mod half_width_katakana_table;
mod hiragana_converter;
mod hiragana_table;
mod ime_state;
mod kana_input;
mod kanji_converter;
mod mode_converter;
mod part_of_speech;
mod romaji_input;
mod romaji_table;

pub use ime_settings::{ImeSettings, InputStyle, KanaLayout};
pub use ime_state::ImeState;
pub use ime_state::InputMode;
pub use ime_state::ModeCommand;
pub use kana_input::KanaInput;

/// 埋め込み辞書を事前に読み込み、初回変換時の解析を避ける。
pub fn preload_dictionary() {
    dictionary::Dictionary::embedded();
}
