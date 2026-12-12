use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{LPARAM, WPARAM};
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetKeyState, GetKeyboardLayout, GetKeyboardState, ToUnicodeEx, VK_BACK, VK_CAPITAL, VK_CONTROL,
    VK_DBE_ALPHANUMERIC, VK_DBE_HIRAGANA, VK_DBE_KATAKANA, VK_DELETE, VK_DOWN, VK_END, VK_ESCAPE,
    VK_F6, VK_F7, VK_F8, VK_F9, VK_F10, VK_HOME, VK_KANA, VK_KANJI, VK_LEFT, VK_LWIN, VK_MENU,
    VK_NONCONVERT, VK_OEM_AUTO, VK_OEM_ENLW, VK_RETURN, VK_RIGHT, VK_RWIN, VK_SHIFT, VK_SPACE,
    VK_UP,
};
use windows::Win32::UI::TextServices::{ITfContext, ITfKeyEventSink, ITfKeyEventSink_Impl};
use windows::core::{BOOL, GUID, Ref, Result as WinResult, implement};

use crate::edit_session::EditAction;
use crate::logging::log;
use crate::text_input_processor::SharedState;
use ime_core::{InputMode, ModeCommand};

/// キーイベントを受け取るTSF Sink
#[implement(ITfKeyEventSink)]
pub struct KeyEventSink {
    state: Arc<Mutex<SharedState>>,      // IMEの状態
    last_toggle: Mutex<Option<Instant>>, // 前回トグルした時刻
}

impl KeyEventSink {
    /// コンストラクタ
    pub fn new(state: Arc<Mutex<SharedState>>) -> Self {
        Self {
            state,
            last_toggle: Mutex::new(None),
        }
    }

    /// 直近のトグルから十分な時間が経っていれば true を返し、記録を更新する。
    ///
    /// 戻り値:
    /// * `true`: 十分な時間が経過している場合
    /// * `false`: 十分な時間が経過していない場合
    fn should_toggle_now(&self) -> bool {
        const DEBOUNCE: Duration = Duration::from_millis(150);
        let mut last = self.last_toggle.lock().unwrap();
        let now = Instant::now();

        match *last {
            Some(prev) if now.duration_since(prev) < DEBOUNCE => false,
            _ => {
                *last = Some(now);
                true
            }
        }
    }

    /// 現在のIME状態から、キーに対応するEditActionを取得する。
    ///
    /// 引数:
    /// * `vk`: Virtual Key code
    /// * `lparam`: キーイベントのLPARAM
    /// * `source`: 呼び出し元の識別子（デバッグ用）
    ///
    /// 戻り値:
    /// * `Some(EditAction)`: IMEが処理するキーの場合
    /// * `None`: IMEが処理しないキーの場合
    fn get_key_action(&self, vk: u16, lparam: LPARAM) -> Option<EditAction> {
        self.get_key_action_with_modifiers(vk, lparam, ModifierKeyState::current())
    }

    /// 現在のIME状態から、キーに対応するEditActionを取得する。
    ///
    /// 引数:
    /// * `vk`: Virtual Key code
    /// * `lparam`: キーイベントのLPARAM
    /// * `modifiers`: モディファイアーキーの状態
    ///
    /// 戻り値:
    /// * `Some(EditAction)`: IMEが処理するキーの場合
    /// * `None`: IMEが処理しないキーの場合
    fn get_key_action_with_modifiers(
        &self,
        vk: u16,
        lparam: LPARAM,
        modifiers: ModifierKeyState,
    ) -> Option<EditAction> {
        if modifiers.has_non_shift_blocking() {
            return None;
        }

        let state = self.state.lock().unwrap();

        // IMEがOFFの場合は、何もしない
        if !state.is_open {
            return None;
        }

        let ime_state = &state.ime_state;

        // EscはIMEの状態に応じて処理を分ける
        // 辞書候補の選択中なら元の読みへ戻し、通常の未確定入力中ならClearで入力を消す
        if !modifiers.shift && vk == VK_ESCAPE.0 && ime_state.has_active_input() {
            if ime_state.get_dictionary_candidate_index().is_some() {
                return Some(EditAction::CancelDictionaryConversion);
            }

            return Some(EditAction::Clear);
        }

        // 辞書候補の選択中は、上下矢印を候補移動に割り当てる
        if !modifiers.shift {
            if let Some(action) = route_candidate_navigation_key(
                vk,
                ime_state.get_dictionary_candidate_index().is_some(),
            ) {
                return Some(action);
            }

            if ime_state.has_dictionary_conversion() {
                if let Some(action) = route_dictionary_segment_navigation_key(vk, true) {
                    return Some(action);
                }
            }
        } else if ime_state.has_dictionary_conversion() {
            if let Some(action) = route_dictionary_bunsetsu_resize_key(vk) {
                return Some(action);
            }
        }

        if modifiers.shift {
            if vk == VK_SPACE.0 {
                return Some(EditAction::InputSpace(true));
            }

            if vk == VK_LEFT.0 || vk == VK_RIGHT.0 {
                return route_edit_key(vk, state.is_open, ime_state.has_active_input());
            }

            let ch = vk_to_input_char(vk, lparam, modifiers)?;
            return route_shifted_character_input(ch, ime_state);
        }

        // モード遷移キーをチェック
        if let Some(action) = route_edit_key(vk, state.is_open, ime_state.has_active_input()) {
            return Some(action);
        }

        // スペースキー（Shiftの有無に応じて全角/半角スペースを入力）
        if vk == VK_SPACE.0 {
            return Some(EditAction::InputSpace(modifiers.shift));
        }

        // 文字入力
        if let Some(ch) = vk_to_input_char(vk, lparam, modifiers) {
            if ime_state.can_input_char(ch) {
                return Some(route_character_input(
                    ch,
                    modifiers.shift,
                    ime_state.get_input_mode(),
                    ime_state.is_temporary_ascii_input(),
                ));
            }
        }

        None
    }

    /// IMEの開閉状態を切り替える。
    ///
    /// 引数:
    /// * `pic`: Context
    /// * `target_mode`: 開く際に設定する入力モード
    fn toggle_open(&self, pic: Ref<'_, ITfContext>, target_mode: Option<InputMode>) {
        let target = {
            let state = self.state.lock().unwrap();
            !state.is_open
        };

        let Some(context) = pic.as_ref() else {
            // Contextが無い場合はTSFを操作できない
            log("[SamoyedIME] toggle_open: no context, state-only update");
            {
                let mut state = self.state.lock().unwrap();
                state.ime_state.clear();
                state.is_open = target;
                if target {
                    let mode = target_mode.unwrap_or(ime_core::InputMode::Hiragana);
                    state.ime_state.set_input_mode(mode);
                }
            }
            SharedState::notify_lang_bar_update(&self.state);
            return;
        };

        if let Err(e) = SharedState::request_edit_session(
            self.state.clone(),
            context,
            EditAction::SetOpen(target, target_mode),
        ) {
            // EditSessionを要求できなかった場合は状態を変えない
            log(&format!(
                "[SamoyedIME] toggle_open: RequestEditSession failed: {:?}",
                e
            ));
            return;
        }

        SharedState::notify_lang_bar_update(&self.state);
        log(&format!(
            "[SamoyedIME] Toggled is_open={} mode={:?}",
            target, target_mode
        ));
    }
}

