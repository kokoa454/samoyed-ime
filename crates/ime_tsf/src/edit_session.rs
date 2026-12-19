use std::mem::ManuallyDrop;
use std::ptr::null;
use std::sync::{Arc, Mutex};

use ime_core::{ImeState, InputMode, InputStyle, ModeCommand};
use windows::Win32::UI::TextServices::{
    ITfComposition, ITfCompositionSink, ITfCompositionSink_Impl, ITfContext, ITfContextComposition,
    ITfEditSession, ITfEditSession_Impl, ITfRange, ITfUIElement, ITfUIElementMgr, TF_ANCHOR_END,
    TF_ANCHOR_START, TF_SELECTION,
};
use windows::core::{BOOL, Interface, Ref, Result as WinResult, implement};

use crate::candidate_ui::CandidateListUi;
use crate::candidate_window;
use crate::display_attribute::{
    GUID_SAMOYED_DISPLAY_ATTR_CONVERTED, GUID_SAMOYED_DISPLAY_ATTR_INPUT,
    GUID_SAMOYED_DISPLAY_ATTR_TARGET_CONVERTED, clear_display_attribute,
    query_display_attribute_atom, register_guid_atom, set_display_attribute,
};
use crate::logging::log;
use crate::mode_indicator;
use crate::text_input_processor::SharedState;

/// EditSessionで実行する操作
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum EditAction {
    InputChar(char),                  // ローマ字を入力
    Backspace,                        // カーソルの直前の文字を削除
    Delete,                           // カーソルの直後の文字を削除
    MoveCursorLeft,                   // カーソルを左に移動
    MoveCursorRight,                  // カーソルを右に移動
    MoveCursorToHead,                 // カーソルを先頭に移動
    MoveCursorToTail,                 // カーソルを末尾に移動
    Commit,                           // 現在のCompositionを確定
    Clear,                            // 現在のCompositionを削除
    CancelDictionaryConversion,       // 辞書変換をキャンセルして元の読みへ戻す
    SetOpen(bool, Option<InputMode>), // IMEの開閉状態を変更
    ApplyModeCommand(ModeCommand),    // モードコマンドを適用
    SetInputStyle(InputStyle),        // 入力方式を変更
    ShowModeIndicator,                // 現在の入力モードをキャレット位置に表示
    ConvertComposition(InputMode),    // ファンクションキーによるComposition変換
    InputSpace(bool),                 // スペースを入力 (is_shift)
    MoveCandidatePrevious,            // 前の変換候補へ移動
    MoveCandidateNext,                // 次の変換候補へ移動
    StartTemporaryAscii(char),        // 一時英字入力を開始
    InputKanaKey(u16, bool),          // かな入力でキーを入力 (scan, is_shift)
    MoveDictionarySegmentPrevious,    // 前の文節へ移動
    MoveDictionarySegmentNext,        // 次の文節へ移動
    ShrinkDictionaryBunsetsu,         // 選択中の文節を縮める
    ExpandDictionaryBunsetsu,         // 選択中の文節を伸ばす
}

/// Composition終了通知Sink
#[implement(ITfCompositionSink)]
pub struct SamoyedIMECompositionSink {
    state: Arc<Mutex<SharedState>>, // 共有状態
}

impl SamoyedIMECompositionSink {
    /// コンストラクタ。
    pub fn new(state: Arc<Mutex<SharedState>>) -> Self {
        Self { state }
    }
}

