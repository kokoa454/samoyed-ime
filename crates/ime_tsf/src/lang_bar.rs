use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use windows::Win32::Foundation::{COLORREF, E_POINTER, HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::TextServices::{
    ITfContext, ITfLangBarItem, ITfLangBarItem_Impl, ITfLangBarItemButton,
    ITfLangBarItemButton_Impl, ITfLangBarItemSink, ITfMenu, ITfSource, ITfSource_Impl,
    TF_LANGBARITEMINFO, TF_LBI_CLK_LEFT, TF_LBI_CLK_RIGHT, TF_LBI_DESC_MAXLEN,
    TF_LBI_STYLE_BTN_BUTTON, TF_LBI_STYLE_SHOWNINTRAY, TF_LBI_STYLE_TEXTCOLORICON,
    TF_LBMENUF_RADIOCHECKED, TF_LBMENUF_SEPARATOR, TfLBIClick,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuRadioItem, CreateIconIndirect, CreatePopupMenu, CreateWindowExW,
    DestroyMenu, DestroyWindow, GetCursorPos, HICON, ICONINFO, MF_BYCOMMAND, MF_SEPARATOR,
    MF_STRING, PostMessageW, SW_SHOWNORMAL, SetForegroundWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
    TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenuEx, WM_NULL, WS_EX_TOOLWINDOW, WS_POPUP,
};
use windows::core::{BOOL, GUID, Interface, PCWSTR, Ref, Result as WinResult, implement, w};

use ime_core::{InputMode, InputStyle, ModeCommand};

use crate::CLSID_SAMOYED_IME;
use crate::edit_session::EditAction;
use crate::logging::log;
use crate::text_input_processor::SharedState;

const LF_FACESIZE: usize = 32; // フォントフェイス名の最大バイト数

const MENU_ID_HIRAGANA: u32 = 1;
const MENU_ID_FULL_KATAKANA: u32 = 2;
const MENU_ID_HALF_KATAKANA: u32 = 3;
const MENU_ID_FULL_ALPHA: u32 = 4;
const MENU_ID_HALF_ALPHA: u32 = 5;
const MENU_ID_IME_OFF: u32 = 6;
const MENU_ID_SETTINGS: u32 = 7;
const MENU_ID_INPUT_STYLE_ROMAJI: u32 = 8;
const MENU_ID_INPUT_STYLE_KANA: u32 = 9;

/// トレイ右クリックメニューの項目
enum TrayMenuItem {
    Command {
        id: u32,             // メニューID
        label: &'static str, // 表示用文字列
        checked: bool,       // チェック状態
    },
    Separator,
}

/// トレイ右クリックメニューに表示する項目一覧を生成する。
///
/// 引数:
/// * `mode`: 現在の入力モード
/// * `is_open`: IMEがONかどうか
///
/// 戻り値:
/// * `Vec<TrayMenuItem>`: メニュー項目の一覧
fn tray_menu_items(mode: InputMode, is_open: bool, input_style: InputStyle) -> Vec<TrayMenuItem> {
    vec![
        TrayMenuItem::Command {
            id: MENU_ID_HIRAGANA,
            label: "ひらがな (あ)",
            checked: is_open && mode == InputMode::Hiragana,
        },
        TrayMenuItem::Command {
            id: MENU_ID_FULL_KATAKANA,
            label: "全角カタカナ (ア)",
            checked: is_open && mode == InputMode::FullWidthKatakana,
        },
        TrayMenuItem::Command {
            id: MENU_ID_HALF_KATAKANA,
            label: "半角カタカナ (ｱ)",
            checked: is_open && mode == InputMode::HalfWidthKatakana,
        },
        TrayMenuItem::Command {
            id: MENU_ID_FULL_ALPHA,
            label: "全角英数 (Ａ)",
            checked: is_open && mode == InputMode::FullWidthAlphanumeric,
        },
        TrayMenuItem::Command {
            id: MENU_ID_HALF_ALPHA,
            label: "半角英数 (_A)",
            checked: is_open && mode == InputMode::HalfWidthAlphanumeric,
        },
        TrayMenuItem::Separator,
        TrayMenuItem::Command {
            id: MENU_ID_IME_OFF,
            label: "IMEオフ (A)",
            checked: !is_open,
        },
        TrayMenuItem::Separator,
        TrayMenuItem::Command {
            id: MENU_ID_INPUT_STYLE_ROMAJI,
            label: "ローマ字入力",
            checked: input_style == InputStyle::Romaji,
        },
        TrayMenuItem::Command {
            id: MENU_ID_INPUT_STYLE_KANA,
            label: "かな入力",
            checked: input_style == InputStyle::Kana,
        },
        TrayMenuItem::Separator,
        TrayMenuItem::Command {
            id: MENU_ID_SETTINGS,
            label: "設定...",
            checked: false,
        },
    ]
}

/// メニューIDから入力モードを取得する。
///
/// 引数:
/// * `id`: メニューID
///
/// 戻り値:
/// * `Option<InputMode>`: 入力モードが対応する場合は Some(mode), それ以外は None
fn menu_id_to_input_mode(id: u32) -> Option<InputMode> {
    match id {
        MENU_ID_HIRAGANA => Some(InputMode::Hiragana),
        MENU_ID_FULL_KATAKANA => Some(InputMode::FullWidthKatakana),
        MENU_ID_HALF_KATAKANA => Some(InputMode::HalfWidthKatakana),
        MENU_ID_FULL_ALPHA => Some(InputMode::FullWidthAlphanumeric),
        MENU_ID_HALF_ALPHA => Some(InputMode::HalfWidthAlphanumeric),
        _ => None,
    }
}

/// メニューIDから入力方式を取得する。
///
/// 引数:
/// * `id`: メニューID
///
/// 戻り値:
/// * `Option<InputStyle>`: 入力方式が対応する場合は Some(style), それ以外は None
fn menu_id_to_input_style(id: u32) -> Option<InputStyle> {
    match id {
        MENU_ID_INPUT_STYLE_ROMAJI => Some(InputStyle::Romaji),
        MENU_ID_INPUT_STYLE_KANA => Some(InputStyle::Kana),
        _ => None,
    }
}

/// 入力モードに対応する表示情報
///
/// 引数:
/// * `mode`: 入力モード
/// * `is_open`: IMEがONかどうか
///
/// 戻り値:
/// * `(&'static str, &'static str)`: (表示用テキスト, ツールチップ文字列)
pub(crate) fn mode_to_info(mode: InputMode, is_open: bool) -> (&'static str, &'static str) {
    if !is_open {
        return ("A", "IMEオフ");
    }

    match mode {
        InputMode::Hiragana => ("あ", "ひらがな"),
        InputMode::FullWidthKatakana => ("ア", "全角カタカナ"),
        InputMode::HalfWidthKatakana => ("ｱ", "半角カタカナ"),
        InputMode::FullWidthAlphanumeric => ("Ａ", "全角英数"),
        InputMode::HalfWidthAlphanumeric => ("_A", "半角英数"),
    }
}
/// Windows 公式の入力モード用言語バーアイテム GUID (`GUID_LBI_INPUTMODE`)
pub const GUID_LBI_INPUTMODE: GUID = GUID::from_u128(0x2c77a81e_41cc_4178_a3a7_5f8a987568e6);

#[implement(ITfLangBarItem, ITfLangBarItemButton, ITfSource)]
pub struct SamoyedLangBarItem {
    state: Arc<Mutex<SharedState>>, // バーの状態
    guid: GUID,                     // バーのGUID
}

impl SamoyedLangBarItem {
    pub fn new(state: Arc<Mutex<SharedState>>) -> Self {
        Self {
            state,
            guid: GUID_LBI_INPUTMODE,
        }
    }

    /// 変更時に呼び出して表示を更新する。
    pub fn update(&self) {
        SharedState::notify_lang_bar_update(&self.state);
    }

    /// 現在のフォーカスコンテキストを取得する。
    ///
    /// 戻り値:
    /// * `Option<ITfContext>`: フォーカスコンテキストが取得できた場合は Some(context), それ以外は None
    fn focused_context(&self) -> Option<ITfContext> {
        let thread_mgr = {
            let state = self.state.lock().unwrap();
            state.thread_mgr.clone()
        };

        let Some(thread_mgr) = thread_mgr else {
            log("[SamoyedIME] LangBarItem has no thread manager");
            return None;
        };

        let document_mgr = match unsafe { thread_mgr.GetFocus() } {
            Ok(doc) => doc,
            Err(error) => {
                log(&format!(
                    "[SamoyedIME] Could not get focused TSF document: {:?}",
                    error
                ));
                return None;
            }
        };

        match unsafe { document_mgr.GetTop() } {
            Ok(context) => Some(context),
            Err(error) => {
                log(&format!(
                    "[SamoyedIME] Could not get focused TSF context: {:?}",
                    error
                ));
                None
            }
        }
    }

    /// コンテキストが利用可能ならEditSession経由で操作し、無ければ直接状態を更新する。
    ///
    /// 引数:
    /// * `is_open`: IMEがONかどうか
    /// * `input_style`: 現在の入力方式
    /// * `target_mode`: 変更する入力モード（Noneの場合は変更しない）
    /// * `command`: モード変更コマンド（Noneの場合は変更しない）
    fn request_open_or_mode_change(
        &self,
        is_open: bool,
        target_mode: Option<InputMode>,
        command: Option<ModeCommand>,
    ) {
        if let Some(context) = self.focused_context() {
            let action = if let Some(cmd) = command {
                EditAction::ApplyModeCommand(cmd)
            } else {
                EditAction::SetOpen(is_open, target_mode)
            };

            if SharedState::request_edit_session(self.state.clone(), &context, action).is_ok() {
                return;
            }
        }

        if let Some(cmd) = command {
            {
                let mut state = self.state.lock().unwrap();
                state.ime_state.apply_mode_command(cmd);
            }
            SharedState::sync_input_mode_compartment(&self.state);
        } else {
            if is_open {
                let mut state = self.state.lock().unwrap();
                let mode = target_mode.unwrap_or(InputMode::Hiragana);
                state.ime_state.set_input_mode(mode);
            }
            if let Err(error) = SharedState::set_keyboard_open(&self.state, is_open) {
                log(&format!(
                    "[SamoyedIME] Could not set keyboard open state: {:?}",
                    error
                ));
                let mut state = self.state.lock().unwrap();
                state.is_open = is_open;
            }
        }

        self.update();
    }

    /// 入力方式を変更し、設定ファイルへ保存する。
    ///
    /// 引数:
    /// * `style`: 変更する入力方式
    fn request_input_style_change(&self, style: InputStyle) {
        {
            let mut state = self.state.lock().unwrap();
            state.settings.input_style = style;
            if let Err(error) = state.settings.save() {
                log(&format!(
                    "[SamoyedIME] Could not save settings: {:?}",
                    error
                ));
            }
        }

        if let Some(context) = self.focused_context() {
            if SharedState::request_edit_session(
                self.state.clone(),
                &context,
                EditAction::SetInputStyle(style),
            )
            .is_ok()
            {
                return;
            }
        }

        {
            let mut state = self.state.lock().unwrap();
            state.ime_state.set_input_style(style);
        }
        SharedState::sync_input_mode_compartment(&self.state);
        self.update();
    }

    /// トレイメニューの選択項目を実行する。
    ///
    /// 引数:
    /// * `command_id`: 選択されたメニューID
    fn execute_menu_command(&self, command_id: u32) {
        if let Some(style) = menu_id_to_input_style(command_id) {
            self.request_input_style_change(style);
            return;
        }

        if command_id == MENU_ID_SETTINGS {
            launch_settings();
            return;
        }

        if command_id == MENU_ID_IME_OFF {
            self.request_open_or_mode_change(false, None, None);
            return;
        }

        let Some(target_mode) = menu_id_to_input_mode(command_id) else {
            return;
        };

        let is_open = self.state.lock().unwrap().is_open;
        if is_open {
            self.request_open_or_mode_change(
                true,
                None,
                Some(ModeCommand::SetInputMode(target_mode)),
            );
        } else {
            self.request_open_or_mode_change(true, Some(target_mode), None);
        }
    }
}

impl ITfLangBarItem_Impl for SamoyedLangBarItem_Impl {
    /// LangBarItem の情報を取得する。
    ///
    /// pinfo: LangBarItem の情報を格納するポインタ。
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_POINTER)`: pinfo が NULL の場合
    fn GetInfo(&self, pinfo: *mut TF_LANGBARITEMINFO) -> WinResult<()> {
        log("[SamoyedIME] LangBarItem::GetInfo called");
        if pinfo.is_null() {
            return Err(E_POINTER.into());
        }

        unsafe {
            (*pinfo).clsidService = CLSID_SAMOYED_IME; // TextService の CLSID
            (*pinfo).guidItem = self.guid;
            (*pinfo).dwStyle =
                TF_LBI_STYLE_BTN_BUTTON | TF_LBI_STYLE_SHOWNINTRAY | TF_LBI_STYLE_TEXTCOLORICON;
            (*pinfo).ulSort = 0;

            let state = self.state.lock().unwrap();
            let (text, _) = mode_to_info(state.ime_state.get_input_mode(), state.is_open);

            let mut label = [0u16; TF_LBI_DESC_MAXLEN as usize];
            for (i, c) in text.encode_utf16().enumerate() {
                if i < label.len() - 1 {
                    label[i] = c;
                }
            }
            (*pinfo).szDescription = label;
        }

        Ok(())
    }

    /// LangBarItem のステータスを取得する。
    ///
    /// 戻り値:
    /// * `Ok(0)`: 成功した場合
    fn GetStatus(&self) -> WinResult<u32> {
        log("[SamoyedIME] LangBarItem::GetStatus called");
        Ok(0)
    }

    /// LangBarItem を表示するかどうかを設定する。
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    fn Show(&self, _bshow: BOOL) -> WinResult<()> {
        Ok(())
    }

    /// LangBarItem のツールチップ文字列を取得する。
    ///
    /// 戻り値:
    /// * `Ok(tooltip)`: 成功した場合
    fn GetTooltipString(&self) -> WinResult<windows::core::BSTR> {
        let state = self.state.lock().unwrap();
        let (_, tooltip) = mode_to_info(state.ime_state.get_input_mode(), state.is_open);
        Ok(tooltip.into())
    }
}

impl ITfLangBarItemButton_Impl for SamoyedLangBarItem_Impl {
    /// LangBarItem がクリックされたときの処理。
    ///
    /// _click: クリックの種類。
    /// _pt: クリックした位置。
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_POINTER)`: _pt が NULL の場合
    fn OnClick(&self, click: TfLBIClick, pt: &POINT, _prcarea: *const RECT) -> WinResult<()> {
        if click == TF_LBI_CLK_RIGHT {
            let (mode, is_open, input_style) = {
                let state = self.state.lock().unwrap();
                (
                    state.ime_state.get_input_mode(),
                    state.is_open,
                    state.ime_state.get_input_style(),
                )
            };
            if let Some(command_id) = show_fallback_popup_menu(*pt, mode, is_open, input_style) {
                self.execute_menu_command(command_id);
            }
            return Ok(());
        }

        if click != TF_LBI_CLK_LEFT {
            return Ok(());
        }

        let is_open = self.state.lock().unwrap().is_open;
        if is_open {
            self.request_open_or_mode_change(true, None, Some(ModeCommand::SwitchKanaType));
        } else {
            self.request_open_or_mode_change(true, Some(InputMode::Hiragana), None);
        }

        Ok(())
    }

    /// LangBarItem のメニューが初期化されたときの処理。
    ///
    /// pmenu: メニューのポインタ
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    fn InitMenu(&self, pmenu: Ref<'_, ITfMenu>) -> WinResult<()> {
        log("[SamoyedIME] LangBarItem::InitMenu called");
        let Some(menu) = pmenu.as_ref() else {
            return Ok(());
        };

        let (mode, is_open, input_style) = {
            let state = self.state.lock().unwrap();
            (
                state.ime_state.get_input_mode(),
                state.is_open,
                state.ime_state.get_input_style(),
            )
        };

        for item in tray_menu_items(mode, is_open, input_style) {
            match item {
                TrayMenuItem::Command { id, label, checked } => {
                    let flags = if checked { TF_LBMENUF_RADIOCHECKED } else { 0 };
                    let text: Vec<u16> = label.encode_utf16().collect();
                    unsafe {
                        menu.AddMenuItem(
                            id,
                            flags,
                            HBITMAP::default(),
                            HBITMAP::default(),
                            &text,
                            std::ptr::null_mut(),
                        )?;
                    }
                }
                TrayMenuItem::Separator => unsafe {
                    menu.AddMenuItem(
                        0,
                        TF_LBMENUF_SEPARATOR,
                        HBITMAP::default(),
                        HBITMAP::default(),
                        &[],
                        std::ptr::null_mut(),
                    )?;
                },
            }
        }

        Ok(())
    }

    /// LangBarItem のメニューが選択されたときの処理。
    ///
    /// wid: メニューID。
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    fn OnMenuSelect(&self, wid: u32) -> WinResult<()> {
        log(&format!(
            "[SamoyedIME] LangBarItem::OnMenuSelect called: wid={}",
            wid
        ));
        self.execute_menu_command(wid);
        Ok(())
    }

    /// LangBarItem のアイコンを取得する。
    ///
    /// 戻り値:
    /// * `Ok(icon)`: 成功した場合
    fn GetIcon(&self) -> WinResult<HICON> {
        log("[SamoyedIME] LangBarItem::GetIcon called");
        let state = self.state.lock().unwrap();
        let (text, _) = mode_to_info(state.ime_state.get_input_mode(), state.is_open);

        let hicon = create_text_icon(text);
        if hicon.0.is_null() {
            return Err(windows::core::Error::from(
                windows::Win32::Foundation::E_FAIL,
            ));
        }
        Ok(hicon)
    }

    /// LangBarItem のテキストを取得する。
    ///
    /// 戻り値:
    /// * `Ok(text)`: 成功した場合
    fn GetText(&self) -> WinResult<windows::core::BSTR> {
        log("[SamoyedIME] LangBarItem::GetText called");
        let state = self.state.lock().unwrap();
        let (text, _) = mode_to_info(state.ime_state.get_input_mode(), state.is_open);
        Ok(text.into())
    }
}

