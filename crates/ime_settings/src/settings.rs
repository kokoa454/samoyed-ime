use std::ffi::c_void;

use crate::assets::*;
use crate::constants::*;
use crate::drawing::*;
use crate::message_box::*;
use crate::model::{ImeSettings, InputStyle};
use crate::settings_controls::*;
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, DEFAULT_CHARSET, DEFAULT_PITCH,
    GetStockObject, HDC, HFONT, InvalidateRect, LockWindowUpdate, OUT_DEFAULT_PRECIS, SetBkColor,
    SetTextColor, UpdateWindow, WHITE_BRUSH,
};
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, GetSysColorBrush};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODT_MENU, SetWindowTheme};
use windows::Win32::UI::Input::KeyboardAndMouse::{EnableWindow, GetFocus};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_OWNERDRAW, CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GWLP_USERDATA, GetClientRect, GetMessageW, GetWindowLongPtrW, HMENU, ICON_BIG, ICON_SMALL,
    IDC_ARROW, IsDialogMessageW, KillTimer, LWA_ALPHA, LoadCursorW, MB_ICONWARNING, MB_YESNO,
    MessageBoxW, PostQuitMessage, RegisterClassW, SW_HIDE, SW_SHOW, SW_SHOWNORMAL, SendMessageW,
    SendMessageTimeoutW, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowTextW,
    ShowWindow, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_CLOSE, WM_COMMAND,
    WM_CTLCOLORSTATIC, WM_DESTROY, WM_DRAWITEM, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONDOWN,
    WM_MEASUREITEM, WM_NCCREATE, WM_PAINT, WM_SETFONT, WM_SETICON, WM_TIMER, WNDCLASSW,
    WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
    HWND_BROADCAST, WM_SETTINGCHANGE, SMTO_ABORTIFHUNG,
};
use windows::core::{PCWSTR, Result as WinResult, w};

/// 設定画面の状態
pub(crate) struct SettingsState {
    pub(crate) logo: BrandImage,               // 高解像度の画面表示用ロゴ
    pub(crate) tab_buttons: [HWND; 4],         // タブボタンのウィンドウハンドル
    pub(crate) kana_layout_label: HWND,        // かな配列ラベルのウィンドウハンドル
    pub(crate) selected_tab: usize,            // 選択中のタブのインデックス
    pub(crate) close_button: HWND,             // 閉じるボタンのウィンドウハンドル
    pub(crate) save_button: HWND,              // 保存ボタンのウィンドウハンドル
    pub(crate) reset_button: HWND,             // 既定値ボタンウィンドウハンドル
    pub(crate) user_dict_button: HWND,         // ユーザー辞書ボタンのウィンドウハンドル
    pub(crate) romaji_radio: HWND,             // ローマ字入力ラジオボタンのウィンドウハンドル
    pub(crate) kana_radio: HWND,               // かな入力ラジオボタンのウィンドウハンドル
    pub(crate) kana_layout_combo: HWND,        // かな配列を選択するボタンのウィンドウハンドル
    pub(crate) live_conversion_check: HWND,    // ライブ変換チェックボックスのウィンドウハンドル
    pub(crate) prediction_check: HWND,         // 予測入力チェックボックスのウィンドウハンドル
    pub(crate) learning_check: HWND,           // 学習チェックボックスのウィンドウハンドル
    pub(crate) suppress_learning_check: HWND, // 機密入力での学習抑制チェックボックスのウィンドウハンドル
    pub(crate) debug_log_check: HWND,         // デバッグログチェックボックスのウィンドウハンドル
    pub(crate) installed: bool,               // インストール済みかどうか
    pub(crate) settings: ImeSettings,         // 編集中の設定
    pub(crate) saved_settings: ImeSettings,   // 保存済みの設定
    pub(crate) status_message: String,        // 画面下部に表示する状態メッセージ
    pub(crate) toggle_anim_from: [bool; 5],   // トグルアニメーション開始時の状態
    pub(crate) toggle_anim_progress: [f32; 5], // トグルアニメーションの進行率 (0.0〜1.0)
    pub(crate) fade_alpha: u8,                // 起動時フェードインの不透明度 (0〜255)
    pub(crate) show_focus_ring: bool,         // キーボード操作時のみフォーカス枠を表示するかどうか
    pub(crate) label_font: HFONT,             // かな配列ラベル用のフォント
}