impl ITfCompositionSink_Impl for SamoyedIMECompositionSink_Impl {
    /// Compositionが終了したときに呼ばれる。
    ///
    /// 引数
    /// * `_ecwrite`: EditContextのライトフラグ
    /// * `_pcomposition`: Compositionオブジェクト
    ///
    /// 戻り値
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_FAIL)`: 失敗した場合
    fn OnCompositionTerminated(
        &self,
        _ecwrite: u32,
        _pcomposition: Ref<'_, ITfComposition>,
    ) -> WinResult<()> {
        log("[SamoyedIME] OnCompositionTerminated");
        candidate_window::hide();

        let mut state = self.state.lock().unwrap();

        if state.composition.is_some() {
            state.composition = None;
            state.ime_state.clear();
        }

        Ok(())
    }
}

/// EditSession本体
#[implement(ITfEditSession)]
pub struct SamoyedIMEEditSession {
    context: ITfContext,
    state: Arc<Mutex<SharedState>>,
    action: EditAction,
}

impl SamoyedIMEEditSession {
    /// コンストラクタ
    pub fn new(context: ITfContext, state: Arc<Mutex<SharedState>>, action: EditAction) -> Self {
        Self {
            context,
            state,
            action,
        }
    }
}

impl ITfEditSession_Impl for SamoyedIMEEditSession_Impl {
    /// EditSession本体
    ///
    /// 引数
    /// * `ec`: EditContext
    ///
    /// 戻り値
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_FAIL)`: 失敗した場合
    fn DoEditSession(&self, ec: u32) -> WinResult<()> {
        unsafe {
            match &self.action {
                // キー入力
                EditAction::InputChar(input) => {
                    // 辞書候補を選択中に文字が入力された場合、現在の候補を確定してから新しい入力を開始
                    let has_selected_candidate = {
                        let state = self.state.lock().unwrap();

                        state.ime_state.get_dictionary_candidate_index().is_some()
                    };

                    if has_selected_candidate {
                        log("[SamoyedIME] Candidate selected; \
                            committing before next character input");

                        // EndCompositionによって現在の候補を確定
                        // commit() はComposition内の文字を削除せず、候補UIを終了してIMEの状態をクリア
                        self.commit(ec)?;
                    }

                    // 確定後、次の文字を新しいCompositionに入力
                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.input_char(*input);
                    })
                }

                // 一時英字入力を開始
                EditAction::StartTemporaryAscii(input) => {
                    // 辞書候補選択中なら、選択中の候補を先に確定する。
                    let has_selected_candidate = {
                        let state = self.state.lock().unwrap();

                        state.ime_state.get_dictionary_candidate_index().is_some()
                    };

                    if has_selected_candidate {
                        log(
                            "[SamoyedIME] Candidate selected; committing before temporary ASCII input",
                        );

                        self.commit(ec)?;
                    }

                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.start_temporary_ascii_input(*input);
                    })
                }

                // かな入力でキーを入力
                EditAction::InputKanaKey(scan, is_shift) => {
                    // 辞書候補選択中なら、選択中の候補を先に確定する。
                    let has_selected_candidate = {
                        let state = self.state.lock().unwrap();

                        state.ime_state.get_dictionary_candidate_index().is_some()
                    };

                    if has_selected_candidate {
                        log("[SamoyedIME] Candidate selected; committing before kana key input");

                        self.commit(ec)?;
                    }

                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.input_kana_key(*scan, *is_shift);
                    })
                }

                // Backspace
                EditAction::Backspace => self.update_state_and_text(ec, |ime_state| {
                    ime_state.backspace();
                }),

                // Delete
                EditAction::Delete => self.update_state_and_text(ec, |ime_state| {
                    ime_state.delete();
                }),

                // カーソル左移動
                EditAction::MoveCursorLeft => self.update_state_and_text(ec, |ime_state| {
                    ime_state.move_cursor_left();
                }),

                // カーソル右移動
                EditAction::MoveCursorRight => self.update_state_and_text(ec, |ime_state| {
                    ime_state.move_cursor_right();
                }),

                // カーソルを先頭に移動
                EditAction::MoveCursorToHead => self.update_state_and_text(ec, |ime_state| {
                    ime_state.move_cursor_to_head();
                }),

                // カーソルを末尾に移動
                EditAction::MoveCursorToTail => self.update_state_and_text(ec, |ime_state| {
                    ime_state.move_cursor_to_tail();
                }),

                // 現在のCompositionを確定
                EditAction::Commit => self.commit(ec),

                // 現在のCompositionを削除
                EditAction::Clear => self.clear(ec),

                // 辞書変換をキャンセルして元の読みへ戻す
                EditAction::CancelDictionaryConversion => {
                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.cancel_dictionary_conversion_and_restore_reading();
                    })
                }

                // IMEの開閉状態を変更
                EditAction::SetOpen(is_open, target_mode) => {
                    let result = self.set_open(ec, *is_open, *target_mode);
                    SharedState::notify_lang_bar_update(&self.state);
                    if result.is_ok() {
                        self.show_mode_indicator(ec);
                    }
                    result
                }

                // モードコマンドを適用
                EditAction::ApplyModeCommand(command) => {
                    let result = self.update_state_and_text(ec, |ime_state| {
                        ime_state.apply_mode_command(*command);
                    });
                    SharedState::sync_input_mode_compartment(&self.state);
                    SharedState::notify_lang_bar_update(&self.state);
                    if result.is_ok() {
                        self.show_mode_indicator(ec);
                    }
                    result
                }

                // 入力方式を変更
                EditAction::SetInputStyle(style) => {
                    let result = self.update_state_and_text(ec, |ime_state| {
                        ime_state.set_input_style(*style);
                    });
                    SharedState::sync_input_mode_compartment(&self.state);
                    SharedState::notify_lang_bar_update(&self.state);
                    result
                }

                EditAction::ShowModeIndicator => {
                    self.show_mode_indicator(ec);
                    Ok(())
                }

                // ファンクションキーによるComposition変換
                EditAction::ConvertComposition(target_mode) => {
                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.convert_composition(*target_mode);
                    })
                }

                // スペース入力
                EditAction::InputSpace(is_shift) => {
                    let has_active_input = {
                        let state = self.state.lock().unwrap();
                        state.ime_state.has_active_input()
                    };

                    if has_active_input {
                        self.update_state_and_text(ec, |ime_state| {
                            ime_state.input_space(*is_shift);
                        })
                    } else {
                        self.insert_committed_space(ec, *is_shift)
                    }
                }

                // 前の変換候補へ移動
                EditAction::MoveCandidatePrevious => self.update_state_and_text(ec, |ime_state| {
                    ime_state.select_previous_dictionary_candidate();
                }),

                // 次の変換候補へ移動
                EditAction::MoveCandidateNext => self.update_state_and_text(ec, |ime_state| {
                    ime_state.select_next_dictionary_candidate();
                }),

                // 前の文節へ移動
                EditAction::MoveDictionarySegmentPrevious => {
                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.move_to_previous_dictionary_segment();
                    })
                }

                // 次の文節へ移動
                EditAction::MoveDictionarySegmentNext => {
                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.move_to_next_dictionary_segment();
                    })
                }

                // 選択中の文節を縮める
                EditAction::ShrinkDictionaryBunsetsu => {
                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.shrink_dictionary_bunsetsu();
                    })
                }

                // 選択中の文節を伸ばす
                EditAction::ExpandDictionaryBunsetsu => {
                    self.update_state_and_text(ec, |ime_state| {
                        ime_state.expand_dictionary_bunsetsu();
                    })
                }
            }
        }
    }
}

