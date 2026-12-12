use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::{Mutex, OnceLock};

use ime_core::InputMode;
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateFontW, CreateSolidBrush,
    DEFAULT_CHARSET, DRAW_TEXT_FORMAT, DeleteObject, DrawTextW, EndPaint, FillRect, FrameRect,
    HGDIOBJ, InvalidateRect, OUT_DEFAULT_PRECIS, SelectObject, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
};
use windows::Win32::UI::TextServices::{
    ITfContext, TF_AE_START, TF_ANCHOR_END, TF_ANCHOR_START, TF_DEFAULT_SELECTION, TF_SELECTION,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_WNDPROC, GetClientRect, HWND_TOPMOST,
    IsWindow, KillTimer, LWA_ALPHA, SW_HIDE, SW_SHOWNOACTIVATE, SWP_NOACTIVATE,
    SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos, ShowWindow,
    WM_ERASEBKGND, WM_PAINT, WM_TIMER, WS_EX_LAYERED, WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW,
    WS_EX_TOPMOST, WS_EX_TRANSPARENT, WS_POPUP,
};
use windows::core::{Result as WinResult, w};

use crate::logging::log;

const INDICATOR_WIDTH: i32 = 52;
const INDICATOR_HEIGHT: i32 = 52;
const INDICATOR_MARGIN: i32 = 4;
const INDICATOR_TIMER_ID: usize = 2;
const INDICATOR_DURATION_MS: u32 = 1000;

/// モードインジケータの状態を保持する構造体
struct IndicatorState {
    window: Option<isize>, // HWNDを保持するためのisize型
    symbol: String,        // 入力モードの記号
    accent: COLORREF,      // 入力モードのアクセントカラー
}

static STATE: OnceLock<Mutex<IndicatorState>> = OnceLock::new();

/// モードインジケータの状態を取得する関数
///
/// 戻り値:
/// * `&'static Mutex<IndicatorState>`: モードインジケータの状態を保持するMutex
fn state() -> &'static Mutex<IndicatorState> {
    STATE.get_or_init(|| {
        Mutex::new(IndicatorState {
            window: None,
            symbol: String::new(),
            accent: COLORREF(0x00E29170),
        })
    })
}

/// モードインジケータを初期化する関数
///
/// 戻り値:
/// * `WinResult<()>`: 初期化が成功した場合はOk、失敗した場合はErr
pub fn initialize() -> WinResult<()> {
    {
        let mut state = state().lock().unwrap();
        if let Some(window) = state.window {
            if unsafe { IsWindow(Some(HWND(window as *mut _))).as_bool() } {
                return Ok(());
            }
            state.window = None;
        }
    }

    log("[SamoyedIME] Creating mode indicator window");
    let window = unsafe {
        CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED | WS_EX_TRANSPARENT,
            w!("STATIC"),
            w!(""),
            WS_POPUP,
            0,
            0,
            INDICATOR_WIDTH,
            INDICATOR_HEIGHT,
            None,
            None,
            None,
            None,
        )?
    };
    log("[SamoyedIME] Mode indicator window created");

    unsafe {
        if let Err(error) = SetLayeredWindowAttributes(window, COLORREF(0), 245, LWA_ALPHA) {
            let _ = DestroyWindow(window);
            return Err(error);
        }
        SetWindowLongPtrW(
            window,
            GWLP_WNDPROC,
            mode_indicator_window_proc as *const () as isize,
        );
    }

    let corner_preference = DWMWCP_ROUND;
    if let Err(error) = unsafe {
        DwmSetWindowAttribute(
            window,
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &corner_preference as *const _ as *const c_void,
            std::mem::size_of_val(&corner_preference) as u32,
        )
    } {
        log(&format!(
            "[SamoyedIME] Mode indicator rounded corners unavailable: {:?}",
            error
        ));
    }

    let mut state = state().lock().unwrap();
    if state.window.is_some() {
        drop(state);
        unsafe {
            let _ = DestroyWindow(window);
        }
    } else {
        state.window = Some(window.0 as isize);
    }

    log("[SamoyedIME] Mode indicator initialized");
    Ok(())
}

