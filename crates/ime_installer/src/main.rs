#![windows_subsystem = "windows"]

use std::ffi::c_void;
use std::io::{BufRead, BufReader, Read};
use std::os::windows::ffi::OsStrExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::ptr::null_mut;
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::Instant;

use windows::Win32::Foundation::{
    COLORREF, E_FAIL, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH,
    DeleteDC, DeleteObject, DrawTextW, Ellipse, EndPaint, FW_BOLD, FillRect, GetDC, HDC, HGDIOBJ,
    InvalidateRect, OUT_DEFAULT_PRECIS, PAINTSTRUCT, PS_SOLID, ReleaseDC, RoundRect, SRCCOPY,
    SelectObject, SetBkMode, SetTextColor, TRANSPARENT, UpdateWindow,
};
use windows::Win32::Graphics::Gdi::{COLOR_WINDOW, GetSysColorBrush};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_HOTLIGHT, ODS_SELECTED};
use windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow;
use windows::Win32::UI::Shell::{IsUserAnAdmin, ShellExecuteW};
use windows::Win32::UI::WindowsAndMessaging::{
    BS_OWNERDRAW, CREATESTRUCTW, CW_USEDEFAULT, CreateWindowExW, DefWindowProcW, DestroyWindow,
    DispatchMessageW, GWLP_USERDATA, GetClientRect, GetMessageW, GetWindowLongPtrW, HICON, HMENU,
    ICON_BIG, ICON_SMALL, IDC_ARROW, IMAGE_ICON, IsDialogMessageW, KillTimer, LR_LOADFROMFILE,
    LoadCursorW, LoadImageW, MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MESSAGEBOX_STYLE,
    MessageBoxW, PostMessageW, PostQuitMessage, RegisterClassW, SW_SHOWNORMAL, SendMessageW,
    SetTimer, SetWindowLongPtrW, TranslateMessage, WINDOW_STYLE, WM_APP, WM_CLOSE, WM_COMMAND,
    WM_DESTROY, WM_DRAWITEM, WM_ERASEBKGND, WM_NCCREATE, WM_PAINT, WM_SETICON, WM_TIMER, WNDCLASSW,
    WS_CAPTION, WS_CHILD, WS_MINIMIZEBOX, WS_OVERLAPPED, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};
use windows::core::{PCWSTR, Result as WinResult, w};

const INSTALL_BUTTON_ID: usize = 1001;
const UNINSTALL_BUTTON_ID: usize = 1002;
const SETTINGS_CLOSE_BUTTON_ID: usize = 2001;
const OPERATION_COMPLETE: u32 = WM_APP + 1;
const OPERATION_PROGRESS: u32 = WM_APP + 2;
const PROGRESS_TIMER_ID: usize = 1;
const PROGRESS_TIMER_INTERVAL_MS: u32 = 16;
const CREATE_NO_WINDOW: u32 = 0x0800_0000;
const WINDOW_WIDTH: i32 = 780;
const WINDOW_HEIGHT: i32 = 530;
const SETTINGS_WINDOW_WIDTH: i32 = 720;
const SETTINGS_WINDOW_HEIGHT: i32 = 520;

#[repr(C)]
/// GDI+ の初期化情報を表す構造体
struct GdiplusStartupInput {
    version: u32,
    debug_event_callback: *mut c_void, // デバッグイベントコールバック関数のポインタ
    suppress_background_thread: i32,   // バックグラウンドスレッドの抑制フラグ
    suppress_external_codecs: i32,     // 外部コーデックの抑制フラグ
}

#[link(name = "gdiplus")]
unsafe extern "system" {
    /// GDI+ を初期化する関数
    ///
    /// 引数:
    /// * `token`: 初期化トークンを格納するポインタ
    /// * `input`: 初期化情報を格納するポインタ
    /// * `output`: 出力情報を格納するポインタ
    ///
    /// 戻り値:
    /// * `i32`: 成功した場合は 0, 失敗した場合はエラーコード
    fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut c_void,
    ) -> i32;
    fn GdiplusShutdown(token: usize);
    fn GdipLoadImageFromFile(path: *const u16, image: *mut *mut c_void) -> i32;
    fn GdipCreateFromHDC(hdc: *mut c_void, graphics: *mut *mut c_void) -> i32;
    fn GdipSetInterpolationMode(graphics: *mut c_void, mode: i32) -> i32;
    fn GdipDrawImageRectI(
        graphics: *mut c_void,
        image: *mut c_void,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> i32;
    fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    fn GdipDisposeImage(image: *mut c_void) -> i32;
}

/// ブランド画像を表す構造体
struct BrandImage {
    token: usize,       // GDI+ の初期化トークン
    image: *mut c_void, // GDI+ の画像オブジェクト
}

impl BrandImage {
    /// 指定されたパスからブランド画像を読み込む。
    ///
    /// 引数:
    /// * `path`: 画像ファイルのパス
    ///
    /// 戻り値:
    /// * `WinResult<Self>`: 成功した場合は BrandImage のインスタンス、失敗した場合はエラー
    fn load(path: &Path) -> WinResult<Self> {
        let input = GdiplusStartupInput {
            version: 1,
            debug_event_callback: null_mut(),
            suppress_background_thread: 0,
            suppress_external_codecs: 0,
        };
        let mut token = 0;
        let status = unsafe { GdiplusStartup(&mut token, &input, null_mut()) };
        if status != 0 {
            return Err(windows::core::Error::new(
                E_FAIL,
                format!("GDI+ を初期化できませんでした (status {status})"),
            ));
        }

        let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
        let mut image = null_mut();
        let status = unsafe { GdipLoadImageFromFile(path.as_ptr(), &mut image) };
        if status != 0 {
            unsafe { GdiplusShutdown(token) };
            return Err(windows::core::Error::new(
                E_FAIL,
                format!("PNG ロゴを読み込めませんでした (status {status})"),
            ));
        }

        Ok(Self { token, image })
    }