/// 設定画面を表示する。
///
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
pub fn run_settings() -> WinResult<()> {
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    let class_name = w!("SamoyedImeSettingsWindow");
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW)? };
    let logo = load_app_logo()?;
    let icon = load_app_icon()?;
    let window_class = WNDCLASSW {
        hInstance: instance,
        hIcon: icon,
        hCursor: cursor,
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpfnWndProc: Some(settings_window_proc),
        lpszClassName: class_name,
        ..Default::default()
    };

    if unsafe { RegisterClassW(&window_class) } == 0 {
        return Err(windows::core::Error::from_thread());
    }

    let installed = machine_install_root()
        .map(|root| root.join(".samoyed-ime-install.json").is_file())
        .unwrap_or(false);
    let loaded_settings = ImeSettings::load_or_default();
    let mut state = Box::new(SettingsState {
        logo,
        tab_buttons: [HWND::default(); 4],
        kana_layout_label: HWND::default(),
        selected_tab: 0,
        close_button: HWND::default(),
        save_button: HWND::default(),
        reset_button: HWND::default(),
        user_dict_button: HWND::default(),
        romaji_radio: HWND::default(),
        kana_radio: HWND::default(),
        kana_layout_combo: HWND::default(),
        live_conversion_check: HWND::default(),
        prediction_check: HWND::default(),
        learning_check: HWND::default(),
        suppress_learning_check: HWND::default(),
        debug_log_check: HWND::default(),
        installed,
        settings: loaded_settings.clone(),
        saved_settings: loaded_settings,
        status_message: String::new(),
        toggle_anim_from: [false; 5],
        toggle_anim_progress: [1.0; 5],
        fade_alpha: 0,
        show_focus_ring: false,
        label_font: HFONT::default(),
    });
    let state_pointer = (&mut *state) as *mut SettingsState;
    let (window_x, window_y) =
        centered_window_position(SETTINGS_WINDOW_WIDTH, SETTINGS_WINDOW_HEIGHT);
    let window = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_LAYERED_STYLE),
            class_name,
            w!("Samoyed IME 設定"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            window_x,
            window_y,
            SETTINGS_WINDOW_WIDTH,
            SETTINGS_WINDOW_HEIGHT,
            None,
            None,
            Some(instance),
            Some(state_pointer.cast::<c_void>()),
        )?
    };

    unsafe {
        let _ = SendMessageW(
            window,
            WM_SETICON,
            Some(WPARAM(ICON_BIG as usize)),
            Some(LPARAM(icon.0 as isize)),
        );
        let _ = SendMessageW(
            window,
            WM_SETICON,
            Some(WPARAM(ICON_SMALL as usize)),
            Some(LPARAM(icon.0 as isize)),
        );
    }

    unsafe {
        let _ = SetLayeredWindowAttributes(window, COLORREF(0), state.fade_alpha, LWA_ALPHA);
    }

    if let Err(error) = unsafe { create_settings_controls(window, instance, &mut state) } {
        unsafe {
            let _ = DestroyWindow(window);
        }
        return Err(error);
    }

    unsafe {
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = UpdateWindow(window);
        let _ = SetTimer(
            Some(window),
            SETTINGS_ANIM_TIMER_ID,
            SETTINGS_ANIM_INTERVAL_MS,
            None,
        );
    }

    let mut message = windows::Win32::UI::WindowsAndMessaging::MSG::default();
    loop {
        let result = unsafe { GetMessageW(&mut message, None, 0, 0) };
        if result.0 == -1 {
            return Err(windows::core::Error::from_thread());
        }
        if result.0 == 0 {
            break;
        }

        // キーボード操作でのみフォーカス枠を表示し、マウス操作では消す
        let focus_ring = if message.message == WM_KEYDOWN
            && matches!(
                message.wParam.0,
                VK_TAB_KEY | VK_SPACE_KEY | VK_LEFT_KEY | VK_UP_KEY | VK_RIGHT_KEY | VK_DOWN_KEY
            ) {
            Some(true)
        } else if message.message == WM_LBUTTONDOWN {
            Some(false)
        } else {
            None
        };
        if let Some(visible) = focus_ring {
            if state.show_focus_ring != visible {
                state.show_focus_ring = visible;
                let focused = unsafe { GetFocus() };
                if !focused.0.is_null() {
                    unsafe {
                        let _ = InvalidateRect(Some(focused), None, false);
                    }
                }
            }
        }

        if unsafe { IsDialogMessageW(window, &message).as_bool() } {
            continue;
        }
        unsafe {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }

    Ok(())
}

/// 設定画面のカードの矩形を取得する。
///
/// 引数:
/// * `client_right`: クライアント領域の右端
/// * `client_bottom`: クライアント領域の下端
///
/// 戻り値:
/// * `RECT`: カードの矩形
pub(crate) fn settings_card_rect(client_right: i32, client_bottom: i32) -> RECT {
    RECT {
        left: SETTINGS_MARGIN,
        top: SETTINGS_CARD_TOP,
        right: client_right - SETTINGS_MARGIN,
        bottom: client_bottom - 124,
    }
}

