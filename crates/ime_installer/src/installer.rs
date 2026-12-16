#![windows_subsystem = "windows"]

mod constants;
mod installer_paint;
mod message_box;
mod operation;

use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::sync::mpsc::Receiver;
use std::time::Instant;

use crate::constants::*;
use crate::installer_paint::*;
use crate::message_box::*;
use crate::operation::*;
use ime_settings::assets::*;
use ime_settings::drawing::*;
use windows::Win32::Foundation::{E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, GetSysColorBrush};
use windows::Win32::Graphics::Gdi::{InvalidateRect, UpdateWindow};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_OWNERDRAW, CREATESTRUCTW, CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW,
    GWLP_USERDATA, GetClientRect, GetMessageW, GetWindowLongPtrW, HMENU, ICON_BIG, ICON_SMALL,
    IDC_ARROW, IsDialogMessageW, KillTimer, LoadCursorW, PostQuitMessage, RegisterClassW,
    SW_SHOWNORMAL, SendMessageW, SetWindowLongPtrW, ShowWindow, TranslateMessage, WINDOW_STYLE,
    WM_CLOSE, WM_COMMAND, WM_DESTROY, WM_DRAWITEM, WM_ERASEBKGND, WM_NCCREATE, WM_PAINT,
    WM_SETICON, WM_TIMER, WNDCLASSW, WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_OVERLAPPED,
    WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{PCWSTR, Result as WinResult, w};

/// メイン関数。
fn main() {
    if std::env::args().any(|argument| argument == "--settings") {
        if let Err(error) = ime_settings::run_settings() {
            show_message_box(None, &error.to_string(), "Samoyed IME 設定");
        }
        return;
    }

    if !unsafe { IsUserAnAdmin().as_bool() } {
        if let Err(error) = relaunch_elevated() {
            show_message_box(None, &error, "Samoyed IME");
        }
        return;
    }

    if let Err(error) = run() {
        show_message_box(None, &error.to_string(), "Samoyed IME");
    }
}

/// アプリケーションの状態
pub(crate) struct AppState {
    pub(crate) install_button: HWND, // インストールボタンのウィンドウハンドル
    pub(crate) uninstall_button: HWND, // アンインストールボタンのウィンドウハンドル
    pub(crate) logo: BrandImage,     // 高解像度の画面表示用ロゴ
    pub(crate) installed: bool,      // インストール済みかどうか
    pub(crate) has_error: bool,      // 直近の操作でエラーが発生したか
    pub(crate) active_operation: Option<Operation>,
    pub(crate) progress_target: u8, // 進捗バーの目標値 (0-100)
    pub(crate) progress_value: f32, // 画面に表示する滑らかな進捗値
    pub(crate) progress_phase: Option<ProgressPhase>, // 進捗フェーズ
    pub(crate) progress_last_frame: Instant, // 前回の進捗バー描画からの経過時間を計測するためのタイマー
    pub(crate) progress_draw_failed: bool,   // 進捗バーの描画に失敗したかどうか
    pub(crate) logo_error_reported: bool,    // ロゴの読み込みエラーが報告済みかどうか
    pub(crate) receiver: Option<Receiver<OperationResult>>, // 非同期処理の結果を受け取るためのレシーバ
}
impl AppState {
    /// 新しい AppState を作成する。
    ///
    /// 引数:
    /// * `installed`: インストール済みかどうか
    /// * `logo`: 高解像度の画面表示用ロゴ
    pub(crate) fn new(installed: bool, logo: BrandImage) -> Self {
        Self {
            install_button: HWND::default(),
            uninstall_button: HWND::default(),
            logo,
            installed,
            has_error: false,
            active_operation: None,
            progress_target: 0,
            progress_value: 0.0,
            progress_phase: None,
            progress_last_frame: Instant::now(),
            progress_draw_failed: false,
            logo_error_reported: false,
            receiver: None,
        }
    }

    /// コントロールを更新する。
    ///
    /// 引数:
    /// * `window`: ウィンドウのハンドル
    pub(crate) fn update_controls(&self, window: HWND) {
        unsafe {
            let enabled = self.active_operation.is_none();
            let _ = EnableWindow(self.install_button, enabled && !self.installed);
            let _ = EnableWindow(self.uninstall_button, enabled && self.installed);
            let _ = InvalidateRect(Some(window), None, true);
        }
    }
}