/// モードインジケータを表示する。
///
/// 引数:
/// * `context`: ITfContext
/// * `edit_cookie`: EditCookie
/// * `symbol`: 入力モードの記号
/// * `mode`: 入力モード
/// * `is_open`: IMEが有効かどうか
pub fn show(context: &ITfContext, edit_cookie: u32, symbol: &str, mode: InputMode, is_open: bool) {
    if state().lock().unwrap().window.is_none() {
        if let Err(error) = initialize() {
            log(&format!(
                "[SamoyedIME] Mode indicator initialization failed: {:?}",
                error
            ));
            return;
        }
    }

    let hwnd = match state().lock().unwrap().window {
        Some(window) => HWND(window as *mut _),
        None => return,
    };

    let anchor = match caret_rect(context, edit_cookie) {
        Ok(rect) => rect,
        Err(error) => {
            log(&format!(
                "[SamoyedIME] Could not get caret position for mode indicator: {:?}",
                error
            ));
            return;
        }
    };

    let bounds = match monitor_work_area(&anchor) {
        Some(work_area) => mode_indicator_bounds(anchor, work_area),
        None => {
            log("[SamoyedIME] Could not get monitor work area for mode indicator");
            return;
        }
    };

    {
        let mut state = state().lock().unwrap();
        state.symbol = symbol.to_owned();
        state.accent = mode_accent(mode, is_open);
    }

    unsafe {
        if let Err(error) = SetWindowPos(
            hwnd,
            Some(HWND_TOPMOST),
            bounds.0,
            bounds.1,
            bounds.2,
            bounds.3,
            SWP_NOACTIVATE,
        ) {
            log(&format!(
                "[SamoyedIME] Mode indicator positioning failed: {:?}",
                error
            ));
            return;
        }

        let _ = KillTimer(Some(hwnd), INDICATOR_TIMER_ID);
        if SetTimer(Some(hwnd), INDICATOR_TIMER_ID, INDICATOR_DURATION_MS, None) == 0 {
            log("[SamoyedIME] Mode indicator timer creation failed");
            let _ = ShowWindow(hwnd, SW_HIDE);
            return;
        }

        let _ = InvalidateRect(Some(hwnd), None, false);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
    }
}

/// モードインジケータをシャットダウンする。
pub fn shutdown() {
    let window = state().lock().unwrap().window.take();
    if let Some(window) = window {
        let hwnd = HWND(window as *mut _);
        unsafe {
            let _ = KillTimer(Some(hwnd), INDICATOR_TIMER_ID);
            let _ = ShowWindow(hwnd, SW_HIDE);
            let _ = DestroyWindow(hwnd);
        }
    }
}

/// キャレットの矩形を取得する。
///
/// 引数:
/// * `context`: ITfContext
/// * `edit_cookie`: EditCookie
/// 戻り値:
/// * `WinResult<RECT>`: キャレットの矩形、またはエラー
fn caret_rect(context: &ITfContext, edit_cookie: u32) -> WinResult<RECT> {
    let mut selections = [TF_SELECTION::default()];
    let mut fetched = 0;
    unsafe {
        context.GetSelection(
            edit_cookie,
            TF_DEFAULT_SELECTION,
            &mut selections,
            &mut fetched,
        )?;
    }

    if fetched == 0 {
        return Err(windows::core::Error::from(
            windows::Win32::Foundation::E_FAIL,
        ));
    }

    let active_end = selections[0].style.ase;
    let range = unsafe { ManuallyDrop::take(&mut selections[0].range) }
        .ok_or_else(|| windows::core::Error::from(windows::Win32::Foundation::E_FAIL))?;
    let caret = unsafe { range.Clone()? };
    unsafe {
        caret.Collapse(
            edit_cookie,
            if active_end == TF_AE_START {
                TF_ANCHOR_START
            } else {
                TF_ANCHOR_END
            },
        )?;
    }
    let view = unsafe { context.GetActiveView()? };
    let mut rect = RECT::default();
    let mut clipped = windows::core::BOOL(0);
    unsafe {
        view.GetTextExt(edit_cookie, &caret, &mut rect, &mut clipped)?;
    }

    Ok(rect)
}

/// モニターの作業領域を取得する。
///
/// 引数:
/// * `rect`: RECT
/// 戻り値:
/// * `Option<RECT>`: モニターの作業領域、または
fn monitor_work_area(rect: &RECT) -> Option<RECT> {
    let monitor = unsafe { MonitorFromRect(rect, MONITOR_DEFAULTTONEAREST) };
    let mut info = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        rcMonitor: RECT::default(),
        rcWork: RECT::default(),
        dwFlags: 0,
    };
    unsafe {
        GetMonitorInfoW(monitor, &mut info)
            .as_bool()
            .then_some(info.rcWork)
    }
}