/// 設定画面の状態メッセージの矩形を取得する。
///
/// 引数:
/// * `client_right`: クライアント領域の右端
/// * `client_bottom`: クライアント領域の下端
///
/// 戻り値:
/// * `RECT`: 状態メッセージの矩形
pub(crate) fn settings_status_rect(client_right: i32, client_bottom: i32) -> RECT {
    RECT {
        left: SETTINGS_MARGIN,
        top: client_bottom - 116,
        right: client_right - SETTINGS_MARGIN,
        bottom: client_bottom - 80,
    }
}

/// 設定画面の一部領域を再描画対象に指定する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `rect`: 再描画する矩形
pub(crate) fn invalidate_settings_area(window: HWND, rect: RECT) {
    unsafe {
        let _ = InvalidateRect(Some(window), Some(&rect), false);
    }
}

/// 設定画面の状態メッセージ領域を再描画対象に指定する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
pub(crate) fn invalidate_settings_status(window: HWND) {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(window, &mut client) };
    invalidate_settings_area(window, settings_status_rect(client.right, client.bottom));
}

/// 設定画面のカード領域を再描画対象に指定する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
pub(crate) fn invalidate_settings_card(window: HWND) {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(window, &mut client) };
    let card = settings_card_rect(client.right, client.bottom);
    invalidate_settings_area(
        window,
        RECT {
            left: card.left - 2,
            top: card.top - 2,
            right: card.right + 2,
            bottom: card.bottom + 8,
        },
    );
}

/// 設定画面のコントロールのウィンドウハンドルをIDから取得する。
///
/// 引数:
/// * `state`: 設定画面の状態
/// * `command_id`: コントロールのID
///
/// 戻り値:
/// * `Option<HWND>`: 対応するウィンドウハンドル
pub(crate) fn settings_control_by_id(state: &SettingsState, command_id: usize) -> Option<HWND> {
    match command_id {
        SETTINGS_CLOSE_BUTTON_ID => Some(state.close_button),
        SETTINGS_SAVE_BUTTON_ID => Some(state.save_button),
        SETTINGS_RESET_BUTTON_ID => Some(state.reset_button),
        SETTINGS_USER_DICT_BUTTON_ID => Some(state.user_dict_button),
        SETTINGS_ROMAJI_RADIO_ID => Some(state.romaji_radio),
        SETTINGS_KANA_RADIO_ID => Some(state.kana_radio),
        SETTINGS_KANA_LAYOUT_COMBO_ID => Some(state.kana_layout_combo),
        SETTINGS_LIVE_CONVERSION_CHECK_ID => Some(state.live_conversion_check),
        SETTINGS_PREDICTION_CHECK_ID => Some(state.prediction_check),
        SETTINGS_LEARNING_CHECK_ID => Some(state.learning_check),
        SETTINGS_SUPPRESS_LEARNING_CHECK_ID => Some(state.suppress_learning_check),
        SETTINGS_DEBUG_LOG_CHECK_ID => Some(state.debug_log_check),
        _ => None,
    }
}

/// 設定画面のタブボタンの矩形を取得する。
///
/// 引数:
/// * `client_right`: クライアント領域の右端
/// * `index`: タブのインデックス
///
/// 戻り値:
/// * `RECT`: タブボタンの矩形
pub(crate) fn settings_tab_rect(client_right: i32, index: usize) -> RECT {
    let total_width = client_right - SETTINGS_MARGIN * 2;
    let tab_width = (total_width - SETTINGS_TAB_GAP * 3) / 4;
    let left = SETTINGS_MARGIN + index as i32 * (tab_width + SETTINGS_TAB_GAP);
    RECT {
        left,
        top: SETTINGS_TAB_TOP,
        right: left + tab_width,
        bottom: SETTINGS_TAB_TOP + SETTINGS_TAB_HEIGHT,
    }
}

