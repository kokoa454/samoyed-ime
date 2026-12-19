use ime_core::{ImeState, InputMode, InputStyle};

fn kana_state(mode: InputMode) -> ImeState {
    let mut state = ImeState::new();
    state.set_input_style(InputStyle::Kana);
    state.set_input_mode(mode);
    state
}

#[test]
fn dakuten_replaces_base_hiragana() {
    let mut state = kana_state(InputMode::Hiragana);

    state.input_kana_key(0x21, false); // は
    assert_eq!(state.get_display_text(), "は");

    state.input_kana_key(0x1A, false); // 濁点
    assert_eq!(state.get_display_text(), "ば");
}

#[test]
fn handakuten_replaces_base_hiragana() {
    let mut state = kana_state(InputMode::Hiragana);

    state.input_kana_key(0x21, false); // は
    assert_eq!(state.get_display_text(), "は");

    state.input_kana_key(0x1B, false); // 半濁点
    assert_eq!(state.get_display_text(), "ぱ");
}

#[test]
fn dakuten_replaces_base_katakana() {
    let mut state = kana_state(InputMode::FullWidthKatakana);

    state.input_kana_key(0x21, false); // ハ
    assert_eq!(state.get_display_text(), "ハ");

    state.input_kana_key(0x1A, false); // 濁点
    assert_eq!(state.get_display_text(), "バ");
}

#[test]
fn handakuten_replaces_base_katakana() {
    let mut state = kana_state(InputMode::FullWidthKatakana);

    state.input_kana_key(0x21, false); // ハ
    assert_eq!(state.get_display_text(), "ハ");

    state.input_kana_key(0x1B, false); // 半濁点
    assert_eq!(state.get_display_text(), "パ");
}

#[test]
fn dakuten_without_base_appends_mark() {
    let mut state = kana_state(InputMode::Hiragana);

    state.input_kana_key(0x04, false); // あ
    state.input_kana_key(0x1A, false); // 濁点

    assert_eq!(state.get_display_text(), "あ゛");
}

#[test]
fn dakuten_mid_cursor_replaces_char_before_cursor() {
    let mut state = kana_state(InputMode::Hiragana);

    state.input_kana_key(0x14, false); // か
    state.input_kana_key(0x22, false); // き
    state.move_cursor_left(); // か と き の間

    state.input_kana_key(0x1A, false); // 濁点

    assert_eq!(state.get_display_text(), "がき");
}

#[test]
fn handakuten_mid_cursor_replaces_char_before_cursor() {
    let mut state = kana_state(InputMode::Hiragana);

    state.input_kana_key(0x21, false); // は
    state.input_kana_key(0x0C, false); // ほ
    state.move_cursor_left(); // は と ほ の間

    state.input_kana_key(0x1B, false); // 半濁点

    assert_eq!(state.get_display_text(), "ぱほ");
}

#[test]
fn dakuten_mid_cursor_replaces_char_katakana() {
    let mut state = kana_state(InputMode::FullWidthKatakana);

    state.input_kana_key(0x14, false); // カ
    state.input_kana_key(0x22, false); // キ
    state.move_cursor_left();

    state.input_kana_key(0x1A, false); // 濁点

    assert_eq!(state.get_display_text(), "ガキ");
}