/// ITfKeyEventSinkの実装
impl ITfKeyEventSink_Impl for KeyEventSink_Impl {
    /// キーが押されたときに呼ばれる。
    ///
    /// 引数:
    /// * `pic`: Context
    /// * `wparam`: WPARAM
    /// * `lparam`: LPARAM
    ///
    /// 戻り値:
    /// * `Ok(BOOL(0))`: キーを処理しなかった場合
    /// * `Ok(BOOL(1))`: キーを処理した場合
    /// * `Err(E_UNEXPECTED)`: 予期しないエラーが発生した場合
    fn OnKeyDown(
        &self,
        pic: Ref<'_, ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> WinResult<BOOL> {
        let vk = wparam.0 as u16;
        let raw_lparam = lparam.0 as u32;
        let modifiers = ModifierKeyState::current();

        let scan_code = (raw_lparam >> 16) & 0xFF;
        let extended = ((raw_lparam >> 24) & 1) != 0;
        let alt_context = ((raw_lparam >> 29) & 1) != 0;

        log(&format!(
            "[SamoyedIME] OnKeyDown: VK=0x{:02X}, LPARAM=0x{:08X}, Scan=0x{:02X}, Extended={}, AltContext={}, Alt={}, Ctrl={}, Shift={}, LWin={}, RWin={}",
            vk,
            raw_lparam,
            scan_code,
            extended,
            alt_context,
            modifiers.alt,
            modifiers.control,
            modifiers.shift,
            modifiers.left_win,
            modifiers.right_win,
        ));

        if modifiers.is_unmodified() {
            // モード切替キーとIME ONキーの処理
            {
                let state = self.state.lock().unwrap();
                if state.is_open {
                    if let Some(command) = route_mode_key(vk, true, false) {
                        drop(state);
                        let Some(context) = pic.as_ref() else {
                            return Ok(BOOL(1));
                        };
                        if let Err(e) = SharedState::request_edit_session(
                            self.state.clone(),
                            context,
                            EditAction::ApplyModeCommand(command),
                        ) {
                            log(&format!("[SamoyedIME] RequestEditSession failed: {:?}", e));
                            return Ok(BOOL(1));
                        }
                        let mut state = self.state.lock().unwrap();
                        state.eaten_keys.insert(vk);
                        if vk == VK_DBE_ALPHANUMERIC.0 {
                            state.eaten_keys.insert(VK_DBE_HIRAGANA.0);
                        } else if vk == VK_DBE_HIRAGANA.0 {
                            state.eaten_keys.insert(VK_DBE_ALPHANUMERIC.0);
                        }
                        drop(state);

                        SharedState::notify_lang_bar_update(&self.state);
                        return Ok(BOOL(1));
                    }
                } else if let Some(target_mode) = ime_on_target_mode(vk, false) {
                    drop(state);
                    if self.should_toggle_now() {
                        self.toggle_open(pic, Some(target_mode));
                    }

                    let mut state = self.state.lock().unwrap();
                    state.eaten_keys.insert(vk);
                    if vk == VK_DBE_ALPHANUMERIC.0 {
                        state.eaten_keys.insert(VK_DBE_HIRAGANA.0);
                    } else if vk == VK_DBE_HIRAGANA.0 {
                        state.eaten_keys.insert(VK_DBE_ALPHANUMERIC.0);
                    }
                    return Ok(BOOL(1));
                }
            }

            if is_toggle_key(vk) {
                if self.should_toggle_now() {
                    self.toggle_open(pic, None);
                } else {
                    log("[SamoyedIME] Toggle key ignored (debounced)");
                }
                let mut state = self.state.lock().unwrap();
                state.eaten_keys.insert(vk);
                return Ok(BOOL(1));
            }
        }

        let Some(context) = pic.as_ref() else {
            return Ok(BOOL(0));
        };

        let Some(action) = self.get_key_action(vk, lparam) else {
            return Ok(BOOL(0));
        };

        if let Err(e) = SharedState::request_edit_session(self.state.clone(), context, action) {
            log(&format!("[SamoyedIME] RequestEditSession failed: {:?}", e));
            return Ok(BOOL(1));
        }

        let mut state = self.state.lock().unwrap();
        state.eaten_keys.insert(vk);

        Ok(BOOL(1))
    }

    /// キーが離されたときに呼ばれる。
    ///
    /// 引数:
    /// * `pic`: Context
    /// * `wparam`: WPARAM
    /// * `_lparam`: LPARAM
    ///
    /// 戻り値:
    /// * `Ok(BOOL(0))`: キーを処理しなかった場合
    /// * `Ok(BOOL(1))`: キーを処理した場合
    /// * `Err(E_UNEXPECTED)`: 予期しないエラーが発生した場合
    fn OnKeyUp(
        &self,
        _pic: Ref<'_, ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> WinResult<BOOL> {
        let vk = wparam.0 as u16;

        log(&format!("[SamoyedIME] OnKeyUp: VK=0x{:X}", vk));

        // キーが押されたときに処理したキーを削除
        let eaten = {
            let mut state = self.state.lock().unwrap();
            let removed_self = state.eaten_keys.remove(&vk);
            let removed_pair = if vk == VK_DBE_ALPHANUMERIC.0 {
                state.eaten_keys.remove(&VK_DBE_HIRAGANA.0)
            } else if vk == VK_DBE_HIRAGANA.0 {
                state.eaten_keys.remove(&VK_DBE_ALPHANUMERIC.0)
            } else {
                false
            };
            removed_self || removed_pair
        };

        if eaten {
            return Ok(BOOL(1));
        }

        let modifiers = ModifierKeyState::current();
        if modifiers.is_unmodified()
            && (is_toggle_key(vk)
                || is_ime_on_key(vk, false)
                || route_mode_key(vk, true, false).is_some())
        {
            return Ok(BOOL(1));
        }

        Ok(BOOL(0))
    }

    /// キーがIMEによって処理されるかをテストする。
    ///
    /// 引数:
    /// * `_pic`: Context
    /// * `wparam`: WPARAM
    /// * `lparam`: LPARAM
    ///
    /// 戻り値:
    /// * `Ok(BOOL(0))`: キーを処理しなかった場合
    /// * `Ok(BOOL(1))`: キーを処理した場合
    /// * `Err(E_UNEXPECTED)`: 予期しないエラーが発生した場合
    fn OnTestKeyDown(
        &self,
        _pic: Ref<'_, ITfContext>,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> WinResult<BOOL> {
        let vk = wparam.0 as u16;

        log(&format!("[SamoyedIME] OnTestKeyDown: VK=0x{:X}", vk));

        let modifiers = ModifierKeyState::current();
        if modifiers.is_unmodified() && is_toggle_key(vk) {
            return Ok(BOOL(1));
        }

        if modifiers.is_unmodified() {
            let state = self.state.lock().unwrap();
            if state.is_open && route_mode_key(vk, true, false).is_some() {
                return Ok(BOOL(1));
            } else if !state.is_open && is_ime_on_key(vk, false) {
                return Ok(BOOL(1));
            }
        }

        if self.get_key_action(vk, lparam).is_some() {
            return Ok(BOOL(1));
        }

        Ok(BOOL(0))
    }

    /// KeyUpの処理対象かをテストする。
    ///
    /// 引数:
    /// * `_pic`: Context
    /// * `wparam`: WPARAM
    /// * `_lparam`: LPARAM
    ///
    /// 戻り値:
    /// * `Ok(BOOL(0))`: キーを処理しなかった場合
    /// * `Ok(BOOL(1))`: キーを処理した場合
    /// * `Err(E_UNEXPECTED)`: 予期しないエラーが発生した場合
    fn OnTestKeyUp(
        &self,
        _pic: Ref<'_, ITfContext>,
        wparam: WPARAM,
        _lparam: LPARAM,
    ) -> WinResult<BOOL> {
        let vk = wparam.0 as u16;

        let is_eaten = {
            let state = self.state.lock().unwrap();

            state.eaten_keys.contains(&vk)
                || (vk == VK_DBE_ALPHANUMERIC.0 && state.eaten_keys.contains(&VK_DBE_HIRAGANA.0))
                || (vk == VK_DBE_HIRAGANA.0 && state.eaten_keys.contains(&VK_DBE_ALPHANUMERIC.0))
        };

        if is_eaten {
            return Ok(BOOL(1));
        }

        let modifiers = ModifierKeyState::current();

        if modifiers.is_unmodified()
            && (is_toggle_key(vk)
                || is_ime_on_key(vk, false)
                || route_mode_key(vk, true, false).is_some())
        {
            return Ok(BOOL(1));
        }

        Ok(BOOL(0))
    }