    /// 指定されたデバイスコンテキストに画像を描画する。
    ///
    /// 引数:
    /// * `hdc`: デバイスコンテキストのハンドル
    /// * `x`: 描画する左上の X 座標
    /// * `y`: 描画する左上の Y 座標
    /// * `width`: 描画する幅
    /// * `height`: 描画する高さ
    ///
    /// 戻り値:
    /// * `bool`: 描画に成功した場合は true、失敗した場合は false
    fn draw(&self, hdc: HDC, x: i32, y: i32, width: i32, height: i32) -> bool {
        let mut graphics = null_mut();
        if unsafe { GdipCreateFromHDC(hdc.0 as *mut c_void, &mut graphics) } != 0 {
            return false;
        }

        let interpolation_status = unsafe { GdipSetInterpolationMode(graphics, 7) };
        let draw_status = unsafe { GdipDrawImageRectI(graphics, self.image, x, y, width, height) };
        let dispose_status = unsafe { GdipDeleteGraphics(graphics) };
        interpolation_status == 0 && draw_status == 0 && dispose_status == 0
    }
}

impl Drop for BrandImage {
    /// BrandImage のリソースを解放する。
    fn drop(&mut self) {
        unsafe {
            let _ = GdipDisposeImage(self.image);
            GdiplusShutdown(self.token);
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
/// 実行タイプ
enum Operation {
    Install,   // インストール
    Uninstall, // アンインストール
}

#[repr(isize)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// 進捗フェーズ
enum ProgressPhase {
    Preparing = 1,       // 準備中
    Building = 2,        // ビルド中
    Copying = 3,         // ファイルコピー中
    Registering = 4,     // 入力方式登録中
    Finalizing = 5,      // 最終設定中
    Checking = 6,        // インストール状態確認中
    RemovingProfile = 7, // 入力方式登録解除中
    RemovingFiles = 8,   // 登録とファイル削除中
}

impl ProgressPhase {
    /// 指定された ID から ProgressPhase を取得する。
    ///
    /// 引数:
    /// * `id`: 取得する ProgressPhase の ID
    ///
    /// 戻り値:
    /// * `Option<ProgressPhase>`: 指定された ID に対応する ProgressPhase、存在しない場合は None
    fn from_id(id: isize) -> Option<Self> {
        match id {
            1 => Some(Self::Preparing),
            2 => Some(Self::Building),
            3 => Some(Self::Copying),
            4 => Some(Self::Registering),
            5 => Some(Self::Finalizing),
            6 => Some(Self::Checking),
            7 => Some(Self::RemovingProfile),
            8 => Some(Self::RemovingFiles),
            _ => None,
        }
    }

    /// ProgressPhase のラベルを取得する。
    ///
    /// 戻り値:
    /// * `&'static str`: ProgressPhase のラベル
    fn label(self) -> &'static str {
        match self {
            Self::Preparing => "準備しています",
            Self::Building => "IMEをビルドしています",
            Self::Copying => "ファイルを配置しています",
            Self::Registering => "入力方式を登録しています",
            Self::Finalizing => "最終設定を行っています",
            Self::Checking => "インストール状態を確認しています",
            Self::RemovingProfile => "入力方式の登録を解除しています",
            Self::RemovingFiles => "登録とファイルを削除しています",
        }
    }
}

/// 実行結果
struct OperationResult {
    operation: Operation, // 実行タイプ
    success: bool,        // 成功したかどうか
    details: String,      // 詳細メッセージ
}

/// アプリケーションの状態
struct AppState {
    install_button: HWND,   // インストールボタンのウィンドウハンドル
    uninstall_button: HWND, // アンインストールボタンのウィンドウハンドル
    logo: BrandImage,       // 高解像度の画面表示用ロゴ
    installed: bool,        // インストール済みかどうか
    has_error: bool,        // 直近の操作でエラーが発生したか
    active_operation: Option<Operation>,
    progress_target: u8,                   // 進捗バーの目標値 (0-100)
    progress_value: f32,                   // 画面に表示する滑らかな進捗値
    progress_phase: Option<ProgressPhase>, // 進捗フェーズ
    progress_last_frame: Instant, // 前回の進捗バー描画からの経過時間を計測するためのタイマー
    progress_draw_failed: bool, // 進捗バーの描画に失敗したかどうか
    logo_error_reported: bool, // ロゴの読み込みエラーが報告済みかどうか
    receiver: Option<Receiver<OperationResult>>, // 非同期処理の結果を受け取るためのレシーバ
}

impl AppState {
    /// 新しい AppState を作成する。
    ///
    /// 引数:
    /// * `installed`: インストール済みかどうか
    /// * `logo`: 高解像度の画面表示用ロゴ
    fn new(installed: bool, logo: BrandImage) -> Self {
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
    fn update_controls(&self, window: HWND) {
        unsafe {
            let enabled = self.active_operation.is_none();
            let _ = EnableWindow(self.install_button, enabled && !self.installed);
            let _ = EnableWindow(self.uninstall_button, enabled && self.installed);
            let _ = InvalidateRect(Some(window), None, true);
        }
    }
}

struct SettingsState {
    logo: BrandImage,
    close_button: HWND,
    installed: bool,
}

/// メイン関数
fn main() {
    if std::env::args().any(|argument| argument == "--settings") {
        if let Err(error) = run_settings() {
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

/// 設定画面を表示する。
/// 
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
fn run_settings() -> WinResult<()> {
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
    let mut state = Box::new(SettingsState {
        logo,
        close_button: HWND::default(),
        installed,
    });
    let state_pointer = (&mut *state) as *mut SettingsState;
    let window = unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            w!("Samoyed IME 設定"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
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

    state.close_button = unsafe {
        CreateWindowExW(
            Default::default(),
            w!("BUTTON"),
            w!("閉じる"),
            WS_CHILD | WS_VISIBLE | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            SETTINGS_WINDOW_WIDTH - 166,
            SETTINGS_WINDOW_HEIGHT - 96,
            120,
            40,
            Some(window),
            Some(HMENU(SETTINGS_CLOSE_BUTTON_ID as *mut c_void)),
            Some(instance),
            None,
        )?
    };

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
unsafe extern "system" fn settings_window_proc(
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
            if command_id == SETTINGS_CLOSE_BUTTON_ID {
                unsafe {
                    let _ = DestroyWindow(window);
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
        WM_DRAWITEM => {
            let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
            draw_settings_close_button(item);
            LRESULT(1)
        }
        WM_ERASEBKGND => LRESULT(1),
        WM_DESTROY => {
            unsafe {
                PostQuitMessage(0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefWindowProcW(window, message, wparam, lparam) },
    }
}

/// 設定画面を描画する。
/// 
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: 設定画面の状態 
fn paint_settings_window(window: HWND, state: &SettingsState) {
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(window, &mut paint) };
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(window, &mut client) };

    fill_rect(hdc, client, rgb(247, 247, 244));
    fill_rect(
        hdc,
        RECT {
            left: 0,
            top: 0,
            right: client.right,
            bottom: 112,
        },
        rgb(255, 255, 255),
    );
    fill_rect(
        hdc,
        RECT {
            left: 0,
            top: 111,
            right: client.right,
            bottom: 112,
        },
        rgb(226, 228, 230),
    );
    fill_rect(
        hdc,
        RECT {
            left: 28,
            top: 108,
            right: 64,
            bottom: 111,
        },
        rgb(48, 116, 204),
    );

    let _ = state.logo.draw(hdc, 28, 20, 70, 70);
    draw_text(
        hdc,
        "Samoyed IME 設定",
        RECT {
            left: 114,
            top: 26,
            right: client.right - 28,
            bottom: 60,
        },
        rgb(34, 41, 52),
        24,
        FW_BOLD.0 as i32,
        single_line_text(),
    );
    draw_text(
        hdc,
        if state.installed {
            "バージョン 0.1.0  ・  このPCにインストール済み"
        } else {
            "バージョン 0.1.0  ・  開発環境モード"
        },
        RECT {
            left: 116,
            top: 64,
            right: client.right - 28,
            bottom: 88,
        },
        rgb(111, 117, 124),
        12,
        400,
        single_line_text(),
    );

    let margin = 28;
    let gap = 16;
    let card_width = (client.right - margin * 2 - gap) / 2;
    let left_card = RECT {
        left: margin,
        top: 132,
        right: margin + card_width,
        bottom: client.bottom - 78,
    };
    let right_card = RECT {
        left: left_card.right + gap,
        top: left_card.top,
        right: client.right - margin,
        bottom: left_card.bottom,
    };

    draw_action_card(
        hdc,
        left_card,
        "入力モード",
        "タスクバーの「あ / A」アイコンから\n文字種を切り替えられます。\n\n・ひらがな (あ)\n・全角カタカナ (ア)\n・半角カタカナ (ｱ)\n・全角英数 (Ａ)\n・半角英数 (_A)\n・IMEオフ (A)",
        rgb(48, 116, 204),
    );
    draw_action_card(
        hdc,
        right_card,
        "ショートカットキー",
        "・半角/全角 : IME オン / オフ\n・Space : 漢字変換 / 次候補\n・↑ / ↓ : 変換候補を選択\n・← / → : 文節を移動\n・Shift + ← / → : 文節長を変更\n・F6 〜 F10 : 文字種を変換\n・無変換 : かな種別を切り替え\n・Esc : 変換をキャンセル",
        rgb(48, 135, 101),
    );

    unsafe {
        let _ = EndPaint(window, &paint);
    }
}

/// 設定画面の閉じるボタンを描画する。
/// 
/// 引数:
/// * `item`: 描画するアイテムの情報
fn draw_settings_close_button(item: &DRAWITEMSTRUCT) {
    let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
    let hovered = item.itemState.0 & ODS_HOTLIGHT.0 != 0;
    let background = if pressed {
        rgb(35, 91, 166)
    } else if hovered {
        rgb(58, 124, 208)
    } else {
        rgb(48, 116, 204)
    };
    fill_round_rect(item.hDC, item.rcItem, background, background, 6);
    draw_text(
        item.hDC,
        "閉じる",
        item.rcItem,
        rgb(255, 255, 255),
        13,
        FW_BOLD.0 as i32,
        centered_text(),
    );
}

/// 管理者権限で再起動する。
/// 
/// 戻り値:
/// * `Result<(), String>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
fn relaunch_elevated() -> Result<(), String> {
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
fn run() -> WinResult<()> {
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
    let window = unsafe {
        CreateWindowExW(
            Default::default(),
            class_name,
            w!("Samoyed IME インストーラー"),
            WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU | WS_MINIMIZEBOX | WS_VISIBLE,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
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
unsafe fn create_controls(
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
unsafe extern "system" fn window_proc(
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

/// 進捗バーを更新する。
/// 
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
/// 
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
fn advance_progress(window: HWND, state: &mut AppState) -> WinResult<()> {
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

/// 次の進捗値を計算する。
/// 
/// 引数:
/// * `current`: 現在の進捗値
/// * `target`: 目標の進捗値
/// * `elapsed_seconds`: 前回の更新からの経過時間（秒）
/// 
/// 戻り値:
/// * `f32`: 次の進捗値
fn next_progress_value(current: f32, target: f32, elapsed_seconds: f32) -> f32 {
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

/// 進捗バーを描画する。
/// 
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
/// 
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
fn draw_progress_bar(window: HWND, state: &AppState) -> WinResult<()> {
    let target = unsafe { GetDC(Some(window)) };
    if target.0.is_null() {
        return Err(windows::core::Error::new(
            E_FAIL,
            "ウィンドウの描画領域を取得できません。",
        ));
    }

    let result = draw_progress_bar_to(window, target, state);
    unsafe {
        let _ = ReleaseDC(Some(window), target);
    }
    result
}

/// 進捗バーを描画する（指定されたデバイスコンテキストに描画）。
/// 
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `target`: デバイスコンテキスト
/// * `state`: アプリケーションの状態
/// 
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
fn draw_progress_bar_to(window: HWND, target: HDC, state: &AppState) -> WinResult<()> {
    let mut client = RECT::default();
    unsafe {
        let _ = GetClientRect(window, &mut client);
    }
    let track = RECT {
        left: 30,
        top: 451,
        right: client.right - 30,
        bottom: 457,
    };
    let width = track.right - track.left;
    let height = track.bottom - track.top;
    let memory = unsafe { CreateCompatibleDC(Some(target)) };
    if memory.0.is_null() {
        return Err(windows::core::Error::new(
            E_FAIL,
            "進捗バーのオフスクリーン描画領域を作成できません。",
        ));
    }

    let bitmap = unsafe { CreateCompatibleBitmap(target, width, height) };
    if bitmap.0.is_null() {
        unsafe {
            let _ = DeleteDC(memory);
        }
        return Err(windows::core::Error::new(
            E_FAIL,
            "進捗バーの描画バッファーを作成できません。",
        ));
    }
    let old_bitmap = unsafe { SelectObject(memory, HGDIOBJ(bitmap.0)) };
    let local_track = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    fill_round_rect(
        memory,
        local_track,
        rgb(230, 232, 230),
        rgb(230, 232, 230),
        5,
    );

    let progress_width =
        ((width as f32 * state.progress_value / 100.0).round() as i32).clamp(0, width);
    if progress_width > 0 {
        let progress_color = if matches!(state.active_operation, Some(Operation::Uninstall))
            || (state.progress_phase == Some(ProgressPhase::Finalizing) && !state.installed)
        {
            rgb(187, 111, 101)
        } else {
            rgb(48, 116, 204)
        };
        let filled = RECT {
            right: progress_width,
            ..local_track
        };
        fill_round_rect(memory, filled, progress_color, progress_color, 5);
    }

    let blit_result = unsafe {
        BitBlt(
            target,
            track.left,
            track.top,
            width,
            height,
            Some(memory),
            0,
            0,
            SRCCOPY,
        )
    };
    unsafe {
        let _ = SelectObject(memory, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(memory);
    }
    blit_result.map_err(|_| windows::core::Error::new(E_FAIL, "進捗バーを画面に描画できません。"))
}

/// 操作を開始する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
/// * `operation`: 操作
fn start_operation(window: HWND, state: &mut AppState, operation: Operation) {
    if state.receiver.is_some() {
        return;
    }

    let invocation = match operation_invocation(operation) {
        Ok(invocation) => invocation,
        Err(error) => {
            show_message_box(Some(window), &error, "Samoyed IME");
            return;
        }
    };

    let (sender, receiver) = mpsc::channel();
    state.receiver = Some(receiver);
    state.has_error = false;
    state.active_operation = Some(operation);
    state.progress_target = 0;
    state.progress_value = 0.0;
    state.progress_phase = None;
    state.progress_last_frame = Instant::now();
    state.progress_draw_failed = false;
    if unsafe {
        SetTimer(
            Some(window),
            PROGRESS_TIMER_ID,
            PROGRESS_TIMER_INTERVAL_MS,
            None,
        )
    } == 0
    {
        state.receiver = None;
        state.active_operation = None;
        state.update_controls(window);
        show_message_box(
            Some(window),
            "進捗表示を開始できませんでした。もう一度お試しください。",
            "Samoyed IME",
        );
        return;
    }
    state.update_controls(window);

    let window_value = window.0 as isize;
    if let Err(error) = thread::Builder::new()
        .name("samoyed-ime-installer".to_string())
        .spawn(move || {
            let result = run_powershell(operation, invocation, window_value);
            let _ = sender.send(result);
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(window_value as *mut c_void)),
                    OPERATION_COMPLETE,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        })
    {
        unsafe {
            let _ = KillTimer(Some(window), PROGRESS_TIMER_ID);
        }
        state.receiver = None;
        state.active_operation = None;
        state.progress_target = 0;
        state.progress_value = 0.0;
        state.progress_phase = None;
        state.update_controls(window);
        show_message_box(
            Some(window),
            &format!("処理を開始できませんでした: {error}"),
            "Samoyed IME",
        );
    }
}

/// インストールの実行を表す構造体
#[derive(Debug, Clone)]
struct Invocation {
    script: PathBuf,               // 実行する PowerShell スクリプトのパス
    dll: Option<PathBuf>,          // バンドルされた DLL のパス (存在する場合)
    settings_app: Option<PathBuf>, // 設定画面用実行ファイルのパス (存在する場合)
    tsf_module: Option<PathBuf>,   // 現在の TSF 登録ヘルパー (必要な場合)
}

/// 操作に応じた Invocation を取得する。
/// 引数:
/// * `operation`: 操作
///
/// 戻り値:
/// * `Result<Invocation, String>`: 成功した場合は Ok(Invocation), 失敗した場合は Err(error)
fn operation_invocation(operation: Operation) -> Result<Invocation, String> {
    match operation {
        Operation::Install => discover_install_assets(),
        Operation::Uninstall => {
            let install_root = machine_install_root()
                .ok_or_else(|| "ProgramFiles が見つかりません。".to_string())?;
            if !install_root.join(".samoyed-ime-install.json").is_file() {
                return Err("Samoyed IME はこのPCにインストールされていません。".to_string());
            }
            let (script, tsf_module) = discover_uninstall_assets()?;
            Ok(Invocation {
                script,
                dll: None,
                settings_app: None,
                tsf_module: Some(tsf_module),
            })
        }
    }
}

/// アンインストールに必要なファイルを探索する。
///
/// 戻り値:
/// * `Result<(PathBuf, PathBuf), String>`: 成功した場合は Ok((script, tsf_module)), 失敗した場合は Err(error)
fn discover_uninstall_assets() -> Result<(PathBuf, PathBuf), String> {
    let executable_dir = std::env::current_exe()
        .map_err(|error| format!("EXE の場所を取得できません: {error}"))?
        .parent()
        .ok_or_else(|| "EXE のフォルダーを取得できません。".to_string())?
        .to_path_buf();
    let repository_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let mut candidates = Vec::new();
    if let Some(install_root) = machine_install_root() {
        candidates.push(install_root);
    }
    candidates.extend([
        executable_dir.join("scripts"),
        executable_dir,
        repository_root.join("scripts"),
    ]);

    for script_dir in candidates {
        let script = script_dir.join("uninstall_user.ps1");
        let tsf_module = script_dir.join("user_tsf.psm1");
        if script.is_file() && tsf_module.is_file() {
            return Ok((script, tsf_module));
        }
    }

    Err("最新のアンインストーラーと TSF ヘルパーが見つかりません。EXE の隣に scripts フォルダーを配置してください。".to_string())
}

/// インストールに必要なファイルを探索する。
///
/// 戻り値:
/// * `Result<Invocation, String>`: 成功した場合は Ok(Invocation), 失敗した場合は Err(error)
fn discover_install_assets() -> Result<Invocation, String> {
    let executable_dir = std::env::current_exe()
        .map_err(|error| format!("EXE の場所を取得できません: {error}"))?
        .parent()
        .ok_or_else(|| "EXE のフォルダーを取得できません。".to_string())?
        .to_path_buf();

    let repository_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let candidates = [
        (
            executable_dir.join("scripts"),
            executable_dir.join("ime_tsf.dll"),
        ),
        (executable_dir.clone(), executable_dir.join("ime_tsf.dll")),
        (
            repository_root.join("scripts"),
            repository_root
                .join("target")
                .join("release")
                .join("ime_tsf.dll"),
        ),
    ];

    for (script_dir, bundled_dll) in candidates {
        let script = script_dir.join("install_user.ps1");
        if !script.is_file() {
            continue;
        }

        for required in [
            "samoyed-ime.ico",
            "samoyed-ime.png",
            "user_tsf.psm1",
            "uninstall_user.ps1",
        ] {
            if !script_dir.join(required).is_file() {
                return Err(format!(
                    "必要なインストールファイルがありません: {}",
                    script_dir.display()
                ));
            }
        }

        let dll = if bundled_dll.is_file() {
            Some(bundled_dll)
        } else {
            None
        };
        let settings_app = [
            executable_dir.join("samoyed-ime-settings.exe"),
            executable_dir.join("samoyed-ime-installer.exe"),
            repository_root
                .join("target")
                .join("release")
                .join("samoyed-ime-installer.exe"),
        ]
        .into_iter()
        .find(|path| path.is_file());

        return Ok(Invocation {
            script,
            dll,
            settings_app,
            tsf_module: None,
        });
    }

    Err(
        "インストーラーファイルが見つかりません。EXE の隣に scripts フォルダーを配置してください。"
            .to_string(),
    )
}

/// アプリケーションのアイコンを読み込む。
/// 
/// 戻り値:
/// * `WinResult<HICON>`: 成功した場合は Ok(HICON), 失敗した場合は Err(error)
fn load_app_icon() -> WinResult<HICON> {
    let icon_path = app_asset_path("samoyed-ime.ico")?;
    let icon_path: Vec<u16> = icon_path
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let icon = unsafe {
        LoadImageW(
            None,
            PCWSTR(icon_path.as_ptr()),
            IMAGE_ICON,
            64,
            64,
            LR_LOADFROMFILE,
        )?
    };
    Ok(HICON(icon.0))
}

/// アプリケーションのロゴを読み込む。
///
/// 戻り値:
/// * `WinResult<BrandImage>`: 成功した場合は Ok(BrandImage), 失敗した場合は Err(error)
fn load_app_logo() -> WinResult<BrandImage> {
    BrandImage::load(&app_asset_path("samoyed-ime.png")?)
}

/// 指定されたファイル名のアプリケーションアセットのパスを取得する。
///
/// 引数:
/// * `file_name`: ファイル名
///
/// 戻り値:
/// * `WinResult<PathBuf>`: 成功した場合は Ok(PathBuf), 失敗した場合は Err(error)
fn app_asset_path(file_name: &str) -> WinResult<PathBuf> {
    let executable_dir = std::env::current_exe()
        .map_err(|error| windows::core::Error::new(E_FAIL, error.to_string()))?
        .parent()
        .ok_or_else(|| windows::core::Error::new(E_FAIL, "EXE の場所を取得できません。"))?
        .to_path_buf();
    let repository_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    let mut candidates = vec![
        executable_dir.join("scripts").join(file_name),
        executable_dir.join(file_name),
        repository_root.join("scripts").join(file_name),
    ];
    if let Some(install_root) = machine_install_root() {
        candidates.push(install_root.join(file_name));
    }

    candidates
        .into_iter()
        .find(|path| path.is_file())
        .ok_or_else(|| windows::core::Error::new(E_FAIL, format!("{file_name} が見つかりません。")))
}

/// マシン全体へのインストール先ディレクトリを取得する。
///
/// 戻り値:
/// * `Option<PathBuf>`: 成功した場合は Some(PathBuf), 失敗した場合は None
fn machine_install_root() -> Option<PathBuf> {
    std::env::var_os("ProgramFiles").map(|path| PathBuf::from(path).join("SamoyedIME"))
}

/// PowerShell を実行する。
///
/// 引数:
/// * `operation`: 操作
/// * `invocation`: 実行するスクリプトと DLL の情報
///
/// 戻り値:
/// * `OperationResult`: 実行結果
fn run_powershell(
    operation: Operation,
    invocation: Invocation,
    window_value: isize,
) -> OperationResult {
    let executable = std::env::var_os("SystemRoot")
        .map(PathBuf::from)
        .map(|root| {
            root.join("System32")
                .join("WindowsPowerShell")
                .join("v1.0")
                .join("powershell.exe")
        });

    let result = executable
        .filter(|path| path.is_file())
        .ok_or_else(|| "Windows PowerShell が見つかりません。".to_string())
        .and_then(|executable| {
            let mut command = Command::new(executable);
            command
                .arg("-NoProfile")
                .arg("-ExecutionPolicy")
                .arg("Bypass")
                .arg("-File")
                .arg(invocation.script)
                .env("SAMOYED_GUI_PROGRESS", "1");
            if let Some(dll) = invocation.dll {
                command.arg("-DllPath").arg(dll);
            }
            if let Some(settings_app) = invocation.settings_app {
                command.arg("-SettingsAppPath").arg(settings_app);
            }
            if let Some(tsf_module) = invocation.tsf_module {
                command.arg("-TsfModulePath").arg(tsf_module);
            }
            use std::os::windows::process::CommandExt;
            command.creation_flags(CREATE_NO_WINDOW);
            command.stdout(Stdio::piped()).stderr(Stdio::piped());
            let child = command
                .spawn()
                .map_err(|error| format!("PowerShell を起動できませんでした: {error}"))?;
            capture_child_output(child, window_value)
        })
        .map(|output| output_result(operation, output));

    match result {
        Ok(result) => result,
        Err(details) => OperationResult {
            operation,
            success: false,
            details,
        },
    }
}

/// PowerShell の子プロセスの出力をキャプチャする。
///
/// 引数:
/// * `child`: キャプチャする子プロセス
/// * `window_value`: ウィンドウの値
///
/// 戻り値:
/// * `Result<Output, String>`: キャプチャした出力、またはエラー
fn capture_child_output(
    mut child: std::process::Child,
    window_value: isize,
) -> Result<Output, String> {
    let Some(stdout) = child.stdout.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("PowerShell の標準出力を取得できませんでした。".to_string());
    };
    let Some(mut stderr) = child.stderr.take() else {
        let _ = child.kill();
        let _ = child.wait();
        return Err("PowerShell のエラー出力を取得できませんでした。".to_string());
    };
    let stderr_reader = match thread::Builder::new()
        .name("samoyed-installer-stderr".to_string())
        .spawn(move || {
            let mut output = Vec::new();
            stderr.read_to_end(&mut output).map(|_| output)
        }) {
        Ok(reader) => reader,
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            return Err(format!("エラー出力を読み取れませんでした: {error}"));
        }
    };

    let stdout_result = read_stdout_progress(stdout, window_value);
    if stdout_result.is_err() {
        let _ = child.kill();
    }
    let status_result = child.wait();
    let stderr_result = stderr_reader
        .join()
        .map_err(|_| "PowerShell のエラー出力を読み取る処理が停止しました。".to_string())
        .and_then(|result| {
            result.map_err(|error| format!("エラー出力を読み取れませんでした: {error}"))
        });

    let status = status_result
        .map_err(|error| format!("PowerShell の終了状態を取得できませんでした: {error}"))?;
    let stdout = stdout_result
        .map_err(|error| format!("PowerShell の出力を読み取れませんでした: {error}"))?;
    let stderr = stderr_result?;

    Ok(Output {
        status,
        stdout,
        stderr,
    })
}

/// 標準出力を読み取り、進捗情報を解析する。
///
/// 引数:
/// * `stdout`: 標準出力のリーダー
/// * `window_value`: ウィンドウの値
///
/// 戻り値:
/// * `std::io::Result<Vec<u8>>`: 標準出力の内容、またはエラー
fn read_stdout_progress(stdout: impl Read, window_value: isize) -> std::io::Result<Vec<u8>> {
    let mut reader = BufReader::new(stdout);
    let mut output = Vec::new();
    loop {
        let mut line = Vec::new();
        if reader.read_until(b'\n', &mut line)? == 0 {
            break;
        }
        if let Some((percent, phase)) = parse_progress_marker(&line) {
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(window_value as *mut c_void)),
                    OPERATION_PROGRESS,
                    WPARAM(usize::from(percent)),
                    LPARAM(phase as isize),
                );
            }
        } else {
            output.extend_from_slice(&line);
        }
    }
    Ok(output)
}

/// 進捗マーカーを解析する。
///
/// 引数:
/// * `line`: 解析する行
///
/// 戻り値:
/// * `Option<(u8, ProgressPhase)>`: 解析された進捗情報、または None
fn parse_progress_marker(line: &[u8]) -> Option<(u8, ProgressPhase)> {
    let line = line.strip_suffix(b"\n").unwrap_or(line);
    let line = line.strip_suffix(b"\r").unwrap_or(line);
    let mut fields = line.split(|byte| *byte == b'|');
    if fields.next()? != b"SAMOYED_PROGRESS" {
        return None;
    }

    let percent = std::str::from_utf8(fields.next()?)
        .ok()?
        .parse::<u8>()
        .ok()?;
    let phase = match fields.next()? {
        b"PREPARING" => ProgressPhase::Preparing,
        b"BUILDING" => ProgressPhase::Building,
        b"COPYING" => ProgressPhase::Copying,
        b"REGISTERING" => ProgressPhase::Registering,
        b"FINALIZING" => ProgressPhase::Finalizing,
        b"CHECKING" => ProgressPhase::Checking,
        b"REMOVING_PROFILE" => ProgressPhase::RemovingProfile,
        b"REMOVING_FILES" => ProgressPhase::RemovingFiles,
        _ => return None,
    };
    if fields.next().is_some() || percent > 95 {
        return None;
    }
    Some((percent, phase))
}

/// PowerShell の実行結果を OperationResult に変換する。
///
/// 引数:
/// * `operation`: 操作
/// * `output`: PowerShell の実行結果
///
/// 戻り値:
/// * `OperationResult`: 変換された結果
fn output_result(operation: Operation, output: Output) -> OperationResult {
    let success = output.status.success();
    let mut details = String::from_utf8_lossy(&output.stdout).trim().to_string();
    let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
    if !stderr.is_empty() {
        if !details.is_empty() {
            details.push_str("\n\n");
        }
        details.push_str(&stderr);
    }
    if !success && details.is_empty() {
        details = format!("PowerShell が終了コード {} を返しました。", output.status);
    }
    OperationResult {
        operation,
        success,
        details,
    }
}

/// 操作の完了処理を行う。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
fn finish_operation(window: HWND, state: &mut AppState) {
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
        show_completion_dialog(Some(window), result.operation);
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

/// ウィンドウを描画する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
fn paint_window(window: HWND, state: &mut AppState) {
    let mut progress_error = None;
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(window, &mut paint) };
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(window, &mut client) };

    fill_rect(
        hdc,
        RECT {
            left: 0,
            top: 0,
            right: client.right,
            bottom: client.bottom,
        },
        rgb(247, 247, 244),
    );
    fill_rect(
        hdc,
        RECT {
            left: 0,
            top: 0,
            right: client.right,
            bottom: 138,
        },
        rgb(255, 255, 255),
    );
    fill_rect(
        hdc,
        RECT {
            left: 0,
            top: 137,
            right: client.right,
            bottom: 138,
        },
        rgb(226, 228, 230),
    );
    fill_rect(
        hdc,
        RECT {
            left: 31,
            top: 134,
            right: 68,
            bottom: 137,
        },
        rgb(48, 116, 204),
    );

    let logo_drawn = state.logo.draw(hdc, 31, 23, 86, 86);
    draw_text(
        hdc,
        "Samoyed IME",
        RECT {
            left: 132,
            top: 34,
            right: 470,
            bottom: 76,
        },
        rgb(34, 41, 52),
        29,
        FW_BOLD.0 as i32,
        single_line_text(),
    );
    draw_text(
        hdc,
        "日本語入力システム",
        RECT {
            left: 134,
            top: 79,
            right: 470,
            bottom: 103,
        },
        rgb(111, 117, 124),
        13,
        400,
        single_line_text(),
    );

    let (status_text, status_color) = match state.active_operation {
        Some(Operation::Install) => ("インストール中", rgb(48, 116, 204)),
        Some(Operation::Uninstall) => ("アンインストール中", rgb(187, 111, 101)),
        None if state.installed => ("インストール済み", rgb(48, 135, 101)),
        None => ("未インストール", rgb(129, 112, 87)),
    };
    draw_text(
        hdc,
        "状態",
        RECT {
            left: client.right - 166,
            top: 38,
            right: client.right - 30,
            bottom: 57,
        },
        rgb(139, 144, 150),
        11,
        400,
        single_line_text(),
    );
    fill_ellipse(
        hdc,
        RECT {
            left: client.right - 165,
            top: 70,
            right: client.right - 155,
            bottom: 80,
        },
        status_color,
    );
    draw_text(
        hdc,
        status_text,
        RECT {
            left: client.right - 147,
            top: 63,
            right: client.right - 30,
            bottom: 88,
        },
        rgb(52, 58, 64),
        13,
        FW_BOLD.0 as i32,
        single_line_text(),
    );

    let margin = 30;
    let gap = 18;
    let card_width = (client.right - margin * 2 - gap) / 2;
    draw_text(
        hdc,
        "操作",
        RECT {
            left: margin,
            top: 151,
            right: 67,
            bottom: 171,
        },
        rgb(90, 101, 114),
        12,
        FW_BOLD.0 as i32,
        single_line_text(),
    );
    fill_rect(
        hdc,
        RECT {
            left: 73,
            top: 161,
            right: client.right - margin,
            bottom: 162,
        },
        rgb(222, 224, 222),
    );
    let left_card = RECT {
        left: margin,
        top: 180,
        right: margin + card_width,
        bottom: 393,
    };
    let right_card = RECT {
        left: left_card.right + gap,
        top: left_card.top,
        right: client.right - margin,
        bottom: left_card.bottom,
    };
    draw_action_card(
        hdc,
        left_card,
        "インストール",
        "このPCにSamoyed IMEを\nインストールします。",
        rgb(48, 116, 204),
    );
    draw_action_card(
        hdc,
        right_card,
        "アンインストール",
        "このPCの登録と\nインストールファイルを削除します。",
        rgb(187, 111, 101),
    );

    let (message, message_color) = match state.active_operation {
        Some(Operation::Install) => ("インストールを進めています。", rgb(91, 98, 104)),
        Some(Operation::Uninstall) => ("アンインストールを進めています。", rgb(91, 98, 104)),
        None if state.has_error => (
            "処理に失敗しました。エラーの詳細を確認してください。",
            rgb(169, 73, 68),
        ),
        None if state.installed => (
            "入力方式の切り替えから Samoyed IME を選択できます。",
            rgb(91, 98, 104),
        ),
        None => (
            "インストール後、Windows の入力方式一覧から選択できます。",
            rgb(91, 98, 104),
        ),
    };
    draw_text(
        hdc,
        message,
        RECT {
            left: 30,
            top: 402,
            right: client.right - 30,
            bottom: 431,
        },
        message_color,
        12,
        400,
        single_line_text(),
    );
    if state.active_operation.is_some() || state.progress_phase.is_some() {
        let progress_label = state
            .progress_phase
            .map(ProgressPhase::label)
            .unwrap_or("処理を開始しています");
        draw_text(
            hdc,
            progress_label,
            RECT {
                left: 30,
                top: 433,
                right: client.right - 30,
                bottom: 448,
            },
            rgb(115, 121, 125),
            10,
            400,
            single_line_text(),
        );
        if !state.progress_draw_failed {
            if let Err(error) = draw_progress_bar_to(window, hdc, state) {
                state.progress_draw_failed = true;
                progress_error = Some(error.to_string());
            }
        }
    }
    draw_text(
        hdc,
        "管理者権限が必要  ・  このPCの全ユーザーが対象",
        RECT {
            left: 30,
            top: 468,
            right: client.right - 30,
            bottom: 490,
        },
        rgb(136, 139, 140),
        11,
        400,
        single_line_text(),
    );

    unsafe {
        let _ = EndPaint(window, &paint);
    }
    if let Some(error) = progress_error {
        unsafe {
            let _ = KillTimer(Some(window), PROGRESS_TIMER_ID);
        }
        show_message_box(
            Some(window),
            &format!("進捗バーを描画できませんでした: {error}"),
            "Samoyed IME",
        );
    }
    if !logo_drawn && !state.logo_error_reported {
        state.logo_error_reported = true;
        show_message_box(
            Some(window),
            "高解像度ロゴを描画できませんでした。",
            "Samoyed IME",
        );
    }
}

/// アクションカードを描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `card`: カードの矩形
/// * `title`: カードのタイトル
/// * `description`: カードの説明
/// * `accent`: カードのアクセントカラー
fn draw_action_card(hdc: HDC, card: RECT, title: &str, description: &str, accent: COLORREF) {
    fill_round_rect(hdc, card, rgb(255, 255, 255), rgb(224, 225, 222), 7);
    fill_rect(
        hdc,
        RECT {
            left: card.left + 1,
            top: card.top + 16,
            right: card.left + 4,
            bottom: card.bottom - 16,
        },
        accent,
    );
    draw_text(
        hdc,
        title,
        RECT {
            left: card.left + 24,
            top: card.top + 24,
            right: card.right - 20,
            bottom: card.top + 58,
        },
        rgb(39, 45, 51),
        20,
        FW_BOLD.0 as i32,
        single_line_text(),
    );
    draw_text(
        hdc,
        description,
        RECT {
            left: card.left + 24,
            top: card.top + 69,
            right: card.right - 20,
            bottom: card.bottom - 16,
        },
        rgb(105, 111, 116),
        13,
        400,
        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x10),
    );
}

/// アクションボタンを描画する。
///
/// 引数:
/// * `item`: 描画するアイテムの情報
/// * `state`: アプリケーションの状態
fn draw_action_button(item: &DRAWITEMSTRUCT, state: &AppState) {
    let is_install = item.CtlID as usize == INSTALL_BUTTON_ID;
    let available = if is_install {
        !state.installed
    } else {
        state.installed
    };
    let busy = state.receiver.is_some();
    let disabled = !available || busy || item.itemState.0 & ODS_DISABLED.0 != 0;
    let pressed = item.itemState.0 & ODS_SELECTED.0 != 0;
    let hovered = item.itemState.0 & ODS_HOTLIGHT.0 != 0;

    let (background, border, foreground) = if disabled {
        (rgb(237, 237, 234), rgb(237, 237, 234), rgb(151, 153, 154))
    } else if is_install {
        let background = if pressed {
            rgb(35, 91, 166)
        } else if hovered {
            rgb(58, 124, 208)
        } else {
            rgb(48, 116, 204)
        };
        (background, background, rgb(255, 255, 255))
    } else {
        (
            if pressed || hovered {
                rgb(249, 246, 243)
            } else {
                rgb(255, 255, 255)
            },
            rgb(222, 216, 211),
            rgb(145, 83, 75),
        )
    };
    fill_round_rect(item.hDC, item.rcItem, background, border, 6);

    let label = if busy {
        if is_install {
            "インストール中…"
        } else {
            "アンインストール中…"
        }
    } else if available {
        if is_install {
            "インストールする"
        } else {
            "アンインストールする"
        }
    } else if is_install {
        "インストール済み"
    } else {
        "未インストール"
    };
    draw_text(
        item.hDC,
        label,
        item.rcItem,
        foreground,
        14,
        FW_BOLD.0 as i32,
        centered_text(),
    );
}

/// 矩形を塗りつぶす。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 塗りつぶす矩形
/// * `color`: 塗りつぶす色
fn fill_rect(hdc: HDC, rect: RECT, color: COLORREF) {
    let brush = unsafe { CreateSolidBrush(color) };
    unsafe {
        let _ = FillRect(hdc, &rect, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

/// 矩形を角丸で塗りつぶす。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 塗りつぶす矩形
/// * `fill`: 塗りつぶす色
/// * `border`: 枠線の色
/// * `radius`: 角丸の半径
fn fill_round_rect(hdc: HDC, rect: RECT, fill: COLORREF, border: COLORREF, radius: i32) {
    let brush = unsafe { CreateSolidBrush(fill) };
    let pen = unsafe { CreatePen(PS_SOLID, 1, border) };
    let old_brush = unsafe { SelectObject(hdc, HGDIOBJ(brush.0)) };
    let old_pen = unsafe { SelectObject(hdc, HGDIOBJ(pen.0)) };
    unsafe {
        let _ = RoundRect(
            hdc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius,
            radius,
        );
        let _ = SelectObject(hdc, old_pen);
        let _ = SelectObject(hdc, old_brush);
        let _ = DeleteObject(HGDIOBJ(pen.0));
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

/// 楕円を塗りつぶす。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 塗りつぶす楕円の矩形
/// * `fill`: 塗りつぶす色
fn fill_ellipse(hdc: HDC, rect: RECT, fill: COLORREF) {
    let brush = unsafe { CreateSolidBrush(fill) };
    let old_brush = unsafe { SelectObject(hdc, HGDIOBJ(brush.0)) };
    let pen = unsafe { CreatePen(PS_SOLID, 0, fill) };
    let old_pen = unsafe { SelectObject(hdc, HGDIOBJ(pen.0)) };
    unsafe {
        let _ = Ellipse(hdc, rect.left, rect.top, rect.right, rect.bottom);
        let _ = SelectObject(hdc, old_pen);
        let _ = SelectObject(hdc, old_brush);
        let _ = DeleteObject(HGDIOBJ(pen.0));
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

/// 文字列を描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `text`: 描画する文字列
/// * `rect`: 描画する矩形
/// * `color`: 文字色
/// * `size`: フォントサイズ
/// * `weight`: フォントの太さ
/// * `format`: 描画のフォーマット
fn draw_text(
    hdc: HDC,
    text: &str,
    mut rect: RECT,
    color: COLORREF,
    size: i32,
    weight: i32,
    format: windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT,
) {
    let mut wide: Vec<u16> = text.encode_utf16().collect();
    let font = unsafe {
        CreateFontW(
            -size,
            0,
            0,
            0,
            weight,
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
    let old_font = unsafe { SelectObject(hdc, HGDIOBJ(font.0)) };
    unsafe {
        let _ = SetBkMode(hdc, TRANSPARENT);
        let _ = SetTextColor(hdc, color);
        let _ = DrawTextW(hdc, &mut wide, &mut rect, format);
        let _ = SelectObject(hdc, old_font);
        let _ = DeleteObject(HGDIOBJ(font.0));
    }
}

fn rgb(red: u8, green: u8, blue: u8) -> COLORREF {
    COLORREF(u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16))
}

fn centered_text() -> windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT {
    windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x01 | 0x04 | 0x20)
}

fn single_line_text() -> windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT {
    windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x20 | 0x8000)
}

/// メッセージボックスを表示する。
///
/// 引数:
/// * `owner`: 親ウィンドウのハンドル (None の場合は親ウィンドウなし)
/// * `text`: メッセージテキスト
/// * `title`: メッセージボックスのタイトル
fn show_message_box(owner: Option<HWND>, text: &str, title: &str) {
    show_message_box_with_style(owner, text, title, MB_ICONERROR);
}

/// 操作完了のダイアログを表示する。
///
/// 引数:
/// * `owner`: 親ウィンドウのハンドル (None の場合は親ウィンドウなし)
/// * `operation`: 操作の種類 (インストールまたはアンインストール)
fn show_completion_dialog(owner: Option<HWND>, operation: Operation) {
    let (title, message) = match operation {
        Operation::Install => (
            "インストール完了",
            "Samoyed IMEをインストールしました。\n入力方式の切り替えから選択できます。",
        ),
        Operation::Uninstall => (
            "アンインストール完了",
            "Samoyed IMEをアンインストールしました。",
        ),
    };
    show_message_box_with_style(owner, message, title, MB_ICONINFORMATION);
}

/// メッセージボックスを表示する。
///
/// 引数:
/// * `owner`: 親ウィンドウのハンドル (None の場合は親ウィンドウなし)
/// * `text`: メッセージテキスト
/// * `title`: メッセージボックスのタイトル
/// * `icon`: メッセージボックスのアイコンスタイル
fn show_message_box_with_style(
    owner: Option<HWND>,
    text: &str,
    title: &str,
    icon: MESSAGEBOX_STYLE,
) {
    let text: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    let title: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let _ = MessageBoxW(
            owner,
            PCWSTR(text.as_ptr()),
            PCWSTR(title.as_ptr()),
            MB_OK | icon,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::windows::process::ExitStatusExt;

    #[test]
    fn failed_script_output_is_preserved_for_the_error_dialog() {
        let result = output_result(
            Operation::Install,
            Output {
                status: std::process::ExitStatus::from_raw(1),
                stdout: Vec::new(),
                stderr: b"TSF registration failed".to_vec(),
            },
        );

        assert!(!result.success);
        assert!(result.details.contains("TSF registration failed"));
    }

    #[test]
    fn progress_markers_are_parsed_and_invalid_markers_are_ignored() {
        assert_eq!(
            parse_progress_marker(b"SAMOYED_PROGRESS|45|REMOVING_PROFILE\r\n"),
            Some((45, ProgressPhase::RemovingProfile))
        );
        assert_eq!(
            parse_progress_marker(b"SAMOYED_PROGRESS|99|FINALIZING\n"),
            None
        );
        assert_eq!(parse_progress_marker(b"ordinary output\n"), None);
    }

    #[test]
    fn progress_interpolation_is_smooth_and_never_overshoots() {
        let next = next_progress_value(20.0, 60.0, 0.016);
        assert!(next > 20.0);
        assert!(next < 60.0);

        assert!((next_progress_value(99.0, 100.0, 0.016) - 99.88).abs() < 0.001);
        assert!(next_progress_value(0.0, 100.0, 1.0) < 3.0);
    }
}