pub(crate) unsafe fn create_settings_controls(
    parent: HWND,
    instance: HINSTANCE,
    state: &mut SettingsState,
) -> WinResult<()> {
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(parent, &mut client) };

    let margin = SETTINGS_MARGIN;
    let card = settings_card_rect(client.right, client.bottom);
    let content_x = card.left + 24;
    let content_width = card.right - card.left - 48;
    let buttons_y = client.bottom - 72;

    for (index, label) in SETTINGS_TAB_LABELS.iter().enumerate() {
        let tab_rect = settings_tab_rect(client.right, index);
        state.tab_buttons[index] = unsafe {
            create_settings_control(
                parent,
                instance,
                w!("BUTTON"),
                label,
                WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
                tab_rect.left,
                tab_rect.top,
                tab_rect.right - tab_rect.left,
                tab_rect.bottom - tab_rect.top,
                SETTINGS_TAB_ID_BASE + index,
            )?
        };
    }

    state.close_button = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "閉じる",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            client.right - margin - 120,
            buttons_y,
            120,
            40,
            SETTINGS_CLOSE_BUTTON_ID,
        )?
    };
    state.save_button = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "設定を保存",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            client.right - margin - 256,
            buttons_y,
            120,
            40,
            SETTINGS_SAVE_BUTTON_ID,
        )?
    };
    state.reset_button = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "既定値に戻す",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            client.right - margin - 412,
            buttons_y,
            140,
            40,
            SETTINGS_RESET_BUTTON_ID,
        )?
    };

    state.romaji_radio = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "ローマ字入力",
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE(BS_AUTORADIOBUTTON | BS_OWNERDRAW as u32 | WS_GROUP_STYLE),
            content_x,
            card.top + 76,
            content_width,
            24,
            SETTINGS_ROMAJI_RADIO_ID,
        )?
    };
    state.kana_radio = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "かな入力",
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE(BS_AUTORADIOBUTTON | BS_OWNERDRAW as u32),
            content_x,
            card.top + 104,
            content_width,
            24,
            SETTINGS_KANA_RADIO_ID,
        )?
    };
    state.label_font = unsafe {
        CreateFontW(
            -13,
            0,
            0,
            0,
            400,
            0,
            0,
            0,
            DEFAULT_CHARSET,
            OUT_DEFAULT_PRECIS,
            CLIP_DEFAULT_PRECIS,
            CLEARTYPE_QUALITY,
            DEFAULT_PITCH.0 as u32,
            w!("Yu Gothic UI"),
        )
    };
    state.kana_layout_label = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("STATIC"),
            "かな配列",
            WS_CHILD | WS_VISIBLE | WINDOW_STYLE(SS_CENTERIMAGE_STYLE),
            content_x,
            card.top + 142,
            70,
            24,
            0,
        )?
    };
    unsafe {
        let _ = SendMessageW(
            state.kana_layout_label,
            WM_SETFONT,
            Some(WPARAM(state.label_font.0 as usize)),
            Some(LPARAM(1)),
        );

        // テーマ適用時はWM_CTLCOLORSTATICの戻り値が無視され、背景が灰色になるためテーマを無効化する
        let _ = SetWindowTheme(state.kana_layout_label, w!(""), w!(""));
    }
    state.kana_layout_combo = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            state.settings.kana_layout.label(),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            content_x + 76,
            card.top + 136,
            240,
            36,
            SETTINGS_KANA_LAYOUT_COMBO_ID,
        )?
    };

    state.live_conversion_check = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "ライブ変換を有効にする",
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE(BS_AUTOCHECKBOX | BS_OWNERDRAW as u32),
            content_x,
            card.top + 76,
            content_width,
            24,
            SETTINGS_LIVE_CONVERSION_CHECK_ID,
        )?
    };
    state.prediction_check = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "予測入力を有効にする",
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE(BS_AUTOCHECKBOX | BS_OWNERDRAW as u32),
            content_x,
            card.top + 104,
            content_width,
            24,
            SETTINGS_PREDICTION_CHECK_ID,
        )?
    };
    state.user_dict_button = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "ユーザー辞書を開く",
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            content_x,
            card.top + 136,
            220,
            36,
            SETTINGS_USER_DICT_BUTTON_ID,
        )?
    };

    state.learning_check = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "学習を有効にする",
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE(BS_AUTOCHECKBOX | BS_OWNERDRAW as u32),
            content_x,
            card.top + 76,
            content_width,
            24,
            SETTINGS_LEARNING_CHECK_ID,
        )?
    };
    state.suppress_learning_check = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "機密入力では学習を抑制する",
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE(BS_AUTOCHECKBOX | BS_OWNERDRAW as u32),
            content_x,
            card.top + 104,
            content_width,
            24,
            SETTINGS_SUPPRESS_LEARNING_CHECK_ID,
        )?
    };
    state.debug_log_check = unsafe {
        create_settings_control(
            parent,
            instance,
            w!("BUTTON"),
            "デバッグログを出力する",
            WS_CHILD
                | WS_VISIBLE
                | WS_TABSTOP
                | WINDOW_STYLE(BS_AUTOCHECKBOX | BS_OWNERDRAW as u32),
            content_x,
            card.top + 132,
            content_width,
            24,
            SETTINGS_DEBUG_LOG_CHECK_ID,
        )?
    };

    refresh_settings_controls(state);
    apply_settings_tab(parent, state);
    Ok(())
}