/// モードインジケータの位置とサイズを計算する。
///
/// 引数:
/// * `anchor`: アンカーの矩形
/// * `work_area`: 作業領域の矩形
/// 戻り値:
/// * `(i32, i32, i32, i32)`: (left, top, width, height)
fn mode_indicator_bounds(anchor: RECT, work_area: RECT) -> (i32, i32, i32, i32) {
    let work_width = (work_area.right - work_area.left).max(1);
    let work_height = (work_area.bottom - work_area.top).max(1);
    let width = INDICATOR_WIDTH.min(work_width);
    let height = INDICATOR_HEIGHT.min(work_height);
    let left = (anchor.left + (anchor.right - anchor.left) / 2 - width / 2)
        .clamp(work_area.left, work_area.right - width);
    let below = work_area.bottom - anchor.bottom - INDICATOR_MARGIN;
    let top = if below >= height {
        anchor.bottom + INDICATOR_MARGIN
    } else {
        anchor.top - height - INDICATOR_MARGIN
    }
    .clamp(work_area.top, work_area.bottom - height);

    (left, top, width, height)
}

fn mode_accent(mode: InputMode, is_open: bool) -> COLORREF {
    if !is_open {
        return COLORREF(0x00F6F1EF);
    }

    match mode {
        InputMode::Hiragana => COLORREF(0x00E29170),
        InputMode::FullWidthKatakana | InputMode::HalfWidthKatakana => COLORREF(0x00B18AE0),
        InputMode::FullWidthAlphanumeric | InputMode::HalfWidthAlphanumeric => COLORREF(0x007AC5B2),
    }
}

#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn mode_indicator_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TIMER if wparam.0 == INDICATOR_TIMER_ID => {
            let _ = KillTimer(Some(hwnd), INDICATOR_TIMER_ID);
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_PAINT => {
            let mut paint = Default::default();
            let hdc = BeginPaint(hwnd, &mut paint);
            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);

            let background = CreateSolidBrush(COLORREF(0x00201B19));
            let _ = FillRect(hdc, &client, background);
            let _ = DeleteObject(HGDIOBJ(background.0));

            let border = CreateSolidBrush(COLORREF(0x003D3940));
            let _ = FrameRect(hdc, &client, border);
            let _ = DeleteObject(HGDIOBJ(border.0));

            let (symbol, accent) = {
                let state = state().lock().unwrap();
                (state.symbol.clone(), state.accent)
            };
            let mut symbol_wide: Vec<u16> = symbol.encode_utf16().collect();
            let symbol_font = CreateFontW(
                -29,
                0,
                0,
                0,
                500,
                0,
                0,
                0,
                DEFAULT_CHARSET,
                OUT_DEFAULT_PRECIS,
                CLIP_DEFAULT_PRECIS,
                CLEARTYPE_QUALITY,
                0,
                w!("Meiryo UI"),
            );
            let _ = SetBkMode(hdc, TRANSPARENT);

            let accent_brush = CreateSolidBrush(accent);
            let accent_rect = RECT {
                left: 8,
                top: client.bottom - 4,
                right: client.right - 8,
                bottom: client.bottom - 2,
            };
            let _ = FillRect(hdc, &accent_rect, accent_brush);
            let _ = DeleteObject(HGDIOBJ(accent_brush.0));

            let mut symbol_rect = RECT {
                left: 3,
                top: 0,
                right: client.right - 3,
                bottom: client.bottom - 3,
            };
            let original_font = SelectObject(hdc, HGDIOBJ(symbol_font.0));
            let _ = SetTextColor(hdc, COLORREF(0x00F6F1EF));
            let _ = DrawTextW(
                hdc,
                &mut symbol_wide,
                &mut symbol_rect,
                DRAW_TEXT_FORMAT(0x01 | 0x04 | 0x20 | 0x800),
            );

            let _ = SelectObject(hdc, original_font);
            let _ = DeleteObject(HGDIOBJ(symbol_font.0));
            let _ = EndPaint(hwnd, &paint);
            LRESULT(0)
        }
        WM_ERASEBKGND => LRESULT(1),
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mode_indicator_uses_white_for_ime_off_and_keeps_hiragana_blue() {
        assert_eq!(
            mode_accent(InputMode::Hiragana, false),
            COLORREF(0x00F6F1EF)
        );
        assert_eq!(mode_accent(InputMode::Hiragana, true), COLORREF(0x00E29170));
        assert_ne!(
            mode_accent(InputMode::Hiragana, true),
            mode_accent(InputMode::FullWidthKatakana, true)
        );
        assert_eq!(
            mode_accent(InputMode::FullWidthKatakana, true),
            mode_accent(InputMode::HalfWidthKatakana, true)
        );
    }

    #[test]
    fn mode_indicator_flips_above_when_caret_is_near_work_area_bottom() {
        let anchor = RECT {
            left: 100,
            top: 1040,
            right: 100,
            bottom: 1060,
        };
        let work_area = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };

        assert_eq!(mode_indicator_bounds(anchor, work_area), (74, 984, 52, 52));
    }
}