/// 管理者権限で再起動する。
///
/// 戻り値:
/// * `Result<(), String>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
pub(crate) fn relaunch_elevated() -> Result<(), String> {
    let executable = std::env::current_exe()
        .map_err(|error| format!("インストーラーの場所を取得できません: {error}"))?;
    let executable: Vec<u16> = executable
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let result = unsafe {
        ShellExecuteW(
            None,
            w!("runas"),
            PCWSTR(executable.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        )
    };
    if result.0 as isize <= 32 {
        return Err("全ユーザー向けのインストールには管理者権限が必要です。UAC の確認を許可して再試行してください。".to_string());
    }
    Ok(())
}

/// メイン処理
///
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
pub(crate) fn run() -> WinResult<()> {
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    let class_name = w!("SamoyedImeInstallerWindow");
    let cursor = unsafe { LoadCursorW(None, IDC_ARROW)? };
    let logo = load_app_logo()?;
    let icon = load_app_icon()?;
    let window_class = WNDCLASSW {
        hInstance: instance,
        hIcon: icon,
        hCursor: cursor,
        hbrBackground: unsafe { GetSysColorBrush(COLOR_WINDOW) },
        lpfnWndProc: Some(window_proc),
        lpszClassName: class_name,
        ..Default::default()
    };

    if unsafe { RegisterClassW(&window_class) } == 0 {
        return Err(windows::core::Error::from_thread());
    }

    let marker = machine_install_root()
        .ok_or_else(|| windows::core::Error::new(E_FAIL, "ProgramFiles is not available."))?
        .join(".samoyed-ime-install.json");
    let mut state = Box::new(AppState::new(marker.is_file(), logo));
    let state_pointer = (&mut *state) as *mut AppState;
    let (window_x, window_y) = centered_window_position(WINDOW_WIDTH, WINDOW_HEIGHT);
    let window = unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            w!("Samoyed IME インストーラー"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX,
            window_x,
            window_y,
            WINDOW_WIDTH,
            WINDOW_HEIGHT,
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

    if let Err(error) = unsafe { create_controls(window, instance, &mut state) } {
        unsafe {
            let _ = DestroyWindow(window);
        }
        return Err(error);
    }
    state.update_controls(window);

    unsafe {
        let _ = ShowWindow(window, SW_SHOWNORMAL);
        let _ = UpdateWindow(window);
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

/// コントロールを作成する。
///
/// 引数:
/// * `parent`: 親ウィンドウのハンドル
/// * `instance`: インスタンスハンドル
/// * `state`: アプリケーションの状態
///
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
pub(crate) unsafe fn create_controls(
    parent: HWND,
    instance: HINSTANCE,
    state: &mut AppState,
) -> WinResult<()> {
    state.install_button = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("インストール"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            49,
            322,
            301,
            48,
            Some(parent),
            Some(HMENU(INSTALL_BUTTON_ID as *mut c_void)),
            Some(instance),
            None,
        )?
    };
    state.uninstall_button = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("アンインストール"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            410,
            322,
            301,
            48,
            Some(parent),
            Some(HMENU(UNINSTALL_BUTTON_ID as *mut c_void)),
            Some(instance),
            None,
        )?
    };
    Ok(())
}

/// 次の進捗値を計算する。
///
/// 引数:
/// * `current`: 現在の進捗値
/// * `target`: 目標の進捗値
/// * `elapsed_seconds`: 前回の更新からの経過時間（秒）
///
/// 戻り値:
/// * `f32`: 次の進捗値
pub(crate) fn next_progress_value(current: f32, target: f32, elapsed_seconds: f32) -> f32 {
    let difference = target - current;
    if difference.abs() <= f32::EPSILON {
        return target;
    }

    let elapsed = elapsed_seconds.clamp(0.0, 0.04);
    let step = (elapsed * 55.0).max(0.05);
    if difference.abs() <= step {
        target
    } else {
        current + difference.signum() * step
    }
}

/// 操作の完了処理を行う。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
pub(crate) fn finish_operation(window: HWND, state: &mut AppState) {
    let Some(receiver) = state.receiver.take() else {
        return;
    };
    let result = match receiver.try_recv() {
        Ok(result) => result,
        Err(error) => {
            unsafe {
                let _ = KillTimer(Some(window), PROGRESS_TIMER_ID);
            }
            state.active_operation = None;
            state.progress_target = 0;
            state.progress_value = 0.0;
            state.progress_phase = None;
            state.has_error = true;
            state.update_controls(window);
            show_message_box(
                Some(window),
                &format!("処理結果を受信できませんでした: {error}"),
                "Samoyed IME",
            );
            return;
        }
    };

    if result.success {
        unsafe {
            let _ = KillTimer(Some(window), PROGRESS_TIMER_ID);
        }
        state.progress_target = 100;
        state.progress_value = 100.0;
        state.progress_phase = Some(ProgressPhase::Finalizing);
        state.installed = matches!(result.operation, Operation::Install);
        state.has_error = false;
        state.active_operation = None;
        state.update_controls(window);
        unsafe {
            let _ = UpdateWindow(window);
        }
        show_completion_dialog(Some(window), result.operation, &result.details);
        state.progress_target = 0;
        state.progress_value = 0.0;
        state.progress_phase = None;
        state.update_controls(window);
        return;
    }

    unsafe {
        let _ = KillTimer(Some(window), PROGRESS_TIMER_ID);
    }
    state.has_error = true;
    state.active_operation = None;
    state.progress_target = 0;
    state.progress_value = 0.0;
    state.progress_phase = None;
    state.update_controls(window);
    show_message_box(
        Some(window),
        &if result.details.is_empty() {
            "操作に失敗しました。".to_string()
        } else {
            result.details
        },
        "Samoyed IME",
    );
}

/// ウィンドウプロシージャ
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `message`: メッセージ
/// * `wparam`: パラメータ
/// * `lparam`: パラメータ
///
/// 戻り値:
/// * `LRESULT`: メッセージ処理結果
pub(crate) unsafe extern "system" fn window_proc(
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

    let state_pointer = unsafe { GetWindowLongPtrW(window, GWLP_USERDATA) as *mut AppState };
    let state = unsafe { state_pointer.as_mut() };

    match message {
        WM_COMMAND => {
            let command_id = wparam.0 & 0xFFFF;
            match (command_id, state) {
                (INSTALL_BUTTON_ID, Some(state)) => {
                    start_operation(window, state, Operation::Install);
                    LRESULT(0)
                }
                (UNINSTALL_BUTTON_ID, Some(state)) => {
                    start_operation(window, state, Operation::Uninstall);
                    LRESULT(0)
                }
                _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
            }
        }
        WM_PAINT => {
            if let Some(state) = state {
                paint_window(window, state);
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
        WM_DRAWITEM => {
            if let Some(state) = state {
                let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
                draw_action_button(item, state);
                LRESULT(1)
            } else {
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
        WM_ERASEBKGND => LRESULT(1),
        OPERATION_PROGRESS => {
            if let Some(state) = state {
                if state.receiver.is_some() {
                    if let Some(phase) = ProgressPhase::from_id(lparam.0) {
                        let percent = wparam.0.min(95) as u8;
                        if percent >= state.progress_target {
                            state.progress_target = percent;
                            state.progress_phase = Some(phase);
                            let mut client = RECT::default();
                            let _ = unsafe { GetClientRect(window, &mut client) };
                            let progress_area = RECT {
                                left: 30,
                                top: 433,
                                right: client.right - 30,
                                bottom: 448,
                            };
                            unsafe {
                                let _ = InvalidateRect(Some(window), Some(&progress_area), false);
                            }
                        }
                    }
                }
            }
            LRESULT(0)
        }
        WM_TIMER if wparam.0 == PROGRESS_TIMER_ID => {
            if let Some(state) = state {
                if state.active_operation.is_some() && !state.progress_draw_failed {
                    if let Err(error) = advance_progress(window, state) {
                        state.progress_draw_failed = true;
                        unsafe {
                            let _ = KillTimer(Some(window), PROGRESS_TIMER_ID);
                        }
                        show_message_box(
                            Some(window),
                            &format!("進捗バーを描画できませんでした: {error}"),
                            "Samoyed IME",
                        );
                    }
                }
            }
            LRESULT(0)
        }
        OPERATION_COMPLETE => {
            if let Some(state) = state {
                finish_operation(window, state);
            }
            LRESULT(0)
        }
        WM_CLOSE => {
            if state.is_some_and(|state| state.active_operation.is_some()) {
                show_message_box(
                    Some(window),
                    "処理中です。完了するまでお待ちください。",
                    "Samoyed IME",
                );
                LRESULT(0)
            } else {
                unsafe { DefWindowProcW(window, message, wparam, lparam) }
            }
        }
        WM_DESTROY => {
            unsafe {
                let _ = KillTimer(Some(window), PROGRESS_TIMER_ID);
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn progress_interpolation_is_smooth_and_never_overshoots() {
        let next = next_progress_value(20.0, 60.0, 0.016);
        assert!(next > 20.0);
        assert!(next < 60.0);

        assert!((next_progress_value(99.0, 100.0, 0.016) - 99.88).abs() < 0.001);
        assert!(next_progress_value(0.0, 100.0, 1.0) < 3.0);
    }
}

/// 進捗バーを更新する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
///
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
pub(crate) fn advance_progress(window: HWND, state: &mut AppState) -> WinResult<()> {
    let next_value = next_progress_value(
        state.progress_value,
        f32::from(state.progress_target),
        state.progress_last_frame.elapsed().as_secs_f32(),
    );
    if (next_value - state.progress_value).abs() <= f32::EPSILON {
        return Ok(());
    }
    state.progress_last_frame = Instant::now();
    state.progress_value = next_value;

    draw_progress_bar(window, state)
}