/// 設定画面のコントロールを作成する。
///
/// 引数:
/// * `parent`: 親ウィンドウのハンドル
/// * `instance`: インスタンスハンドル
/// * `class_name`: コントロールのクラス名
/// * `text`: コントロールの表示文字列
/// * `style`: コントロールのスタイル
/// * `x`: 左端の位置
/// * `y`: 上端の位置
/// * `width`: 幅
/// * `height`: 高さ
/// * `id`: コントロールID
///
/// 戻り値:
/// * `WinResult<HWND>`: 成功した場合はコントロールのハンドル、失敗した場合は Err(error)
#[allow(clippy::too_many_arguments)]
pub(crate) unsafe fn create_settings_control(
    parent: HWND,
    instance: HINSTANCE,
    class_name: PCWSTR,
    text: &str,
    style: WINDOW_STYLE,
    x: i32,
    y: i32,
    width: i32,
    height: i32,
    id: usize,
) -> WinResult<HWND> {
    let wide: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            PCWSTR(wide.as_ptr()),
            style,
            x,
            y,
            width,
            height,
            Some(parent),
            Some(HMENU(id as *mut c_void)),
            Some(instance),
            None,
        )
    }
}

/// 選択中のタブに合わせてコントロールの表示を切り替える。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: 設定画面の状態
pub(crate) fn apply_settings_tab(window: HWND, state: &SettingsState) {
    let tab = state.selected_tab;

    unsafe {
        let _ = LockWindowUpdate(Some(window));
    }
    set_control_visible(state.romaji_radio, tab == 0);
    set_control_visible(state.kana_radio, tab == 0);
    set_control_visible(state.kana_layout_label, tab == 0);
    set_control_visible(state.kana_layout_combo, tab == 0);

    set_control_visible(state.live_conversion_check, tab == 1);
    set_control_visible(state.prediction_check, tab == 1);
    set_control_visible(state.user_dict_button, tab == 1);

    set_control_visible(state.learning_check, tab == 2);
    set_control_visible(state.suppress_learning_check, tab == 2);
    set_control_visible(state.debug_log_check, tab == 2);
    unsafe {
        let _ = LockWindowUpdate(None);
    }
}

/// コントロールの表示状態を設定する。
///
/// 引数:
/// * `window`: コントロールのウィンドウハンドル
/// * `visible`: 表示する場合は true、隠す場合は false
pub(crate) fn set_control_visible(window: HWND, visible: bool) {
    let _ = unsafe { ShowWindow(window, if visible { SW_SHOW } else { SW_HIDE }) };
}

/// アニメーションの進行率を緩和する。
///
/// 引数:
/// * `progress`: 進行率 (0.0〜1.0)
///
/// 戻り値:
/// * `f32`: 緩和後の進行率
pub(crate) fn ease_out_cubic(progress: f32) -> f32 {
    let t = progress.clamp(0.0, 1.0);
    1.0 - (1.0 - t).powi(3)
}

/// トグルアニメーションのインデックスを取得する。
///
/// 引数:
/// * `command_id`: コントロールID
///
/// 戻り値:
/// * `Some(usize)`: トグルのアニメーションインデックス
/// * `None`: トグル以外のコントロールID
pub(crate) fn toggle_animation_index(command_id: usize) -> Option<usize> {
    if (SETTINGS_LIVE_CONVERSION_CHECK_ID..=SETTINGS_DEBUG_LOG_CHECK_ID).contains(&command_id) {
        Some(command_id - SETTINGS_LIVE_CONVERSION_CHECK_ID)
    } else {
        None
    }
}

/// トグルの設定値を取得する。
///
/// 引数:
/// * `settings`: 設定
/// * `command_id`: トグルのコントロールID
///
/// 戻り値:
/// * `bool`: トグルの設定値。トグル以外のコントロールIDの場合は false
pub(crate) fn toggle_setting_value(settings: &ImeSettings, command_id: usize) -> bool {
    match command_id {
        SETTINGS_LIVE_CONVERSION_CHECK_ID => settings.live_conversion_enabled,
        SETTINGS_PREDICTION_CHECK_ID => settings.prediction_enabled,
        SETTINGS_LEARNING_CHECK_ID => settings.learning_enabled,
        SETTINGS_SUPPRESS_LEARNING_CHECK_ID => settings.suppress_learning_for_sensitive_input,
        SETTINGS_DEBUG_LOG_CHECK_ID => settings.debug_logging_enabled,
        _ => false,
    }
}

/// トグルのアニメーションを開始する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: 設定画面の状態
/// * `command_id`: トグルのコントロールID
/// * `from`: アニメーション開始時のトグル状態
pub(crate) fn begin_toggle_animation_from(
    window: HWND,
    state: &mut SettingsState,
    command_id: usize,
    from: bool,
) {
    if let Some(index) = toggle_animation_index(command_id) {
        state.toggle_anim_from[index] = from;
        state.toggle_anim_progress[index] = 0.0;
        unsafe {
            let _ = SetTimer(
                Some(window),
                SETTINGS_ANIM_TIMER_ID,
                SETTINGS_ANIM_INTERVAL_MS,
                None,
            );
        }
    }
}