impl SamoyedIMEEditSession {
    /// 現在の入力モードをキャレット位置に表示する。
    ///
    /// 引数
    /// * `edit_cookie`: EditCookie
    fn show_mode_indicator(&self, edit_cookie: u32) {
        let (symbol, mode, is_open) = {
            let state = self.state.lock().unwrap();
            let mode = state.ime_state.get_input_mode();
            let is_open = state.is_open;
            (
                crate::lang_bar::mode_to_info(mode, is_open).0,
                mode,
                is_open,
            )
        };
        mode_indicator::show(&self.context, edit_cookie, symbol, mode, is_open);
    }

    /// IME状態を更新し、Compositionへ反映する。
    ///
    /// 引数
    /// * `ec`: EditContext
    /// * `update`: IME状態を更新する処理
    ///
    /// 戻り値
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_FAIL)`: 失敗した場合
    unsafe fn update_state_and_text<F>(&self, ec: u32, update: F) -> WinResult<()>
    where
        F: FnOnce(&mut ImeState),
    {
        let (current_state, current_composition, client_id) = {
            let state = self.state.lock().unwrap();

            (
                state.ime_state.clone(),
                state.composition.clone(),
                state.client_id,
            )
        };

        let mut next_state = current_state.clone();

        update(&mut next_state);

        let current_text = current_state.get_display_text();

        // N-best経路の診断情報に変化があった場合だけログ出力
        let current_diagnostics = current_state.get_dictionary_path_diagnostics();
        let next_diagnostics = next_state.get_dictionary_path_diagnostics();

        if current_diagnostics != next_diagnostics {
            if let Some(diagnostics) = next_diagnostics.as_deref() {
                log(diagnostics);
            }
        }

        let current_cursor_pos = current_state.get_cursor_pos();

        let next_text = next_state.get_display_text();
        let next_cursor_pos = next_state.get_cursor_pos();

        let text_changed = current_text != next_text;
        let cursor_changed = current_cursor_pos != next_cursor_pos;

        let display_attributes_changed = current_state.get_dictionary_display_segments()
            != next_state.get_dictionary_display_segments();

        let state_changed = current_state != next_state;

        if !state_changed {
            return Ok(());
        }

        // Compositionがまだ無い場合
        if current_composition.is_none() {
            // Pending入力だけが変化した場合
            if next_text.is_empty() {
                let mut state = self.state.lock().unwrap();
                state.ime_state = next_state.clone();
                drop(state);
                if let Err(error) = self.sync_candidate_ui(&next_state) {
                    log(&format!(
                        "[SamoyedIME] Candidate UI sync failed: {:?}",
                        error
                    ));
                }

                log("[SamoyedIME] IME state updated without Composition");

                return Ok(());
            }

            let composition = unsafe { self.start_composition(ec, &next_text, next_cursor_pos)? };

            unsafe {
                self.update_composition_display_attributes(ec, &composition, &next_state);
            }

            let composition_for_window = composition.clone();
            let mut state = self.state.lock().unwrap();

            state.composition = Some(composition);
            state.ime_state = next_state.clone();
            drop(state);
            if !next_state.get_dictionary_candidates().is_empty() {
                if let Err(error) = candidate_window::show(
                    &self.context,
                    ec,
                    client_id,
                    &composition_for_window,
                    next_state.get_dictionary_candidates(),
                    next_state.get_dictionary_candidate_index().unwrap_or(0),
                ) {
                    log(&format!(
                        "[SamoyedIME] Native candidate window failed: {:?}",
                        error
                    ));
                }
            }
            if let Err(error) = self.sync_candidate_ui(&next_state) {
                log(&format!(
                    "[SamoyedIME] Candidate UI sync failed: {:?}",
                    error
                ));
            }

            return Ok(());
        }

        let composition = current_composition.unwrap();

        // Compositionの文字列が空になった場合
        if next_text.is_empty() {
            unsafe { self.clear_composition_text(ec, &composition)? };

            let mut state = self.state.lock().unwrap();

            state.composition = None;
            state.ime_state = next_state.clone();
            drop(state);
            candidate_window::hide();
            if let Err(error) = self.sync_candidate_ui(&next_state) {
                log(&format!(
                    "[SamoyedIME] Candidate UI sync failed: {:?}",
                    error
                ));
            }

            return Ok(());
        }

        // テキストが変化した場合だけCompositionの文字列を更新する
        if text_changed {
            unsafe {
                self.set_composition_text(ec, &composition, &next_text)?;
            }
        }

        // テキストまたはカーソルが変化した場合にSelectionを更新する
        if text_changed || cursor_changed {
            let cursor_pos_utf16 = Self::cursor_pos_to_utf16(&next_text, next_cursor_pos);

            unsafe {
                Self::update_selection(&self.context, ec, &composition, cursor_pos_utf16)?;
            }
        }

        // 文字列または文節の選択状態が変化した場合、表示属性を更新する
        // Selection更新後に設定することで、末尾文字への属性がSelection変更で
        // 縮小されるホストでも下線範囲が保持される
        if text_changed || display_attributes_changed {
            unsafe {
                self.update_composition_display_attributes(ec, &composition, &next_state);
            }
        }

        let mut state = self.state.lock().unwrap();

        state.composition = Some(composition.clone());
        state.ime_state = next_state.clone();
        drop(state);
        if next_state.get_dictionary_candidates().is_empty() {
            candidate_window::hide();
        } else if let Err(error) = candidate_window::show(
            &self.context,
            ec,
            client_id,
            &composition,
            next_state.get_dictionary_candidates(),
            next_state.get_dictionary_candidate_index().unwrap_or(0),
        ) {
            log(&format!(
                "[SamoyedIME] Native candidate window failed: {:?}",
                error
            ));
        }
        if let Err(error) = self.sync_candidate_ui(&next_state) {
            log(&format!(
                "[SamoyedIME] Candidate UI sync failed: {:?}",
                error
            ));
        }

        Ok(())
    }

    /// Compositionの表示属性を現在のIME状態に合わせて更新する。
    ///
    /// 辞書変換中:
    /// - 選択中の文節: TARGET_CONVERTED
    /// - その他の文節: CONVERTED
    ///
    /// 通常入力中:
    /// - Composition全体: INPUT
    unsafe fn update_composition_display_attributes(
        &self,
        ec: u32,
        composition: &ITfComposition,
        ime_state: &ImeState,
    ) {
        let range = match unsafe { composition.GetRange() } {
            Ok(range) => range,
            Err(error) => {
                log(&format!(
                    "[SamoyedIME] Failed to get composition range: {:?}",
                    error
                ));
                return;
            }
        };

        // Composition範囲の実テキスト量を記録する
        let mut range_buffer = [0u16; 512];
        let mut range_text_len = 0u32;
        match unsafe { range.GetText(ec, 0, &mut range_buffer, &mut range_text_len) } {
            Ok(()) => {
                let copied = (range_text_len as usize).min(range_buffer.len());
                log(&format!(
                    "[SamoyedIME] Composition range text: len_utf16={}, text='{}'",
                    range_text_len,
                    String::from_utf16_lossy(&range_buffer[..copied])
                ));
            }
            Err(error) => {
                log(&format!(
                    "[SamoyedIME] Failed to get composition range text: {:?}",
                    error
                ));
            }
        }

        // 末尾スペースを含む場合はホストウィンドウを記録する
        let display_text_for_host = ime_state.get_display_text();
        if display_text_for_host.ends_with([' ', '\u{3000}']) {
            let foreground =
                unsafe { windows::Win32::UI::WindowsAndMessaging::GetForegroundWindow() };
            let mut class_buffer = [0u16; 256];
            let class_len = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetClassNameW(
                    foreground,
                    &mut class_buffer,
                )
            };
            let mut title_buffer = [0u16; 256];
            let title_len = unsafe {
                windows::Win32::UI::WindowsAndMessaging::GetWindowTextW(
                    foreground,
                    &mut title_buffer,
                )
            };
            log(&format!(
                "[SamoyedIME] HostWindow: class='{}', title='{}'",
                String::from_utf16_lossy(
                    &class_buffer[..(class_len.max(0) as usize).min(class_buffer.len())]
                ),
                String::from_utf16_lossy(
                    &title_buffer[..(title_len.max(0) as usize).min(title_buffer.len())]
                )
            ));
        }

        // 古い表示属性をすべて削除する。
        if let Err(error) = clear_display_attribute(&self.context, ec, &range) {
            log(&format!(
                "[SamoyedIME] Failed to clear display attributes: {:?}",
                error
            ));
            return;
        }

        let full_len_utf16 = ime_state.get_display_text().encode_utf16().count();

        // 辞書変換中でなければComposition全体を点線にする。
        let Some(segments) = ime_state
            .get_dictionary_display_segments()
            .filter(|segments| !segments.is_empty())
        else {
            if let Err(error) =
                set_display_attribute(&self.context, ec, &range, &GUID_SAMOYED_DISPLAY_ATTR_INPUT)
            {
                log(&format!(
                    "[SamoyedIME] Failed to set input display attribute: {:?}",
                    error
                ));
            }

            // 末尾文字の範囲へ表示属性が保存されたかどうかを確認する
            if full_len_utf16 > 0 {
                let expected_atom = register_guid_atom(&GUID_SAMOYED_DISPLAY_ATTR_INPUT)
                    .map(|atom| atom as i32)
                    .unwrap_or(-1);
                let last_start = full_len_utf16 - 1;
                let last_atom = match unsafe {
                    Self::create_composition_subrange(&range, ec, last_start, full_len_utf16)
                } {
                    Ok(Some(last_range)) => {
                        query_display_attribute_atom(&self.context, ec, &last_range)
                            .map(|atom| format!("{:?}", atom))
                            .unwrap_or_else(|error| format!("Err({:?})", error))
                    }
                    Ok(None) => "no-range".to_string(),
                    Err(error) => format!("Err({:?})", error),
                };
                log(&format!(
                    "[SamoyedIME] DisplayAttrCheckAfterSet: expected_atom={}, last_char_atom={}",
                    expected_atom, last_atom
                ));
            }

            return;
        };

        // 文節ごとに表示属性を設定する。
        for (start_utf16, end_utf16, is_selected) in segments {
            if start_utf16 >= end_utf16 {
                continue;
            }

            let segment_range = match unsafe {
                Self::create_composition_subrange(&range, ec, start_utf16, end_utf16)
            } {
                Ok(Some(range)) => range,
                Ok(None) => {
                    log("[SamoyedIME] Failed to create exact segment range");
                    continue;
                }
                Err(error) => {
                    log(&format!(
                        "[SamoyedIME] Failed to create segment range: {:?}",
                        error
                    ));
                    continue;
                }
            };

            let attribute_guid = if is_selected {
                &GUID_SAMOYED_DISPLAY_ATTR_TARGET_CONVERTED
            } else {
                &GUID_SAMOYED_DISPLAY_ATTR_CONVERTED
            };

            if let Err(error) =
                set_display_attribute(&self.context, ec, &segment_range, attribute_guid)
            {
                log(&format!(
                    "[SamoyedIME] Failed to set segment display attribute: {:?}",
                    error
                ));
            }
        }
    }

    /// Composition内の指定されたUTF-16範囲を取得する。
    ///
    /// start_utf16: 開始位置
    /// end_utf16: 終了位置
    ///
    /// 戻り値:
    /// - Some(range): 正確な範囲を取得できた場合
    /// - None: 指定位置まで移動できなかった場合
    unsafe fn create_composition_subrange(
        composition_range: &ITfRange,
        ec: u32,
        start_utf16: usize,
        end_utf16: usize,
    ) -> WinResult<Option<ITfRange>> {
        let (Ok(start), Ok(end)) = (i32::try_from(start_utf16), i32::try_from(end_utf16)) else {
            log("[SamoyedIME] Display attribute range exceeds i32");
            return Ok(None);
        };

        if start >= end {
            return Ok(None);
        }

        let range = unsafe { composition_range.Clone()? };

        unsafe {
            // Compositionの先頭位置に両端を合わせる
            range.Collapse(ec, TF_ANCHOR_START)?;

            // 終了位置までEndアンカーを移動する
            let mut shifted_end = 0;

            range.ShiftEnd(ec, end, &mut shifted_end, null())?;

            if shifted_end != end {
                log(&format!(
                    "[SamoyedIME] End anchor shift mismatch: requested={}, actual={}",
                    end, shifted_end
                ));
                return Ok(None);
            }

            // 開始位置までStartアンカーを移動する
            let mut shifted_start = 0;

            range.ShiftStart(ec, start, &mut shifted_start, null())?;

            if shifted_start != start {
                log(&format!(
                    "[SamoyedIME] Start anchor shift mismatch: requested={}, actual={}",
                    start, shifted_start
                ));
                return Ok(None);
            }
        }

        Ok(Some(range))
    }

    /// 候補一覧UIを現在のime_core状態へ同期する。
    ///
    /// 引数:
    /// * `ime_state`: 現在のime_core状態
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_FAIL)`: 失敗した場合
    fn sync_candidate_ui(&self, ime_state: &ImeState) -> WinResult<()> {
        let candidates = ime_state.get_dictionary_candidates();
        let selection = ime_state.get_dictionary_candidate_index();
        log(&format!(
            "[SamoyedIME] Candidate UI sync: count={}, selection={:?}",
            candidates.len(),
            selection
        ));
        let (thread_mgr, current_id, current_state) = {
            let state = self.state.lock().unwrap();
            (
                state.thread_mgr.clone(),
                state.candidate_ui_id,
                state.candidate_ui_state.clone(),
            )
        };

        let Some(thread_mgr) = thread_mgr else {
            log("[SamoyedIME] Candidate UI sync skipped: no thread manager");
            return Ok(());
        };
        let ui_manager: ITfUIElementMgr = match thread_mgr.cast() {
            Ok(manager) => manager,
            Err(error) => {
                log(&format!(
                    "[SamoyedIME] Candidate UI manager cast failed: {:?}",
                    error
                ));
                return Err(error);
            }
        };

        if !candidates.is_empty() {
            if let (Some(id), Some(current_state)) = (current_id, current_state) {
                CandidateListUi::update(
                    &current_state,
                    candidates.to_vec(),
                    selection.unwrap_or(0),
                );
                unsafe { ui_manager.UpdateUIElement(id)? };
                return Ok(());
            }

            let document_mgr = unsafe { self.context.GetDocumentMgr()? };
            let (candidate_element, candidate_state) =
                CandidateListUi::new(document_mgr, candidates.to_vec(), selection.unwrap_or(0));
            let ui_element: ITfUIElement = candidate_element.cast()?;
            let mut show = BOOL(1);
            let mut id = 0u32;
            if let Err(error) =
                unsafe { ui_manager.BeginUIElement(&ui_element, &mut show, &mut id) }
            {
                log(&format!("[SamoyedIME] BeginUIElement failed: {:?}", error));
                return Err(error);
            }
            log(&format!(
                "[SamoyedIME] Candidate UI started: id={}, show={}",
                id,
                show.as_bool()
            ));
            if show.as_bool() {
                unsafe { ui_element.Show(true)? };
            }

            let mut state = self.state.lock().unwrap();
            state.candidate_ui = Some(candidate_element);
            state.candidate_ui_state = Some(candidate_state);
            state.candidate_ui_id = Some(id);
            return Ok(());
        }

        if let Some(id) = current_id {
            unsafe { ui_manager.EndUIElement(id)? };
            let mut state = self.state.lock().unwrap();
            state.candidate_ui = None;
            state.candidate_ui_state = None;
            state.candidate_ui_id = None;
        }

        Ok(())
    }

    /// 候補一覧UIを終了する。
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_FAIL)`: 失敗した場合
    fn end_candidate_ui(&self) -> WinResult<()> {
        candidate_window::hide();
        let (thread_mgr, id) = {
            let state = self.state.lock().unwrap();
            (state.thread_mgr.clone(), state.candidate_ui_id)
        };

        if let (Some(thread_mgr), Some(id)) = (thread_mgr, id) {
            let ui_manager: ITfUIElementMgr = thread_mgr.cast()?;
            unsafe { ui_manager.EndUIElement(id)? };
        }

        let mut state = self.state.lock().unwrap();
        state.candidate_ui = None;
        state.candidate_ui_state = None;
        state.candidate_ui_id = None;
        Ok(())
    }

    /// 表示用のCompositionテキストをUTF-16へ変換する。
    ///
    /// 末尾スペースで終わる場合、ホストによっては末尾スペースの下線が
    /// 描画されないため、空白として扱われない不可視の結合文字（結合用ゼロ幅文字）を
    /// 末尾へ付加して末尾スペースを行末の空白ではなく通常の文字として扱わせる。
    ///
    /// 引数
    /// * `text`: 未確定文字列
    ///
    /// 戻り値
    /// * `Vec<u16>`: 表示用UTF-16文字列
    fn display_utf16_text(text: &str) -> Vec<u16> {
        let mut utf16_text: Vec<u16> = text.encode_utf16().collect();

        if text.ends_with([' ', '\u{3000}']) {
            utf16_text.push(0x034F);
        }

        utf16_text
    }

    /// Compositionを開始する。
    ///
    /// 引数
    /// * `ec`: EditContext
    /// * `text`: 未確定文字列
    /// * `cursor_pos`: カーソル位置
    ///
    /// 戻り値
    /// * `ITfComposition`: 開始したComposition
    unsafe fn start_composition(
        &self,
        ec: u32,
        text: &str,
        cursor_pos: usize,
    ) -> WinResult<ITfComposition> {
        // InsertTextAtSelection(QUERYONLY)で、コンポジション開始用の範囲を取得する
        let insert_at_selection: windows::Win32::UI::TextServices::ITfInsertAtSelection =
            self.context.cast()?;

        let range = unsafe {
            insert_at_selection.InsertTextAtSelection(
                ec,
                windows::Win32::UI::TextServices::TF_IAS_QUERYONLY,
                &[],
            )?
        };

        // Compositionを開始
        let context_composition: ITfContextComposition = self.context.cast()?;

        let sink: ITfCompositionSink = SamoyedIMECompositionSink::new(self.state.clone()).into();

        let composition = unsafe { context_composition.StartComposition(ec, &range, &sink)? };

        log("[SamoyedIME] StartComposition succeeded");

        // 初期テキストを書き込む
        let utf16_text = Self::display_utf16_text(text);

        let composition_range = unsafe { composition.GetRange()? };

        unsafe {
            composition_range.SetText(ec, 0, &utf16_text)?;
        };

        log(&format!(
            "[SamoyedIME] Initial composition text inserted: '{}'",
            text
        ));

        // カーソル位置を設定する
        let cursor_pos_utf16 = Self::cursor_pos_to_utf16(text, cursor_pos);

        unsafe { Self::update_selection(&self.context, ec, &composition, cursor_pos_utf16)? };

        Ok(composition)
    }

    /// Compositionのテキストを更新する。
    ///
    /// 引数
    /// * `ec`: EditContext
    /// * `composition`: Composition
    /// * `text`: 未確定文字列
    ///
    /// 戻り値
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_FAIL)`: 失敗した場合
    unsafe fn set_composition_text(
        &self,
        ec: u32,
        composition: &ITfComposition,
        text: &str,
    ) -> WinResult<()> {
        let utf16_text = Self::display_utf16_text(text);

        let range = unsafe { composition.GetRange()? };

        unsafe {
            range.SetText(ec, 0, &utf16_text)?;
        };

        log(&format!(
            "[SamoyedIME] Composition text updated: '{}'",
            text
        ));

        Ok(())
    }

    /// Compositionのテキストを削除する。
    ///
    /// 引数
    /// * `ec`: EditContext
    /// * `composition`: Composition
    ///
    /// 戻り値
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_FAIL)`: 失敗した場合
    unsafe fn clear_composition_text(
        &self,
        ec: u32,
        composition: &ITfComposition,
    ) -> WinResult<()> {
        let range = unsafe { composition.GetRange()? };

        let _ = clear_display_attribute(&self.context, ec, &range);
        unsafe { range.SetText(ec, 0, &[])? };
        unsafe { composition.EndComposition(ec)? };

        Ok(())
    }

    /// Selectionを更新する。
    ///
    /// 引数:
    /// * `context` - Context
    /// * `ec` - EditContext
    /// * `composition` - Composition
    /// * `cursor_pos_utf16` - UTF-16単位のカーソル位置
    ///
    /// 戻り値:
    /// * `Ok(())` : 成功した場合
    /// * `Err(E_FAIL)` : 失敗した場合
    unsafe fn update_selection(
        context: &ITfContext,
        ec: u32,
        composition: &ITfComposition,
        cursor_pos_utf16: usize,
    ) -> WinResult<()> {
        let range = unsafe { composition.GetRange()? };

        let cursor_range = unsafe { range.Clone()? };

        unsafe { cursor_range.Collapse(ec, TF_ANCHOR_START)? };

        let mut shifted = 0;

        unsafe { cursor_range.ShiftEnd(ec, cursor_pos_utf16 as i32, &mut shifted, null())? };

        if shifted != cursor_pos_utf16 as i32 {
            log(&format!(
                "[SamoyedIME] Cursor shift mismatch: requested={}, actual={}",
                cursor_pos_utf16, shifted
            ));
        }

        unsafe { cursor_range.Collapse(ec, TF_ANCHOR_END)? };

        let selection = TF_SELECTION {
            range: ManuallyDrop::new(Some(cursor_range)),
            style: Default::default(),
        };

        unsafe { context.SetSelection(ec, &[selection])? };

        log(&format!(
            "[SamoyedIME] Selection updated: cursor_pos_utf16={}",
            cursor_pos_utf16
        ));

        Ok(())
    }

    /// 文字単位のカーソル位置をUTF-16単位へ変換する。
    ///
    /// 引数
    /// * `text`: テキスト
    /// * `cursor_pos`: 文字単位のカーソル位置
    ///
    /// 戻り値
    /// * `usize`: UTF-16単位のカーソル位置
    fn cursor_pos_to_utf16(text: &str, cursor_pos: usize) -> usize {
        text.chars().take(cursor_pos).map(char::len_utf16).sum()
    }

    /// 未確定文字列が無い場合にスペースを確定文字列として挿入する。
    ///
    /// 引数
    /// * `ec`: EditContext
    /// * `is_shift`: Shiftキーが押下されているかどうか
    ///
    /// 戻り値
    /// * `Ok(())`: 成功した場合
    /// * `Err(_)`: 失敗した場合
    unsafe fn insert_committed_space(&self, ec: u32, is_shift: bool) -> WinResult<()> {
        let space_text = {
            let mut state = self.state.lock().unwrap();
            state.ime_state.input_space(is_shift)
        };

        if space_text.is_empty() {
            return Ok(());
        }

        let utf16_text: Vec<u16> = space_text.encode_utf16().collect();

        let insert_at_selection: windows::Win32::UI::TextServices::ITfInsertAtSelection =
            self.context.cast()?;

        // InsertTextAtSelection(QUERYONLY)で挿入位置の範囲を取得し、SetTextで確定文字列を挿入する
        let range = unsafe {
            insert_at_selection.InsertTextAtSelection(
                ec,
                windows::Win32::UI::TextServices::TF_IAS_QUERYONLY,
                &[],
            )?
        };

        log("[SamoyedIME] Inserting committed space via SetText");

        unsafe {
            range.SetText(ec, 0, &utf16_text)?;
        };

        // 挿入したスペースの直後へ選択範囲を折り畳む
        let cursor_range = unsafe { range.Clone()? };
        unsafe { cursor_range.Collapse(ec, TF_ANCHOR_END)? };

        let selection = TF_SELECTION {
            range: ManuallyDrop::new(Some(cursor_range)),
            style: Default::default(),
        };

        unsafe { self.context.SetSelection(ec, &[selection])? };

        log("[SamoyedIME] Committed space inserted without Composition");

        Ok(())
    }

    /// テキストを確定する。
    ///
    /// 引数
    /// * `ec`: EditContext
    ///
    /// 戻り値
    /// * `Ok(())`: 成功した場合
    /// * `Err(_)`: 失敗した場合
    unsafe fn commit(&self, ec: u32) -> WinResult<()> {
        unsafe {
            self.update_state_and_text(ec, |ime_state| {
                ime_state.resolve_pending_input();
            })?;
        }

        self.end_candidate_ui()?;
        let composition = {
            let state = self.state.lock().unwrap();
            state.composition.clone()
        };

        if let Some(composition) = composition {
            // 確定前に表示用に付加した不可視文字を除いた実テキストへ戻す
            let (committed_text, cursor_pos) = {
                let state = self.state.lock().unwrap();
                (
                    state.ime_state.get_display_text(),
                    state.ime_state.get_cursor_pos(),
                )
            };
            let committed_utf16: Vec<u16> = committed_text.encode_utf16().collect();

            unsafe {
                if let Ok(range) = composition.GetRange() {
                    let _ = clear_display_attribute(&self.context, ec, &range);

                    // 不可視文字が付加されている場合だけ置換し、カーソル位置を復元する
                    // 置換だけではホスト側の選択位置が先頭へ戻ってしまうため
                    if committed_text.ends_with([' ', '\u{3000}']) {
                        let _ = range.SetText(ec, 0, &committed_utf16);
                        let cursor_pos_utf16 =
                            Self::cursor_pos_to_utf16(&committed_text, cursor_pos);
                        let _ = Self::update_selection(
                            &self.context,
                            ec,
                            &composition,
                            cursor_pos_utf16,
                        );
                    }
                }
                composition.EndComposition(ec)?;
            }
        }

        // Compositionが無い場合でも未変換ローマ字は破棄
        let mut state = self.state.lock().unwrap();
        state.composition = None;
        state.ime_state.clear();

        Ok(())
    }

    /// テキストを削除する。
    ///
    /// 引数
    /// * `ec` - EditContext
    ///
    /// 戻り値
    /// * `Ok(())` : 成功した場合
    /// * `Err(E_FAIL)` : 失敗した場合
    unsafe fn clear(&self, ec: u32) -> WinResult<()> {
        self.end_candidate_ui()?;
        let composition = {
            let state = self.state.lock().unwrap();
            state.composition.clone()
        };

        if let Some(composition) = composition {
            let range = unsafe { composition.GetRange()? };

            let _ = clear_display_attribute(&self.context, ec, &range);
            unsafe { range.SetText(ec, 0, &[])? };
            unsafe { composition.EndComposition(ec)? };
        }

        let mut state = self.state.lock().unwrap();

        state.composition = None;
        state.ime_state.clear();

        Ok(())
    }

    /// IMEの開閉状態を変更する。
    ///
    /// 引数
    /// * `ec`: EditContext
    /// * `is_open`: 新しい開閉状態
    ///
    /// 戻り値
    /// * `Ok(())`: 成功した場合
    /// * `Err(_)`: 確定またはコンパートメント更新に失敗した場合
    unsafe fn set_open(
        &self,
        ec: u32,
        is_open: bool,
        target_mode: Option<InputMode>,
    ) -> WinResult<()> {
        // 閉じる場合は未確定文字列を確定してから状態を切り替える
        if !is_open {
            unsafe { self.commit(ec)? };
        } else {
            let mut state = self.state.lock().unwrap();
            let mode = target_mode.unwrap_or(InputMode::Hiragana);
            state.ime_state.set_input_mode(mode);
        }

        // コンパートメントと is_open を同時に更新する
        SharedState::set_keyboard_open(&self.state, is_open)?;

        log(&format!(
            "[SamoyedIME] SetOpen: is_open={}, mode={:?}",
            is_open, target_mode
        ));

        Ok(())
    }
}