impl ITfSource_Impl for SamoyedLangBarItem_Impl {
    /// Sink を追加する。
    ///
    /// riid: Sink のインターフェースID。
    /// punk: Sink のポインタ。
    /// pdwcookie: Cookie を格納するポインタ。
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_INVALIDARG)`: riid が ITfLangBarItemSink::IID でない場合
    /// * `Err(E_INVALIDARG)`: punk が NULL の場合
    fn AdviseSink(
        &self,
        riid: *const GUID,
        punk: Ref<'_, windows::core::IUnknown>,
    ) -> WinResult<u32> {
        log("[SamoyedIME] LangBarItem::AdviseSink called");
        if riid.is_null() {
            return Err(E_POINTER.into());
        }

        let riid = unsafe { *riid };
        if riid != ITfLangBarItemSink::IID {
            return Err(windows::core::Error::new(
                windows::Win32::Foundation::E_INVALIDARG,
                "Unsupported interface",
            ));
        }

        let sink = punk
            .as_ref()
            .ok_or_else(|| {
                windows::core::Error::new(windows::Win32::Foundation::E_INVALIDARG, "null punk")
            })?
            .cast::<ITfLangBarItemSink>()?;

        let mut state = self.state.lock().unwrap();
        let mut cookie = state.next_lang_bar_sink_cookie;
        if cookie == 0 {
            cookie = 1;
        }
        state.next_lang_bar_sink_cookie = cookie.wrapping_add(1).max(1);
        state.lang_bar_item_sinks.push((cookie, sink));

        Ok(cookie)
    }

    /// Sink を削除する。
    ///
    /// dwcookie: Cookie。
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    fn UnadviseSink(&self, dwcookie: u32) -> WinResult<()> {
        let mut state = self.state.lock().unwrap();
        state
            .lang_bar_item_sinks
            .retain(|(cookie, _)| *cookie != dwcookie);
        Ok(())
    }
}

/// ホストがInitMenuではなくOnClick(TF_LBI_CLK_RIGHT)を呼んだ場合のポップアップメニューを表示する。
///
/// 引数:
/// * `pt`: メニューを表示する位置（スクリーン座標）
/// * `mode`: 現在の入力モード
/// * `is_open`: IMEがONかどうか
/// * `input_style`: 現在の入力方式
///
/// 戻り値:
/// * `Option<u32>`: 選択されたメニューID（キャンセルされた場合は None）
fn show_fallback_popup_menu(
    pt: POINT,
    mode: InputMode,
    is_open: bool,
    input_style: InputStyle,
) -> Option<u32> {
    let mut anchor = pt;
    if anchor.x == 0 && anchor.y == 0 {
        let _ = unsafe { GetCursorPos(&mut anchor) };
    }

    let menu = unsafe { CreatePopupMenu() }.ok()?;
    let mut checked_mode_id = None;
    let mut checked_style_id = None;
    for item in tray_menu_items(mode, is_open, input_style) {
        match item {
            TrayMenuItem::Command { id, label, checked } => {
                let wide: Vec<u16> = label.encode_utf16().chain(std::iter::once(0)).collect();
                let _ = unsafe { AppendMenuW(menu, MF_STRING, id as usize, PCWSTR(wide.as_ptr())) };
                if checked && (MENU_ID_HIRAGANA..=MENU_ID_IME_OFF).contains(&id) {
                    checked_mode_id = Some(id);
                }
                if checked && (MENU_ID_INPUT_STYLE_ROMAJI..=MENU_ID_INPUT_STYLE_KANA).contains(&id)
                {
                    checked_style_id = Some(id);
                }
            }
            TrayMenuItem::Separator => {
                let _ = unsafe { AppendMenuW(menu, MF_SEPARATOR, 0, PCWSTR::null()) };
            }
        }
    }

    if let Some(id) = checked_mode_id {
        let _ = unsafe {
            CheckMenuRadioItem(menu, MENU_ID_HIRAGANA, MENU_ID_IME_OFF, id, MF_BYCOMMAND.0)
        };
    }

    if let Some(id) = checked_style_id {
        let _ = unsafe {
            CheckMenuRadioItem(
                menu,
                MENU_ID_INPUT_STYLE_ROMAJI,
                MENU_ID_INPUT_STYLE_KANA,
                id,
                MF_BYCOMMAND.0,
            )
        };
    }

    let owner = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            None,
            None,
        )
    };

    let selected = match owner {
        Ok(hwnd) => unsafe {
            let _ = SetForegroundWindow(hwnd);
            let result = TrackPopupMenuEx(
                menu,
                (TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RETURNCMD | TPM_RIGHTBUTTON).0,
                anchor.x,
                anchor.y,
                hwnd,
                None,
            );
            let _ = PostMessageW(Some(hwnd), WM_NULL, WPARAM(0), LPARAM(0));
            let _ = DestroyWindow(hwnd);
            result.0
        },
        Err(_) => 0,
    };

    let _ = unsafe { DestroyMenu(menu) };
    if selected > 0 {
        Some(selected as u32)
    } else {
        None
    }
}

/// 設定画面を起動する。
fn launch_settings() {
    let dll_path = match crate::get_dll_path() {
        Ok(path) => path,
        Err(error) => {
            log(&format!(
                "[SamoyedIME] Could not locate settings app from IME module: {:?}",
                error
            ));
            return;
        }
    };

    let dll_path = OsString::from_wide(&dll_path[..dll_path.len().saturating_sub(1)]);
    let dll_path = PathBuf::from(dll_path);

    let candidate_names = ["samoyed-ime-settings.exe", "samoyed-ime-installer.exe"];
    let settings_path = candidate_names
        .iter()
        .map(|name| dll_path.with_file_name(name))
        .find(|path| path.is_file());

    let Some(settings_path) = settings_path else {
        log("[SamoyedIME] Settings executable was not found next to ime_tsf.dll");
        return;
    };

    let settings_wide: Vec<u16> = settings_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();

    let result = unsafe {
        ShellExecuteW(
            None,
            w!("open"),
            PCWSTR(settings_wide.as_ptr()),
            w!("--settings"),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };

    if result.0 as isize <= 32 {
        log(&format!(
            "[SamoyedIME] Could not launch settings app (ShellExecuteW={})",
            result.0 as isize
        ));
    }
}

/// 文字を表示するアイコンを作成する。
///
/// 引数
/// * `text`: 表示する文字列
///
/// 戻り値
/// * `HICON`: 作成したアイコン
fn create_text_icon(text: &str) -> HICON {
    // 画面DPIに応じたスモールアイコンサイズを取得（高DPI対応）
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON, SM_CYSMICON};
    let raw_w = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let raw_h = unsafe { GetSystemMetrics(SM_CYSMICON) };
    let w = if raw_w > 0 { raw_w } else { 16 };
    let h = if raw_h > 0 { raw_h } else { 16 };

    unsafe {
        let hwnd = Some(HWND(std::ptr::null_mut()));
        let hdc_screen = GetDC(hwnd);
        if hdc_screen.0.is_null() {
            return HICON(std::ptr::null_mut());
        }

        let hdc_mem = CreateCompatibleDC(Some(hdc_screen));
        if hdc_mem.0.is_null() {
            let _ = ReleaseDC(hwnd, hdc_screen);
            return HICON(std::ptr::null_mut());
        }

        let bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            },
            bmiColors: [Default::default(); 1],
        };

        let mut bits: *mut std::ffi::c_void = std::ptr::null_mut();
        let hbm_color =
            match CreateDIBSection(Some(hdc_screen), &bmi, DIB_RGB_COLORS, &mut bits, None, 0) {
                Ok(bmp) => bmp,
                Err(_) => {
                    let _ = DeleteDC(hdc_mem);
                    let _ = ReleaseDC(hwnd, hdc_screen);
                    return HICON(std::ptr::null_mut());
                }
            };

        let hbm_mask = CreateBitmap(w, h, 1, 1, None);
        if hbm_mask.0.is_null() {
            let _ = DeleteObject(hbm_color.into());
            let _ = DeleteDC(hdc_mem);
            let _ = ReleaseDC(hwnd, hdc_screen);
            return HICON(std::ptr::null_mut());
        }

        let _ = ReleaseDC(hwnd, hdc_screen);

        let mut face = [0u16; LF_FACESIZE];
        // Meiryo UI: 極小サイズのタスクバーアイコンでの視認性が最良
        let face_str = "Meiryo UI";
        for (i, c) in face_str.encode_utf16().enumerate().take(LF_FACESIZE) {
            face[i] = c;
        }

        // フォント高さはアイコン枠の約80%
        let font_height = -((h * 80) / 100).max(10);
        // フォント幅はアイコン枠の約60%
        let font_width = (w * 50) / 100;

        let lf = LOGFONTW {
            lfHeight: font_height,
            lfWidth: font_width,
            lfEscapement: 0,
            lfOrientation: 0,
            lfWeight: 200, // Regular: Google IMEに合わせた細め
            lfItalic: 0,
            lfUnderline: 0,
            lfStrikeOut: 0,
            lfCharSet: FONT_CHARSET(128),
            lfOutPrecision: FONT_OUTPUT_PRECISION(0),
            lfClipPrecision: FONT_CLIP_PRECISION(0),
            lfQuality: CLEARTYPE_QUALITY,
            lfPitchAndFamily: 0,
            lfFaceName: face,
        };

        let h_font = CreateFontIndirectW(&lf);
        if h_font.0.is_null() {
            let _ = DeleteObject(hbm_color.into());
            let _ = DeleteObject(hbm_mask.into());
            let _ = DeleteDC(hdc_mem);
            return HICON(std::ptr::null_mut());
        }

        let old_bmp = SelectObject(hdc_mem, HGDIOBJ(hbm_color.0));
        let old_font = SelectObject(hdc_mem, HGDIOBJ(h_font.0));

        let h_black = CreateSolidBrush(COLORREF(0x00000000));
        let rc = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        FillRect(hdc_mem, &rc, h_black);
        let _ = DeleteObject(HGDIOBJ(h_black.0));

        let _ = SetBkMode(hdc_mem, TRANSPARENT);
        let _ = SetTextColor(hdc_mem, COLORREF(0x00FFFFFF));

        let mut text_wide: Vec<u16> = text.encode_utf16().collect();
        let mut rc_text = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        DrawTextW(
            hdc_mem,
            &mut text_wide,
            &mut rc_text,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let _ = SelectObject(hdc_mem, old_font);
        let _ = SelectObject(hdc_mem, old_bmp);
        let _ = GdiFlush();

        // Pre-multiplied ARGB: ClearTypeのアンチエイリアスを正確にアルファへ変換
        if !bits.is_null() {
            let p = bits as *mut u32;
            for i in 0..(w * h) as usize {
                let pixel = *p.add(i);
                // GDIはBGR順で書き込む（B=bits[0], G=bits[8], R=bits[16]）
                let b = (pixel & 0xFF) as u32;
                let g = ((pixel >> 8) & 0xFF) as u32;
                let r = ((pixel >> 16) & 0xFF) as u32;
                let alpha = r.max(g).max(b);
                if alpha > 0 {
                    *p.add(i) = (alpha << 24) | (alpha << 16) | (alpha << 8) | alpha;
                } else {
                    *p.add(i) = 0x00000000;
                }
            }
        }

        let hdc_mask = CreateCompatibleDC(Some(hdc_mem));
        let old_mask_bmp = SelectObject(hdc_mask, HGDIOBJ(hbm_mask.0));
        let old_mask_font = SelectObject(hdc_mask, HGDIOBJ(h_font.0));

        let h_white_mask = CreateSolidBrush(COLORREF(0x00FFFFFF));
        FillRect(hdc_mask, &rc, h_white_mask);
        let _ = DeleteObject(HGDIOBJ(h_white_mask.0));

        let _ = SetBkMode(hdc_mask, TRANSPARENT);
        let _ = SetTextColor(hdc_mask, COLORREF(0x00000000));

        let mut rc_mask = RECT {
            left: 0,
            top: 0,
            right: w,
            bottom: h,
        };
        DrawTextW(
            hdc_mask,
            &mut text_wide,
            &mut rc_mask,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_NOPREFIX,
        );

        let _ = SelectObject(hdc_mask, old_mask_font);
        let _ = SelectObject(hdc_mask, old_mask_bmp);
        let _ = DeleteDC(hdc_mask);
        let _ = DeleteObject(HGDIOBJ(h_font.0));

        let icon_info = ICONINFO {
            fIcon: true.into(),
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };

        let hicon = match CreateIconIndirect(&icon_info) {
            Ok(icon) => icon,
            Err(_) => HICON(std::ptr::null_mut()),
        };

        let _ = DeleteObject(hbm_color.into());
        let _ = DeleteObject(hbm_mask.into());
        let _ = DeleteDC(hdc_mem);

        hicon
    }
}

//. テスト
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_mode_to_info_when_open() {
        assert_eq!(mode_to_info(InputMode::Hiragana, true), ("あ", "ひらがな"));
        assert_eq!(
            mode_to_info(InputMode::FullWidthKatakana, true),
            ("ア", "全角カタカナ")
        );
        assert_eq!(
            mode_to_info(InputMode::HalfWidthKatakana, true),
            ("ｱ", "半角カタカナ")
        );
        assert_eq!(
            mode_to_info(InputMode::FullWidthAlphanumeric, true),
            ("Ａ", "全角英数")
        );
        assert_eq!(
            mode_to_info(InputMode::HalfWidthAlphanumeric, true),
            ("_A", "半角英数")
        );
    }

    #[test]
    fn test_mode_to_info_when_closed() {
        assert_eq!(mode_to_info(InputMode::Hiragana, false), ("A", "IMEオフ"));
        assert_eq!(
            mode_to_info(InputMode::FullWidthKatakana, false),
            ("A", "IMEオフ")
        );
        assert_eq!(
            mode_to_info(InputMode::HalfWidthKatakana, false),
            ("A", "IMEオフ")
        );
        assert_eq!(
            mode_to_info(InputMode::FullWidthAlphanumeric, false),
            ("A", "IMEオフ")
        );
        assert_eq!(
            mode_to_info(InputMode::HalfWidthAlphanumeric, false),
            ("A", "IMEオフ")
        );
    }

    #[test]
    fn test_tray_menu_items_marks_active_mode_when_open() {
        let items = tray_menu_items(InputMode::FullWidthKatakana, true, InputStyle::Romaji);
        let checked_ids: Vec<u32> = items
            .iter()
            .filter_map(|item| match item {
                TrayMenuItem::Command {
                    id, checked: true, ..
                } => Some(*id),
                _ => None,
            })
            .collect();

        assert_eq!(
            checked_ids,
            vec![MENU_ID_FULL_KATAKANA, MENU_ID_INPUT_STYLE_ROMAJI]
        );
        assert!(items.iter().any(|item| matches!(
            item,
            TrayMenuItem::Command {
                id,
                label: "設定...",
                ..
            } if *id == MENU_ID_SETTINGS
        )));
    }

    #[test]
    fn test_tray_menu_items_marks_ime_off_when_closed() {
        let items = tray_menu_items(InputMode::Hiragana, false, InputStyle::Kana);
        let checked_ids: Vec<u32> = items
            .iter()
            .filter_map(|item| match item {
                TrayMenuItem::Command {
                    id, checked: true, ..
                } => Some(*id),
                _ => None,
            })
            .collect();

        assert_eq!(checked_ids, vec![MENU_ID_IME_OFF, MENU_ID_INPUT_STYLE_KANA]);
        assert_eq!(
            menu_id_to_input_mode(MENU_ID_HIRAGANA),
            Some(InputMode::Hiragana)
        );
        assert_eq!(menu_id_to_input_mode(MENU_ID_SETTINGS), None);
        assert_eq!(
            menu_id_to_input_style(MENU_ID_INPUT_STYLE_ROMAJI),
            Some(InputStyle::Romaji)
        );
        assert_eq!(
            menu_id_to_input_style(MENU_ID_INPUT_STYLE_KANA),
            Some(InputStyle::Kana)
        );
        assert_eq!(menu_id_to_input_style(MENU_ID_HIRAGANA), None);
    }
}