/// 設定画面の入力方式に合わせてかな配列ボタンの有効状態を同期する。
///
/// 引数:
/// * `state`: 設定画面の状態
pub(crate) fn sync_kana_layout_enabled(state: &SettingsState) {
    let _ = unsafe {
        EnableWindow(
            state.kana_layout_combo,
            state.settings.input_style == InputStyle::Kana,
        )
    };
}

/// 設定画面のコントロール表示を設定へ同期する。
///
/// 引数:
/// * `state`: 設定画面の状態
pub(crate) fn refresh_settings_controls(state: &SettingsState) {
    let label: Vec<u16> = state
        .settings
        .kana_layout
        .label()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let _ = unsafe { SetWindowTextW(state.kana_layout_combo, PCWSTR(label.as_ptr())) };
    sync_kana_layout_enabled(state);
}

/// 設定画面のコントロールの状態を設定へ読み戻す。
///
/// 引数:
/// * `state`: 設定画面の状態
pub(crate) fn read_settings_controls(state: &mut SettingsState) {
    sync_kana_layout_enabled(state);
}

/// 設定を保存し、画面の状態メッセージを更新する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: 設定画面の状態
pub(crate) fn save_settings(window: HWND, state: &mut SettingsState) {
    read_settings_controls(state);

    match state.settings.save() {
        Ok(()) => {
            state.saved_settings = state.settings.clone();
            state.status_message =
                "保存しました。タスクバーの「あ / A」アイコンからも入力方式を切り替えられます。"
                    .to_string();

            // 設定変更を全プロセスに通知（TSF側で再読み込みさせる）
            unsafe {
                let _ = SendMessageTimeoutW(
                    HWND_BROADCAST,
                    WM_SETTINGCHANGE,
                    WPARAM(0),
                    LPARAM(0),
                    SMTO_ABORTIFHUNG,
                    1000,
                    None,
                );
            }
        }
        Err(error) => {
            show_message_box(
                Some(window),
                &format!("設定を保存できませんでした: {error}"),
                "Samoyed IME 設定",
            );
        }
    }

    invalidate_settings_status(window);
}

/// 未保存の変更がある場合に、破棄してよいか確認する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: 設定画面の状態
///
/// 戻り値:
/// * `bool`: 閉じてよい場合は true、それ以外は false
pub(crate) fn confirm_discard_settings_changes(window: HWND, state: &SettingsState) -> bool {
    if state.settings == state.saved_settings {
        return true;
    }

    let text: Vec<u16> = "保存されていない変更があります。破棄して閉じてもよいですか？"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let title: Vec<u16> = "Samoyed IME 設定"
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        MessageBoxW(
            Some(window),
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_YESNO | MB_ICONWARNING,
        )
    };
    result == windows::Win32::UI::WindowsAndMessaging::MESSAGEBOX_RESULT(6)
}