    /// Preserved Keyが押されたときに呼ばれる。
    ///
    /// 引数:
    /// * `_pic`: Context
    /// * `_rguid`: Preserved KeyのGUID
    ///
    /// 戻り値:
    /// * `Ok(BOOL(0))`: キーを処理しなかった場合
    /// * `Ok(BOOL(1))`: キーを処理した場合
    /// * `Err(E_UNEXPECTED)`: 予期しないエラーが発生した場合
    fn OnPreservedKey(&self, _pic: Ref<'_, ITfContext>, _rguid: *const GUID) -> WinResult<BOOL> {
        Ok(BOOL(0))
    }

    /// フォーカスが変更されたときに呼ばれる。
    ///
    /// 引数:
    /// * `_fforeground`: TRUEならフォアグラウンド、FALSEならバックグラウンド
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_UNEXPECTED)`: 失敗した場合
    fn OnSetFocus(&self, _fforeground: BOOL) -> WinResult<()> {
        Ok(())
    }
}

/// キーボードの修飾キー状態。
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
struct ModifierKeyState {
    alt: bool,       // Altキーが押下されているか
    control: bool,   // Ctrlキーが押下されているか
    shift: bool,     // Shiftキーが押下されているか
    left_win: bool,  // 左Windowsキーが押下されているか
    right_win: bool, // 右Windowsキーが押下されているか
}

impl ModifierKeyState {
    /// Windows APIから現在の修飾キー状態を取得する。
    fn current() -> Self {
        unsafe {
            Self {
                alt: GetKeyState(VK_MENU.0 as i32) < 0,
                control: GetKeyState(VK_CONTROL.0 as i32) < 0,
                shift: GetKeyState(VK_SHIFT.0 as i32) < 0,
                left_win: GetKeyState(VK_LWIN.0 as i32) < 0,
                right_win: GetKeyState(VK_RWIN.0 as i32) < 0,
            }
        }
    }

    /// Shift以外の修飾キーが押下されているかを判定する。
    ///
    /// 戻り値:
    /// * `true`: Shift以外の修飾キーが押下されている場合
    /// * `false`: それ以外の場合
    fn has_non_shift_blocking(self) -> bool {
        self.control || self.alt || self.left_win || self.right_win
    }

    /// いずれかの修飾キーが押下されているかを判定する。
    ///
    /// 戻り値:
    /// * `true`: いずれかの修飾キーが押下されている場合
    /// * `false`: それ以外の場合
    fn has_blocking(self) -> bool {
        self.has_non_shift_blocking() || self.shift
    }

    fn is_unmodified(self) -> bool {
        !self.has_blocking()
    }
}

/// Virtual Key codeから実際の入力文字へ変換する。
///
/// 引数:
/// * `vk`: Virtual Key code
/// * `lparam`: キーイベントのLPARAM
/// * `modifiers`: 修飾キー状態
///
/// 戻り値:
/// * `Some(char)`: 変換できた入力文字
/// * `None`: IMEで処理しないキーの場合
fn vk_to_input_char(vk: u16, lparam: LPARAM, modifiers: ModifierKeyState) -> Option<char> {
    // Ctrl / Alt / Windowsキーとの組み合わせはIMEで処理しない
    if modifiers.has_non_shift_blocking() {
        return None;
    }

    let mut keyboard_state = [0u8; 256];

    unsafe {
        if GetKeyboardState(&mut keyboard_state).is_err() {
            return None;
        }

        keyboard_state[VK_SHIFT.0 as usize] =
            (keyboard_state[VK_SHIFT.0 as usize] & 0x01) | if modifiers.shift { 0x80 } else { 0 };

        keyboard_state[VK_CONTROL.0 as usize] = (keyboard_state[VK_CONTROL.0 as usize] & 0x01)
            | if modifiers.control { 0x80 } else { 0 };

        keyboard_state[VK_MENU.0 as usize] =
            (keyboard_state[VK_MENU.0 as usize] & 0x01) | if modifiers.alt { 0x80 } else { 0 };
    }

    // キーイベントのLPARAMからスキャンコードを取得
    let scan_code = ((lparam.0 >> 16) & 0xFF) as u32;

    // 現在のキーボードレイアウトを取得
    let keyboard_layout = unsafe { GetKeyboardLayout(0) };

    let mut buffer = [0u16; 8];

    let result = unsafe {
        ToUnicodeEx(
            vk as u32,
            scan_code,
            &keyboard_state,
            &mut buffer,
            0x0004,
            Some(keyboard_layout),
        )
    };

    if result <= 0 {
        return None;
    }

    let units = &buffer[..(result as usize).min(buffer.len())];

    let text = String::from_utf16_lossy(units);

    let mut chars = text.chars();

    let mut ch = chars.next()?;

    // Backspaceなどの制御文字は、通常の文字入力として扱わない。
    if ch.is_control() {
        return None;
    }

    // 1回のキー入力で複数文字が返る場合は処理しない
    if chars.next().is_some() {
        return None;
    }
    // Shift+英字は小文字に変換してIMEに渡す
    if ch.is_ascii_alphabetic() && !modifiers.shift {
        ch = ch.to_ascii_lowercase();
    }

    Some(ch)
}

/// IMEの開閉を切り替えるキーかどうかを判定する。
///
/// 引数:
/// * `vk`: Virtual Key code
///
/// 戻り値:
/// * `true`: IMEの開閉を切り替えるキーの場合
/// * `false`: IMEの開閉を切り替えないキーの場合
fn is_toggle_key(vk: u16) -> bool {
    vk == VK_KANJI.0 || vk == VK_OEM_AUTO.0 || vk == VK_OEM_ENLW.0
}

/// キーをIMEが処理すべきかを判定する。
///
/// 引数:
/// * `vk`: Virtual Key code
/// * `is_open`: IMEがONかどうか
/// * `has_active_input`: 未確定文字列または未変換ローマ字があるか
///
/// 戻り値:
/// * `Some(EditAction)`: IMEが処理するキーの場合
/// * `None`: アプリへ渡すキーの場合
pub(crate) fn route_edit_key(vk: u16, is_open: bool, has_active_input: bool) -> Option<EditAction> {
    // IMEがOFFのときは何もしない
    if !is_open {
        return None;
    }

    // 未確定文字列が無いときはアプリの操作を邪魔しない
    if !has_active_input {
        return None;
    }

    // 未確定文字列がある間は、編集キーをアプリへ渡してはならない
    match vk {
        x if x == VK_BACK.0 => Some(EditAction::Backspace),
        x if x == VK_DELETE.0 => Some(EditAction::Delete),
        x if x == VK_LEFT.0 => Some(EditAction::MoveCursorLeft),
        x if x == VK_RIGHT.0 => Some(EditAction::MoveCursorRight),
        x if x == VK_HOME.0 => Some(EditAction::MoveCursorToHead),
        x if x == VK_END.0 => Some(EditAction::MoveCursorToTail),
        x if x == VK_RETURN.0 => Some(EditAction::Commit),
        x if x == VK_ESCAPE.0 => Some(EditAction::Clear),
        x if x == VK_F6.0 => Some(EditAction::ConvertComposition(
            ime_core::InputMode::Hiragana,
        )),
        x if x == VK_F7.0 => Some(EditAction::ConvertComposition(
            ime_core::InputMode::FullWidthKatakana,
        )),
        x if x == VK_F8.0 => Some(EditAction::ConvertComposition(
            ime_core::InputMode::HalfWidthKatakana,
        )),
        x if x == VK_F9.0 => Some(EditAction::ConvertComposition(
            ime_core::InputMode::FullWidthAlphanumeric,
        )),
        x if x == VK_F10.0 => Some(EditAction::ConvertComposition(
            ime_core::InputMode::HalfWidthAlphanumeric,
        )),
        _ => None,
    }
}

/// 辞書候補の選択中に、候補移動キーをEditActionへ変換する。
///
/// 引数:
/// * `vk`: Virtual Key code
/// * `has_dictionary_candidates`: 辞書候補を選択中かどうか
///
/// 戻り値:
/// * `Some(EditAction)`: 候補移動キーの場合
/// * `None`: 候補移動キーではない場合
pub(crate) fn route_candidate_navigation_key(
    vk: u16,
    has_dictionary_candidates: bool,
) -> Option<EditAction> {
    if !has_dictionary_candidates {
        return None;
    }

    match vk {
        x if x == VK_UP.0 => Some(EditAction::MoveCandidatePrevious),
        x if x == VK_DOWN.0 => Some(EditAction::MoveCandidateNext),
        _ => None,
    }
}

/// Viterbi変換中に、左右矢印を文節移動アクションへ変換する。
///
/// 引数:
/// * `vk`: Virtual Key code
/// * `has_dictionary_conversion`: Viterbi変換中かどうか
///
/// 戻り値:
/// * `Some(EditAction)`: 文節移動キーの場合
/// * `None`: 文節移動キーではない場合
pub(crate) fn route_dictionary_segment_navigation_key(
    vk: u16,
    has_dictionary_conversion: bool,
) -> Option<EditAction> {
    if !has_dictionary_conversion {
        return None;
    }

    match vk {
        x if x == VK_LEFT.0 => Some(EditAction::MoveDictionarySegmentPrevious),
        x if x == VK_RIGHT.0 => Some(EditAction::MoveDictionarySegmentNext),
        _ => None,
    }
}

/// Shift+左右矢印を文節の伸縮アクションへ変換する。
///
/// 引数:
/// * `vk`: Virtual Key code
///
/// 戻り値:
/// * `Some(EditAction)`: 文節の伸縮アクション
/// * `None`: 文節の伸縮アクションではない場合
pub(crate) fn route_dictionary_bunsetsu_resize_key(vk: u16) -> Option<EditAction> {
    match vk {
        x if x == VK_LEFT.0 => Some(EditAction::ShrinkDictionaryBunsetsu),
        x if x == VK_RIGHT.0 => Some(EditAction::ExpandDictionaryBunsetsu),
        _ => None,
    }
}

/// 文字入力をEditActionへ変換する。
///
/// 引数:
/// * `ch`: 入力文字
/// * `is_shift`: Shiftが押されているかどうか
/// * `input_mode`: 現在の入力モード
/// * `is_temporary_ascii`: 一時英字入力中かどうか
///
/// 戻り値:
/// * `EditAction`: 文字入力に対応するアクション
pub(crate) fn route_character_input(
    ch: char,
    is_shift: bool,
    input_mode: InputMode,
    is_temporary_ascii: bool,
) -> EditAction {
    if is_temporary_ascii {
        return EditAction::InputChar(ch);
    }

    let is_kana_mode = matches!(
        input_mode,
        InputMode::Hiragana | InputMode::FullWidthKatakana | InputMode::HalfWidthKatakana
    );

    if is_shift && ch.is_ascii_alphabetic() && is_kana_mode {
        EditAction::StartTemporaryAscii(ch)
    } else {
        EditAction::InputChar(ch)
    }
}

/// 文字入力をEditActionへ変換する（Shiftが押されている場合）。
/// 
/// 引数:
/// * `input`: 入力文字
/// * `ime_state`: 現在のIME状態
/// 戻り値:
/// * `Some(EditAction)`: 文字入力に対応するアクション
/// * `None`: IMEが文字入力を受け付けない場合
fn route_shifted_character_input(
    input: char,
    ime_state: &ime_core::ImeState,
) -> Option<EditAction> {
    if !ime_state.can_input_char(input) {
        return None;
    }

    Some(route_character_input(
        input,
        true,
        ime_state.get_input_mode(),
        ime_state.is_temporary_ascii_input(),
    ))
}

/// VKコードをモード切替コマンドへ変換する。
///
/// 引数:
/// * `vk`: Virtual Key code
/// * `is_open`: IMEがONかどうか
/// * `is_shift`: Shiftキーが押下されているかどうか
///
/// 戻り値:
/// * `Some(ModeCommand)`: モード切替コマンド
/// * `None`: モード切替ではないキーの場合
pub(crate) fn route_mode_key(vk: u16, is_open: bool, is_shift: bool) -> Option<ModeCommand> {
    if !is_open {
        return None;
    }

    match vk {
        // ひらがな（かなキー）：どのモードからでもひらがなに戻る
        x if x == VK_KANA.0 || x == VK_DBE_HIRAGANA.0 => {
            Some(ModeCommand::SetInputMode(ime_core::InputMode::Hiragana))
        }

        // 全角カタカナ
        x if x == VK_DBE_KATAKANA.0 => Some(ModeCommand::SetInputMode(
            ime_core::InputMode::FullWidthKatakana,
        )),

        // 無変換：かな種別を巡回（ひらがな→全角カタカナ→半角カタカナ）
        x if x == VK_NONCONVERT.0 => Some(ModeCommand::SwitchKanaType),

        // 英数キー（よくCaps）：半角英数 ⇔ ひらがな の切り替え
        // Shiftキーが押されていない場合のみ英数キーとして処理する
        x if (x == VK_CAPITAL.0 && !is_shift) || x == VK_DBE_ALPHANUMERIC.0 => {
            Some(ModeCommand::ToggleAlphanumeric)
        }

        _ => None,
    }
}

/// IMEがOFFのときに、IMEをONにするキーと開く対象の入力モードを判定する。
///
/// 引数:
/// * `vk`: Virtual Key code
/// * `is_shift`: Shiftキーが押下されているかどうか
///
/// 戻り値:
/// * `Some(InputMode)`: IMEをONにし、設定すべき入力モード
/// * `None`: IMEをONにしないキーの場合
pub(crate) fn ime_on_target_mode(vk: u16, is_shift: bool) -> Option<ime_core::InputMode> {
    match vk {
        // 英数キー（Capsキー Shiftなし）：半角英数モードでIME ON
        x if (x == VK_CAPITAL.0 && !is_shift) || x == VK_DBE_ALPHANUMERIC.0 => {
            Some(ime_core::InputMode::HalfWidthAlphanumeric)
        }
        // 全角カタカナ
        x if x == VK_DBE_KATAKANA.0 => Some(ime_core::InputMode::FullWidthKatakana),
        // ひらがな
        x if x == VK_KANA.0 || x == VK_DBE_HIRAGANA.0 => Some(ime_core::InputMode::Hiragana),
        _ => None,
    }
}

/// IMEがOFFのときに、IMEをONにするキーかどうか。
///
/// 引数:
/// * `vk`: Virtual Key code
/// * `is_shift`: Shiftキーが押下されているかどうか
///
/// 戻り値:
/// * `true`: IMEをONにするキーの場合
/// * `false`: IMEをONにしないキーの場合
pub(crate) fn is_ime_on_key(vk: u16, is_shift: bool) -> bool {
    ime_on_target_mode(vk, is_shift).is_some()
}

/// テスト
#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use ime_core::{ImeState, InputMode};
    use windows::Win32::UI::Input::KeyboardAndMouse::{VK_F1, VK_SPACE, VK_UP};

    use super::*;

    fn key_event_sink_with_state(ime_state: ImeState) -> KeyEventSink {
        let state = SharedState {
            client_id: None,
            thread_mgr: None,
            keystroke_mgr: None,
            ime_state,
            composition: None,
            eaten_keys: std::collections::HashSet::new(),
            is_open: true,
            lang_bar_item_sinks: Vec::new(),
            next_lang_bar_sink_cookie: 1,
            candidate_ui: None,
            candidate_ui_state: None,
            candidate_ui_id: None,
        };
        KeyEventSink::new(Arc::new(Mutex::new(state)))
    }

    #[test]
    fn test_can_accept_input() {
        assert_eq!(route_edit_key(VK_DELETE.0, false, true), None);
        assert_eq!(route_edit_key(VK_RETURN.0, false, true), None);
    }

    #[test]
    fn test_no_pending_input() {
        assert_eq!(route_edit_key(VK_DELETE.0, true, false), None);
        assert_eq!(route_edit_key(VK_LEFT.0, true, false), None);
        assert_eq!(route_edit_key(VK_BACK.0, true, false), None);
    }

    #[test]
    fn test_delete_key_with_pending() {
        assert_eq!(
            route_edit_key(VK_DELETE.0, true, true),
            Some(EditAction::Delete)
        );
    }

    #[test]
    fn test_cursor_keys_with_pending() {
        assert_eq!(
            route_edit_key(VK_LEFT.0, true, true),
            Some(EditAction::MoveCursorLeft)
        );
        assert_eq!(
            route_edit_key(VK_RIGHT.0, true, true),
            Some(EditAction::MoveCursorRight)
        );
        assert_eq!(
            route_edit_key(VK_HOME.0, true, true),
            Some(EditAction::MoveCursorToHead)
        );
        assert_eq!(
            route_edit_key(VK_END.0, true, true),
            Some(EditAction::MoveCursorToTail)
        );
    }

    #[test]
    fn test_edit_keys_with_pending() {
        assert_eq!(
            route_edit_key(VK_BACK.0, true, true),
            Some(EditAction::Backspace)
        );
        assert_eq!(
            route_edit_key(VK_RETURN.0, true, true),
            Some(EditAction::Commit)
        );
        assert_eq!(
            route_edit_key(VK_ESCAPE.0, true, true),
            Some(EditAction::Clear)
        );
    }

    #[test]
    fn test_edit_keys_when_closed() {
        assert_eq!(route_edit_key(VK_BACK.0, false, true), None);
        assert_eq!(route_edit_key(VK_RETURN.0, false, true), None);
        assert_eq!(route_edit_key(VK_ESCAPE.0, false, true), None);
    }

    #[test]
    fn test_other_keys_not_handled() {
        assert_eq!(route_edit_key(VK_UP.0, true, true), None);
        assert_eq!(route_edit_key(VK_F1.0, true, true), None);
    }

    #[test]
    fn test_is_toggle_key() {
        assert!(is_toggle_key(VK_KANJI.0));
        assert!(is_toggle_key(VK_OEM_AUTO.0));
        assert!(is_toggle_key(VK_OEM_ENLW.0));
        assert!(!is_toggle_key(VK_KANA.0));
        assert!(!is_toggle_key(VK_CAPITAL.0));
        assert!(!is_toggle_key(VK_DBE_ALPHANUMERIC.0));
        assert!(!is_toggle_key(VK_F1.0));
    }

    #[test]
    fn test_route_mode_key() {
        // かなキー：どのモードからでもひらがなに戻るコマンド
        assert_eq!(
            route_mode_key(VK_KANA.0, true, false),
            Some(ModeCommand::SetInputMode(InputMode::Hiragana))
        );
        assert_eq!(
            route_mode_key(VK_DBE_HIRAGANA.0, true, false),
            Some(ModeCommand::SetInputMode(InputMode::Hiragana))
        );
        assert_eq!(route_mode_key(VK_KANA.0, false, false), None);

        // 全角カタカナ
        assert_eq!(
            route_mode_key(VK_DBE_KATAKANA.0, true, false),
            Some(ModeCommand::SetInputMode(InputMode::FullWidthKatakana))
        );

        // 無変換キー：かな巡回
        assert_eq!(
            route_mode_key(VK_NONCONVERT.0, true, false),
            Some(ModeCommand::SwitchKanaType)
        );

        // 英数キー（Capsキー Shiftなし）：半角英数 ⇔ ひらがな切り替え
        assert_eq!(
            route_mode_key(VK_CAPITAL.0, true, false),
            Some(ModeCommand::ToggleAlphanumeric)
        );
        // Shift+CapsはCapsLockなのでIMEでフックしない
        assert_eq!(route_mode_key(VK_CAPITAL.0, true, true), None);

        // VK_DBE_ALPHANUMERIC
        assert_eq!(
            route_mode_key(VK_DBE_ALPHANUMERIC.0, true, false),
            Some(ModeCommand::ToggleAlphanumeric)
        );

        // IMEがOFFのときはモード切替キーにならない
        assert_eq!(route_mode_key(VK_CAPITAL.0, false, false), None);
        assert_eq!(route_mode_key(VK_DBE_ALPHANUMERIC.0, false, false), None);
        assert_eq!(route_mode_key(VK_DBE_HIRAGANA.0, false, false), None);
        assert_eq!(route_mode_key(VK_DBE_KATAKANA.0, false, false), None);
        assert_eq!(route_mode_key(VK_NONCONVERT.0, false, false), None);

        // その他
        assert_eq!(route_mode_key(VK_F1.0, true, false), None);
        assert_eq!(route_mode_key(VK_SPACE.0, true, false), None);
    }

    #[test]
    fn test_ime_on_target_mode() {
        // Capsキー（Shiftなし）または英数キーで半角英数モードでIME ON
        assert_eq!(
            ime_on_target_mode(VK_CAPITAL.0, false),
            Some(InputMode::HalfWidthAlphanumeric)
        );
        assert_eq!(
            ime_on_target_mode(VK_DBE_ALPHANUMERIC.0, false),
            Some(InputMode::HalfWidthAlphanumeric)
        );
        // Shift+Capsは除外（Windows標準のCapsLock動作）
        assert_eq!(ime_on_target_mode(VK_CAPITAL.0, true), None);

        // カタカナキーで全角カタカナモードでIME ON
        assert_eq!(
            ime_on_target_mode(VK_DBE_KATAKANA.0, false),
            Some(InputMode::FullWidthKatakana)
        );

        // かなキーでひらがなモードでIME ON
        assert_eq!(
            ime_on_target_mode(VK_KANA.0, false),
            Some(InputMode::Hiragana)
        );
        assert_eq!(
            ime_on_target_mode(VK_DBE_HIRAGANA.0, false),
            Some(InputMode::Hiragana)
        );

        // 無関係なキー
        assert_eq!(ime_on_target_mode(VK_F1.0, false), None);
        assert_eq!(ime_on_target_mode(VK_SPACE.0, false), None);
    }

    #[test]
    fn test_is_ime_on_key() {
        assert!(is_ime_on_key(VK_KANA.0, false));
        assert!(is_ime_on_key(VK_DBE_HIRAGANA.0, false));
        assert!(is_ime_on_key(VK_DBE_KATAKANA.0, false));
        assert!(is_ime_on_key(VK_DBE_ALPHANUMERIC.0, false));
        assert!(is_ime_on_key(VK_CAPITAL.0, false));
        assert!(!is_ime_on_key(VK_CAPITAL.0, true)); // Shift+Capsは除外
        assert!(!is_ime_on_key(VK_F1.0, false));
        assert!(!is_ime_on_key(VK_SPACE.0, false));
    }

    // ============================================================
    // route_mode_key の詳細テスト
    // ============================================================

    /// IME ON中にCapsキー(Shiftなし)でToggleAlphanumericが返る
    #[test]
    fn test_route_mode_key_caps_no_shift_returns_toggle() {
        let result = route_mode_key(VK_CAPITAL.0, true, false);
        assert_eq!(
            result,
            Some(ModeCommand::ToggleAlphanumeric),
            "IME ON + Caps(Shiftなし) → ToggleAlphanumeric"
        );
    }

    /// IME ON中にShift+CapsはNone (CapsLock切り替えをIMEが横取りしない)
    #[test]
    fn test_route_mode_key_caps_with_shift_returns_none() {
        let result = route_mode_key(VK_CAPITAL.0, true, true);
        assert_eq!(
            result, None,
            "Shift+Caps は CapsLock のため IME が処理しない"
        );
    }

    /// IME OFF 中はどのモードキーもNone
    #[test]
    fn test_route_mode_key_all_return_none_when_ime_off() {
        let mode_keys = [
            VK_KANA.0,
            VK_DBE_HIRAGANA.0,
            VK_DBE_KATAKANA.0,
            VK_DBE_ALPHANUMERIC.0,
            VK_CAPITAL.0,
            VK_NONCONVERT.0,
        ];
        for &vk in &mode_keys {
            assert_eq!(
                route_mode_key(vk, false, false),
                None,
                "IME OFF 時は VK=0x{:X} がモード切替になってはいけない",
                vk
            );
        }
    }

    /// VK_DBE_ALPHANUMERIC でも ToggleAlphanumeric が返る
    #[test]
    fn test_route_mode_key_dbe_alphanumeric_is_toggle() {
        assert_eq!(
            route_mode_key(VK_DBE_ALPHANUMERIC.0, true, false),
            Some(ModeCommand::ToggleAlphanumeric),
            "VK_DBE_ALPHANUMERIC(英数キー) → ToggleAlphanumeric"
        );
        // Shiftあり・なしどちらでも効く(VK_DBE_ALPHANUMERIC はShift関係ない)
        assert_eq!(
            route_mode_key(VK_DBE_ALPHANUMERIC.0, true, true),
            Some(ModeCommand::ToggleAlphanumeric),
        );
    }

    /// かな系キーのルーティングを全パターン確認
    #[test]
    fn test_route_mode_key_kana_variants() {
        // VK_KANA と VK_DBE_HIRAGANA は両方ひらがな
        for &vk in &[VK_KANA.0, VK_DBE_HIRAGANA.0] {
            assert_eq!(
                route_mode_key(vk, true, false),
                Some(ModeCommand::SetInputMode(InputMode::Hiragana)),
                "VK=0x{:X} → Hiragana",
                vk
            );
        }

        // VK_DBE_KATAKANA は全角カタカナ
        assert_eq!(
            route_mode_key(VK_DBE_KATAKANA.0, true, false),
            Some(ModeCommand::SetInputMode(InputMode::FullWidthKatakana)),
        );

        // VK_NONCONVERT は SwitchKanaType
        assert_eq!(
            route_mode_key(VK_NONCONVERT.0, true, false),
            Some(ModeCommand::SwitchKanaType),
        );
    }

    // ============================================================
    // ime_on_target_mode の詳細テスト
    // ============================================================

    /// IME OFF→ON のターゲットモードがキーによって正しく決まる
    #[test]
    fn test_ime_on_target_mode_all_keys() {
        // Caps(Shiftなし) / 英数キー → 半角英数でON
        assert_eq!(
            ime_on_target_mode(VK_CAPITAL.0, false),
            Some(InputMode::HalfWidthAlphanumeric),
        );
        assert_eq!(
            ime_on_target_mode(VK_DBE_ALPHANUMERIC.0, false),
            Some(InputMode::HalfWidthAlphanumeric),
        );

        // かなキー → ひらがなでON
        assert_eq!(
            ime_on_target_mode(VK_KANA.0, false),
            Some(InputMode::Hiragana),
        );
        assert_eq!(
            ime_on_target_mode(VK_DBE_HIRAGANA.0, false),
            Some(InputMode::Hiragana),
        );

        // カタカナキー → 全角カタカナでON
        assert_eq!(
            ime_on_target_mode(VK_DBE_KATAKANA.0, false),
            Some(InputMode::FullWidthKatakana),
        );

        // Shift+Caps は CapsLock なので対象外
        assert_eq!(ime_on_target_mode(VK_CAPITAL.0, true), None);

        // 関係ないキー
        assert_eq!(ime_on_target_mode(VK_F1.0, false), None);
        assert_eq!(ime_on_target_mode(VK_SPACE.0, false), None);
    }

    // ============================================================
    // route_edit_key の詳細テスト
    // ============================================================

    /// 無変換キーはIME ONトリガーにならない
    #[test]
    fn test_ime_on_target_mode_nonconvert_is_not_ime_on_key() {
        assert_eq!(
            ime_on_target_mode(VK_NONCONVERT.0, false),
            None,
            "無変換キーはIME OFFからIME ONにするキーではない"
        );
        assert!(!is_ime_on_key(VK_NONCONVERT.0, false));
    }

    /// 無変換キーはIMEトグルキーでもない
    #[test]
    fn test_nonconvert_is_not_toggle_key() {
        assert!(
            !is_toggle_key(VK_NONCONVERT.0),
            "無変換キーはIME ON/OFFトグルキーではない"
        );
    }

    /// 未確定文字列がある場合のみ編集キーをIMEが処理する
    #[test]
    fn test_route_edit_key_only_when_has_active_input() {
        let edit_keys = [
            (VK_BACK.0, Some(EditAction::Backspace)),
            (VK_DELETE.0, Some(EditAction::Delete)),
            (VK_LEFT.0, Some(EditAction::MoveCursorLeft)),
            (VK_RIGHT.0, Some(EditAction::MoveCursorRight)),
            (VK_HOME.0, Some(EditAction::MoveCursorToHead)),
            (VK_END.0, Some(EditAction::MoveCursorToTail)),
            (VK_RETURN.0, Some(EditAction::Commit)),
            (VK_ESCAPE.0, Some(EditAction::Clear)),
            (
                VK_F6.0,
                Some(EditAction::ConvertComposition(
                    ime_core::InputMode::Hiragana,
                )),
            ),
            (
                VK_F7.0,
                Some(EditAction::ConvertComposition(
                    ime_core::InputMode::FullWidthKatakana,
                )),
            ),
            (
                VK_F8.0,
                Some(EditAction::ConvertComposition(
                    ime_core::InputMode::HalfWidthKatakana,
                )),
            ),
            (
                VK_F9.0,
                Some(EditAction::ConvertComposition(
                    ime_core::InputMode::FullWidthAlphanumeric,
                )),
            ),
            (
                VK_F10.0,
                Some(EditAction::ConvertComposition(
                    ime_core::InputMode::HalfWidthAlphanumeric,
                )),
            ),
        ];

        for (vk, expected) in &edit_keys {
            // IME ON + 未確定あり → IMEが処理
            assert_eq!(
                route_edit_key(*vk, true, true),
                *expected,
                "VK=0x{:X}: IME ON+active_input時はIMEが処理すべき",
                vk
            );

            // IME ON + 未確定なし → アプリへ渡す
            assert_eq!(
                route_edit_key(*vk, true, false),
                None,
                "VK=0x{:X}: 未確定なし時はアプリへ渡すべき",
                vk
            );

            // IME OFF → アプリへ渡す
            assert_eq!(
                route_edit_key(*vk, false, true),
                None,
                "VK=0x{:X}: IME OFF時はアプリへ渡すべき",
                vk
            );
        }
    }

    // ============================================================
    // エンドツーエンド: キールーティング → モード遷移の統合テスト
    // ============================================================

    /// ひらがなモードでCapsキーを押すと半角英数モードになる
    #[test]
    fn test_e2e_caps_from_hiragana_switches_to_half_width_alphanumeric() {
        let mut state = ImeState::new();
        assert_eq!(state.get_input_mode(), InputMode::Hiragana);

        let command = route_mode_key(VK_CAPITAL.0, true, false)
            .expect("Caps(Shiftなし)はモード切替キーであるべき");
        state.apply_mode_command(command);

        assert_eq!(
            state.get_input_mode(),
            InputMode::HalfWidthAlphanumeric,
            "ひらがな→Caps→半角英数になるべき"
        );
    }

    /// 半角英数モードでCapsキーを押すとひらがなモードに戻る
    #[test]
    fn test_e2e_caps_from_half_width_alphanumeric_switches_to_hiragana() {
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::HalfWidthAlphanumeric);

        let command = route_mode_key(VK_CAPITAL.0, true, false)
            .expect("Caps(Shiftなし)はモード切替キーであるべき");
        state.apply_mode_command(command);

        assert_eq!(
            state.get_input_mode(),
            InputMode::Hiragana,
            "半角英数→Caps→ひらがなに戻るべき"
        );
    }

    /// 英数キー（VK_DBE_ALPHANUMERIC）でも同じくひらがな↔半角英数がトグルする
    #[test]
    fn test_e2e_dbe_alphanumeric_toggles_hiragana_and_half_width() {
        let mut state = ImeState::new();

        // ひらがな → 半角英数
        let cmd = route_mode_key(VK_DBE_ALPHANUMERIC.0, true, false).unwrap();
        state.apply_mode_command(cmd);
        assert_eq!(state.get_input_mode(), InputMode::HalfWidthAlphanumeric);

        // 半角英数 → ひらがな
        let cmd = route_mode_key(VK_DBE_ALPHANUMERIC.0, true, false).unwrap();
        state.apply_mode_command(cmd);
        assert_eq!(state.get_input_mode(), InputMode::Hiragana);
    }

    /// カタカナモードからCapsキーを押すとひらがなに戻る（半角英数ではない）
    #[test]
    fn test_e2e_caps_from_katakana_returns_to_hiragana() {
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::FullWidthKatakana);

        let cmd = route_mode_key(VK_CAPITAL.0, true, false).unwrap();
        state.apply_mode_command(cmd);

        assert_eq!(
            state.get_input_mode(),
            InputMode::Hiragana,
            "全角カタカナ→Caps→ひらがなに戻るべき"
        );
    }

    /// 全角英数モードからCapsキーを押すとひらがなに戻る
    #[test]
    fn test_e2e_caps_from_full_width_alphanumeric_returns_to_hiragana() {
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::FullWidthAlphanumeric);

        let cmd = route_mode_key(VK_CAPITAL.0, true, false).unwrap();
        state.apply_mode_command(cmd);

        assert_eq!(
            state.get_input_mode(),
            InputMode::Hiragana,
            "全角英数→Caps→ひらがなに戻るべき"
        );
    }

    /// 半角カタカナモードからCapsキーを押すとひらがなに戻る
    #[test]
    fn test_e2e_caps_from_half_width_katakana_returns_to_hiragana() {
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::HalfWidthKatakana);

        let cmd = route_mode_key(VK_CAPITAL.0, true, false).unwrap();
        state.apply_mode_command(cmd);

        assert_eq!(
            state.get_input_mode(),
            InputMode::Hiragana,
            "半角カタカナ→Caps→ひらがなに戻るべき"
        );
    }

    /// 半角英数モードでaaaaと入力した状態でCapsキーを押すと「ああああ」になり、再度押すと「aaaa」に戻る
    #[test]
    fn test_e2e_caps_toggles_composition_aaaa_and_hiragana() {
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::HalfWidthAlphanumeric);

        for ch in "aaaa".chars() {
            state.input_char(ch);
        }
        assert_eq!(state.get_display_text(), "aaaa");

        // Capsキー押下
        let cmd = route_mode_key(VK_CAPITAL.0, true, false).unwrap();
        state.apply_mode_command(cmd);
        assert_eq!(state.get_input_mode(), InputMode::Hiragana);
        assert_eq!(state.get_display_text(), "ああああ");

        // 再度Capsキー押下
        let cmd = route_mode_key(VK_CAPITAL.0, true, false).unwrap();
        state.apply_mode_command(cmd);
        assert_eq!(state.get_input_mode(), InputMode::HalfWidthAlphanumeric);
        assert_eq!(state.get_display_text(), "aaaa");
    }

    /// ひらがなモードでああああと入力した状態でVK_DBE_ALPHANUMERICを押すと「aaaa」になり、再度押すと「ああああ」に戻る
    #[test]
    fn test_e2e_dbe_alphanumeric_toggles_composition_hiragana_and_aaaa() {
        let mut state = ImeState::new();
        assert_eq!(state.get_input_mode(), InputMode::Hiragana);

        for ch in "aaaa".chars() {
            state.input_char(ch);
        }
        assert_eq!(state.get_display_text(), "ああああ");

        // VK_DBE_ALPHANUMERIC押下
        let cmd = route_mode_key(VK_DBE_ALPHANUMERIC.0, true, false).unwrap();
        state.apply_mode_command(cmd);
        assert_eq!(state.get_input_mode(), InputMode::HalfWidthAlphanumeric);
        assert_eq!(state.get_display_text(), "aaaa");

        // 再度VK_DBE_ALPHANUMERIC押下
        let cmd = route_mode_key(VK_DBE_ALPHANUMERIC.0, true, false).unwrap();
        state.apply_mode_command(cmd);
        assert_eq!(state.get_input_mode(), InputMode::Hiragana);
        assert_eq!(state.get_display_text(), "ああああ");
    }

    /// F6〜F10のファンクションキーによる変換E2Eテスト
    #[test]
    fn test_e2e_function_keys_f6_to_f10() {
        let run_test = |vk: windows::Win32::UI::Input::KeyboardAndMouse::VIRTUAL_KEY,
                        expected: &str| {
            let mut state = ImeState::new();
            for ch in "tesuto".chars() {
                state.input_char(ch);
            }
            assert_eq!(state.get_display_text(), "てすと");

            let action = route_edit_key(vk.0, true, state.has_active_input()).unwrap();
            match action {
                EditAction::ConvertComposition(mode) => {
                    state.convert_composition(mode);
                }
                _ => panic!("Expected ConvertComposition"),
            }
            assert_eq!(state.get_display_text(), expected);
            // 入力モード自体はひらがなのまま
            assert_eq!(state.get_input_mode(), InputMode::Hiragana);
        };

        run_test(VK_F6, "てすと");
        run_test(VK_F7, "テスト");
        run_test(VK_F8, "ﾃｽﾄ");
        run_test(VK_F9, "ｔｅｓｕｔｏ");
        run_test(VK_F10, "tesuto");
    }

    /// スペースキー（VK_SPACE）がInputSpaceアクションにルーティングされるテスト
    #[test]
    fn test_space_action_routing() {
        let shared_state = SharedState {
            client_id: None,
            thread_mgr: None,
            keystroke_mgr: None,
            ime_state: ImeState::new(),
            composition: None,
            eaten_keys: std::collections::HashSet::new(),
            is_open: true,
            lang_bar_item_sinks: Vec::new(),
            next_lang_bar_sink_cookie: 1,
            candidate_ui: None,
            candidate_ui_state: None,
            candidate_ui_id: None,
        };
        let state = std::sync::Arc::new(std::sync::Mutex::new(shared_state));
        let sink = KeyEventSink::new(state.clone());

        let action = sink.get_key_action(VK_SPACE.0, LPARAM(0));
        assert!(matches!(action, Some(EditAction::InputSpace(_))));
    }

    /// Google日本語入力の挙動に準拠したスペース / Shift+スペースの各モードE2Eテスト
    #[test]
    fn test_e2e_space_and_shift_space_all_modes() {
        // 1. ひらがなモード
        // Space -> 「　あ」
        let mut state = ImeState::new();
        state.input_space(false);
        state.input_char('a');
        assert_eq!(state.get_display_text(), "　あ");

        // Shift+Space -> 「 あ」
        let mut state = ImeState::new();
        state.input_space(true);
        state.input_char('a');
        assert_eq!(state.get_display_text(), " あ");

        // 2. 全角カタカナモード
        // Space -> 「　ア」
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::FullWidthKatakana);
        state.input_space(false);
        state.input_char('a');
        assert_eq!(state.get_display_text(), "　ア");

        // Shift+Space -> 「 ア」
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::FullWidthKatakana);
        state.input_space(true);
        state.input_char('a');
        assert_eq!(state.get_display_text(), " ア");

        // 3. 半角カタカナモード
        // Space -> 「 ｱ」
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::HalfWidthKatakana);
        state.input_space(false);
        state.input_char('a');
        assert_eq!(state.get_display_text(), " ｱ");

        // Shift+Space -> 「　ｱ」
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::HalfWidthKatakana);
        state.input_space(true);
        state.input_char('a');
        assert_eq!(state.get_display_text(), "　ｱ");

        // 4. 半角英数モード
        // Space -> 「 a」
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::HalfWidthAlphanumeric);
        state.input_space(false);
        state.input_char('a');
        assert_eq!(state.get_display_text(), " a");

        // Shift+Space -> 「　a」
        let mut state = ImeState::new();
        state.set_input_mode(InputMode::HalfWidthAlphanumeric);
        state.input_space(true);
        state.input_char('a');
        assert_eq!(state.get_display_text(), "　a");
    }

    #[test]
    fn test_candidate_navigation_key_routing() {
        assert_eq!(
            route_candidate_navigation_key(VK_UP.0, true),
            Some(EditAction::MoveCandidatePrevious)
        );

        assert_eq!(
            route_candidate_navigation_key(VK_DOWN.0, true),
            Some(EditAction::MoveCandidateNext)
        );

        // 候補選択中でなければ、上下矢印は候補移動として処理しない。
        assert_eq!(route_candidate_navigation_key(VK_UP.0, false), None);
        assert_eq!(route_candidate_navigation_key(VK_DOWN.0, false), None);

        // その他のキーは候補移動に割り当てない。
        assert_eq!(route_candidate_navigation_key(VK_SPACE.0, true), None);
    }

    #[test]
    fn test_shifted_character_can_start_temporary_ascii_input() {
        assert_eq!(
            route_character_input('G', true, InputMode::Hiragana, false,),
            EditAction::StartTemporaryAscii('G')
        );

        assert_eq!(
            route_character_input('i', false, InputMode::Hiragana, true,),
            EditAction::InputChar('i')
        );

        // 通常の英数モードでは一時入力モードを開始しない。
        assert_eq!(
            route_character_input('G', true, InputMode::HalfWidthAlphanumeric, false,),
            EditAction::InputChar('G')
        );
    }

    #[test]
    fn test_shifted_symbols_are_routed_into_the_composition() {
        let ime_state = ImeState::new();

        for symbol in ('!'..='~').filter(|ch| ch.is_ascii_punctuation()) {
            assert_eq!(
                route_shifted_character_input(symbol, &ime_state),
                Some(EditAction::InputChar(symbol)),
                "Shift+{symbol} should be routed into the IME composition"
            );
        }
    }

    #[test]
    fn test_dictionary_segment_navigation_key_routing() {
        assert_eq!(
            route_dictionary_segment_navigation_key(VK_LEFT.0, true),
            Some(EditAction::MoveDictionarySegmentPrevious),
        );

        assert_eq!(
            route_dictionary_segment_navigation_key(VK_RIGHT.0, true),
            Some(EditAction::MoveDictionarySegmentNext),
        );
    }

    #[test]
    fn test_dictionary_segment_navigation_not_routed_without_conversion() {
        assert_eq!(
            route_dictionary_segment_navigation_key(VK_LEFT.0, false),
            None,
        );

        assert_eq!(
            route_dictionary_segment_navigation_key(VK_RIGHT.0, false),
            None,
        );

        assert_eq!(route_dictionary_segment_navigation_key(VK_UP.0, true), None,);
    }

    #[test]
    fn test_shifted_horizontal_keys_resize_dictionary_bunsetsu() {
        assert_eq!(
            route_dictionary_bunsetsu_resize_key(VK_LEFT.0),
            Some(EditAction::ShrinkDictionaryBunsetsu),
        );
        assert_eq!(
            route_dictionary_bunsetsu_resize_key(VK_RIGHT.0),
            Some(EditAction::ExpandDictionaryBunsetsu),
        );
        assert_eq!(route_dictionary_bunsetsu_resize_key(VK_UP.0), None);
    }

    #[test]
    fn test_control_characters_are_not_treated_as_text() {
        assert!('\u{8}'.is_control()); // Backspace
        assert!('\r'.is_control()); // Enter
        assert!('\n'.is_control()); // 改行
        assert!('\t'.is_control()); // Tab

        assert!(!'a'.is_control());
        assert!(!'1'.is_control());
    }

    #[test]
    fn test_modifier_key_state_classification() {
        let none = ModifierKeyState::default();

        assert!(!none.has_non_shift_blocking());
        assert!(!none.has_blocking());
        assert!(none.is_unmodified());

        // Altのみ
        let alt = ModifierKeyState { alt: true, ..none };

        assert!(alt.has_non_shift_blocking());
        assert!(alt.has_blocking());
        assert!(!alt.is_unmodified());

        // Shiftのみ
        let shift = ModifierKeyState {
            shift: true,
            ..none
        };

        assert!(!shift.has_non_shift_blocking());
        assert!(shift.has_blocking());
        assert!(!shift.is_unmodified());

        // Alt + Ctrl
        let alt_ctrl = ModifierKeyState {
            alt: true,
            control: true,
            ..none
        };

        assert!(alt_ctrl.has_non_shift_blocking());
        assert!(alt_ctrl.has_blocking());
        assert!(!alt_ctrl.is_unmodified());

        // Alt + Shift
        let alt_shift = ModifierKeyState {
            alt: true,
            shift: true,
            ..none
        };

        assert!(alt_shift.has_non_shift_blocking());
        assert!(alt_shift.has_blocking());

        assert!(
            !ModifierKeyState {
                left_win: true,
                ..none
            }
            .is_unmodified()
        );
        assert!(
            !ModifierKeyState {
                right_win: true,
                ..none
            }
            .is_unmodified()
        );
    }

    #[test]
    fn test_key_action_leaves_unassigned_modifier_combinations_to_the_app() {
        let mut ime_state = ImeState::new();
        for ch in "kana".chars() {
            ime_state.input_char(ch);
        }
        let sink = key_event_sink_with_state(ime_state);

        let ctrl = ModifierKeyState {
            control: true,
            ..ModifierKeyState::default()
        };
        let alt = ModifierKeyState {
            alt: true,
            ..ModifierKeyState::default()
        };
        let win = ModifierKeyState {
            left_win: true,
            ..ModifierKeyState::default()
        };
        let shift = ModifierKeyState {
            shift: true,
            ..ModifierKeyState::default()
        };

        assert_eq!(
            sink.get_key_action_with_modifiers(VK_BACK.0, LPARAM(0), ctrl),
            None
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_ESCAPE.0, LPARAM(0), alt),
            None
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_LEFT.0, LPARAM(0), win),
            None
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_BACK.0, LPARAM(0), shift),
            None
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_RETURN.0, LPARAM(0), shift),
            None
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_F6.0, LPARAM(0), shift),
            None
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_SPACE.0, LPARAM(0), shift),
            Some(EditAction::InputSpace(true))
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_LEFT.0, LPARAM(0), shift),
            Some(EditAction::MoveCursorLeft)
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_BACK.0, LPARAM(0), ModifierKeyState::default()),
            Some(EditAction::Backspace)
        );
    }

    #[test]
    fn test_key_action_routes_only_assigned_shift_navigation() {
        let mut ime_state = ImeState::new();
        for ch in "hattayoichi".chars() {
            ime_state.input_char(ch);
        }
        ime_state.input_space(false);
        assert!(ime_state.has_dictionary_conversion());

        let sink = key_event_sink_with_state(ime_state);
        let shift = ModifierKeyState {
            shift: true,
            ..ModifierKeyState::default()
        };

        assert_eq!(
            sink.get_key_action_with_modifiers(VK_UP.0, LPARAM(0), shift),
            None
        );
        assert_eq!(
            sink.get_key_action_with_modifiers(VK_LEFT.0, LPARAM(0), shift),
            Some(EditAction::ShrinkDictionaryBunsetsu)
        );
    }
}