/// 設定画面のウィンドウプロシージャ
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `message`: メッセージ
/// * `wparam`: パラメータ
/// * `lparam`: パラメータ
///
/// 戻り値:
/// * `LRESULT`: メッセージ処理結果
pub(crate) unsafe extern "system" fn settings_window_proc(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        unsafe {
            SetWindowLongPtrW(window, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        return LRESULT(1);
    }

    let state_pointer = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) as *mut SettingsState };
    let state = unsafe { state_pointer.as_mut() };

    match message {
        WM_COMMAND => {
            let command_id = wparam.0 & 0xFFFF;
            if let Some(state) = state {
                if command_id == SETTINGS_CLOSE_BUTTON_ID {
                    if confirm_discard_settings_changes(window, state) {
                        unsafe {
                            let _ = DestroyWindow(window);
                        }
                    }
                    return LRESULT(0);
                }

                if command_id == SETTINGS_SAVE_BUTTON_ID {
                    save_settings(window, state);
                    return LRESULT(0);
                }

                if command_id == SETTINGS_RESET_BUTTON_ID {
                    let previous_settings = state.settings.clone();
                    state.settings = ImeSettings::default();
                    for toggle_id in [
                        SETTINGS_LIVE_CONVERSION_CHECK_ID,
                        SETTINGS_PREDICTION_CHECK_ID,
                        SETTINGS_LEARNING_CHECK_ID,
                        SETTINGS_SUPPRESS_LEARNING_CHECK_ID,
                        SETTINGS_DEBUG_LOG_CHECK_ID,
                    ] {
                        let from = toggle_setting_value(&previous_settings, toggle_id);
                        if from != toggle_setting_value(&state.settings, toggle_id) {
                            begin_toggle_animation_from(window, state, toggle_id, from);
                        }
                    }

                    refresh_settings_controls(state);
                    state.status_message =
                        "既定値に戻しました。保存するまで反映されません。".to_string();
                    for control_id in [
                        SETTINGS_ROMAJI_RADIO_ID,
                        SETTINGS_KANA_RADIO_ID,
                        SETTINGS_KANA_LAYOUT_COMBO_ID,
                        SETTINGS_LIVE_CONVERSION_CHECK_ID,
                        SETTINGS_PREDICTION_CHECK_ID,
                        SETTINGS_USER_DICT_BUTTON_ID,
                        SETTINGS_LEARNING_CHECK_ID,
                        SETTINGS_SUPPRESS_LEARNING_CHECK_ID,
                        SETTINGS_DEBUG_LOG_CHECK_ID,
                    ] {
                        if let Some(control) = settings_control_by_id(state, control_id) {
                            unsafe {
                                let _ = InvalidateRect(Some(control), None, false);
                            }
                        }
                    }
                    refresh_settings_controls(state);
                    unsafe {
                        let _ = InvalidateRect(Some(state.kana_layout_combo), None, false);
                    }
                    invalidate_settings_status(window);
                    return LRESULT(0);
                }

                if command_id == SETTINGS_USER_DICT_BUTTON_ID {
                    show_message_box(
                        Some(window),
                        "ユーザー辞書は将来実装予定です。",
                        "Samoyed IME 設定",
                    );
                    return LRESULT(0);
                }

                if (SETTINGS_TAB_ID_BASE..SETTINGS_TAB_ID_BASE + SETTINGS_TAB_LABELS.len())
                    .contains(&command_id)
                {
                    let next_tab = command_id - SETTINGS_TAB_ID_BASE;
                    if next_tab == state.selected_tab {
                        return LRESULT(0);
                    }
                    state.selected_tab = next_tab;
                    apply_settings_tab(window, state);
                    for tab_button in state.tab_buttons {
                        unsafe {
                            let _ = InvalidateRect(Some(tab_button), None, false);
                        }
                    }
                    invalidate_settings_card(window);
                    return LRESULT(0);
                }

                if command_id == SETTINGS_KANA_LAYOUT_COMBO_ID {
                    show_kana_layout_menu(window, state);
                    return LRESULT(0);
                }

                let is_setting_control = matches!(
                    command_id,
                    SETTINGS_ROMAJI_RADIO_ID
                        | SETTINGS_KANA_RADIO_ID
                        | SETTINGS_KANA_LAYOUT_COMBO_ID
                        | SETTINGS_LIVE_CONVERSION_CHECK_ID
                        | SETTINGS_PREDICTION_CHECK_ID
                        | SETTINGS_LEARNING_CHECK_ID
                        | SETTINGS_SUPPRESS_LEARNING_CHECK_ID
                        | SETTINGS_DEBUG_LOG_CHECK_ID
                );
                if is_setting_control {
                    if toggle_animation_index(command_id).is_some() {
                        let from = toggle_setting_value(&state.settings, command_id);
                        begin_toggle_animation_from(window, state, command_id, from);
                    }
                    match command_id {
                        SETTINGS_ROMAJI_RADIO_ID => {
                            state.settings.input_style = InputStyle::Romaji;
                        }
                        SETTINGS_KANA_RADIO_ID => {
                            state.settings.input_style = InputStyle::Kana;
                        }
                        SETTINGS_LIVE_CONVERSION_CHECK_ID => {
                            state.settings.live_conversion_enabled =
                                !state.settings.live_conversion_enabled;
                        }
                        SETTINGS_PREDICTION_CHECK_ID => {
                            state.settings.prediction_enabled = !state.settings.prediction_enabled;
                        }
                        SETTINGS_LEARNING_CHECK_ID => {
                            state.settings.learning_enabled = !state.settings.learning_enabled;
                        }
                        SETTINGS_SUPPRESS_LEARNING_CHECK_ID => {
                            state.settings.suppress_learning_for_sensitive_input =
                                !state.settings.suppress_learning_for_sensitive_input;
                        }
                        SETTINGS_DEBUG_LOG_CHECK_ID => {
                            state.settings.debug_logging_enabled =
                                !state.settings.debug_logging_enabled;
                        }
                        _ => {}
                    }
                    read_settings_controls(state);
                    state.status_message.clear();
                    if let Some(control) = settings_control_by_id(state, command_id) {
                        unsafe {
                            let _ = InvalidateRect(Some(control), None, false);
                        }
                    }
                    if command_id == SETTINGS_ROMAJI_RADIO_ID
                        || command_id == SETTINGS_KANA_RADIO_ID
                    {
                        unsafe {
                            let _ = InvalidateRect(Some(state.kana_radio), None, false);
                            let _ = InvalidateRect(Some(state.romaji_radio), None, false);
                            let _ = InvalidateRect(Some(state.kana_layout_combo), None, false);
                        }
                    }
                    invalidate_settings_status(window);
                    return LRESULT(0);
                }
            }
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_CLOSE => {
            if let Some(state) = state {
                if confirm_discard_settings_changes(window, state) {
                    unsafe { DefWindowProcW(window, message, wparam, lparam) }
                } else {
                    LRESULT(0)
                }
            } else {
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
        WM_TIMER => {
            if wparam.0 == SETTINGS_ANIM_TIMER_ID {
                if let Some(state) = state {
                    let mut keep_timer = false;

                    if state.fade_alpha < 255 {
                        state.fade_alpha = state.fade_alpha.saturating_add(18);
                        unsafe {
                            let _ = SetLayeredWindowAttributes(
                                window,
                                COLORREF(0),
                                state.fade_alpha,
                                LWA_ALPHA,
                            );
                        }
                        keep_timer = state.fade_alpha < 255;
                    }

                    for index in 0..5 {
                        if state.toggle_anim_progress[index] < 1.0 {
                            state.toggle_anim_progress[index] =
                                (state.toggle_anim_progress[index] + 0.08).min(1.0);
                            if let Some(control) = settings_control_by_id(
                                state,
                                SETTINGS_LIVE_CONVERSION_CHECK_ID + index,
                            ) {
                                unsafe {
                                    let _ = InvalidateRect(Some(control), None, false);
                                }
                            }
                            keep_timer = true;
                        }
                    }

                    if !keep_timer {
                        unsafe {
                            let _ = KillTimer(Some(window), SETTINGS_ANIM_TIMER_ID);
                        }
                    }
                }
                return LRESULT(0);
            }
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_PAINT => {
            if let Some(state) = state {
                paint_settings_window(window, state);
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
        WM_MEASUREITEM => {
            let item = unsafe { &mut *(lparam.0 as *mut MEASUREITEMSTRUCT) };
            if item.CtlType.0 == ODT_MENU.0 {
                item.itemHeight = 30;
                item.itemWidth = 220;
                return LRESULT(1);
            }
            unsafe { DefWindowProcW(window, message, wparam, lparam) }
        }
        WM_DRAWITEM => {
            let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
            if item.CtlType.0 == ODT_MENU.0 {
                if let Some(state) = state.as_ref() {
                    draw_settings_menu_item(item, state.settings.kana_layout);
                }
                return LRESULT(1);
            }
            let command_id = item.CtlID as usize;
            if (SETTINGS_TAB_ID_BASE..SETTINGS_TAB_ID_BASE + SETTINGS_TAB_LABELS.len())
                .contains(&command_id)
            {
                if let Some(state) = state.as_ref() {
                    draw_draw_item_buffered(item, |buffered| {
                        draw_settings_tab_button(buffered, state);
                    });
                } else {
                    draw_settings_button(item);
                }
            } else if matches!(
                command_id,
                SETTINGS_ROMAJI_RADIO_ID | SETTINGS_KANA_RADIO_ID
            ) {
                if let Some(state) = state.as_ref() {
                    draw_draw_item_buffered(item, |buffered| {
                        draw_settings_radio(buffered, state);
                    });
                }
            } else if matches!(
                command_id,
                SETTINGS_LIVE_CONVERSION_CHECK_ID
                    | SETTINGS_PREDICTION_CHECK_ID
                    | SETTINGS_LEARNING_CHECK_ID
                    | SETTINGS_SUPPRESS_LEARNING_CHECK_ID
                    | SETTINGS_DEBUG_LOG_CHECK_ID
            ) {
                if let Some(state) = state.as_ref() {
                    draw_draw_item_buffered(item, |buffered| {
                        draw_settings_toggle(buffered, state);
                    });
                }
            } else if command_id == SETTINGS_KANA_LAYOUT_COMBO_ID {
                if let Some(state) = state.as_ref() {
                    let layout = state.settings.kana_layout;
                    draw_draw_item_buffered(item, |buffered| {
                        draw_settings_layout_button(buffered, layout);
                    });
                }
            } else {
                draw_draw_item_buffered(item, draw_settings_button);
            }
            LRESULT(1)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_CTLCOLORSTATIC => {
            let hdc = HDC(wparam.0 as *mut c_void);
            unsafe {
                let _ = SetBkColor(hdc, COLORREF(0x00FF_FFFF));
                let _ = SetTextColor(hdc, COLORREF(0));
                LRESULT(GetStockObject(WHITE_BRUSH).0 as isize)
            }
        }
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}
