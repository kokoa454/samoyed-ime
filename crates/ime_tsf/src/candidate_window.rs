use std::cell::RefCell;
use std::ffi::c_void;
use std::rc::Rc;
use std::sync::{Mutex, OnceLock};

use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Dwm::{
    DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUNDSMALL, DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap,
    CreateCompatibleDC, CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET,
    DRAW_TEXT_FORMAT, DeleteDC, DeleteObject, DrawTextW, EndPaint, FillRect, GetMonitorInfoW,
    HGDIOBJ, InvalidateRect, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromRect,
    OUT_DEFAULT_PRECIS, PS_SOLID, RoundRect, SRCCOPY, SelectObject, SetBkMode, SetTextColor,
    TRANSPARENT,
};
use windows::Win32::UI::TextServices::{
    ITfComposition, ITfContext, ITfEditSession, ITfEditSession_Impl, ITfSource, ITfTextLayoutSink,
    ITfTextLayoutSink_Impl, TF_E_NOLAYOUT, TF_ES_ASYNC, TF_ES_READ, TF_LC_CHANGE, TfLayoutCode,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_WNDPROC, GetClientRect, HWND_MESSAGE,
    HWND_TOPMOST, IsWindow, KillTimer, LWA_ALPHA, PostMessageW, SW_HIDE, SW_SHOWNOACTIVATE,
    SWP_NOACTIVATE, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW, SetWindowPos,
    ShowWindow, WM_APP, WM_ERASEBKGND, WM_NCDESTROY, WM_PAINT, WM_TIMER, WS_EX_LAYERED,
    WS_EX_NOACTIVATE, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
};
use windows::core::{BOOL, Interface, Ref, Result as WinResult, implement, w};

use crate::logging::log;

const MAX_CANDIDATE_HEIGHT: i32 = 270; // 候補ウィンドウの最大高さ
const CANDIDATE_WIDTH: i32 = 300; // 候補ウィンドウの幅
const CANDIDATE_ROW_HEIGHT: i32 = 30; // 候補行の高さ
const CANDIDATE_VERTICAL_PADDING: i32 = 6; // 候補一覧の上下余白
const MAX_VISIBLE_CANDIDATES: usize = 8; // 一度に表示する候補の最大数
const WM_UPDATE_CANDIDATE_WINDOW: u32 = WM_APP + 1; // 候補ウィンドウの更新メッセージ
const WM_HIDE_CANDIDATE_WINDOW: u32 = WM_APP + 2; // 候補ウィンドウの非表示メッセージ
const FADE_TIMER_ID: usize = 1; // フェードアウトタイマーのID
const FADE_TIMER_INTERVAL_MS: u32 = 16; // フェードアウトタイマーの間隔（16ms ≈ 60FPS）
const FADE_STEP: u8 = 32; // フェードアウト時のアルファ値の減少量（0-255）

/// 候補ウィンドウの状態
struct WindowState {
    task_window: Option<isize>,                   // タスクウィンドウのハンドル
    candidate_window: Option<isize>,              // 候補ウィンドウのハンドル
    rect: RECT,                                   // 候補ウィンドウの位置とサイズ
    candidates: Vec<String>,                      // 候補文字列のリスト
    selection: usize,                             // 選択中の候補インデックス
    visible: bool,                                // ウィンドウが表示状態か
    fade_alpha: u8,                               // 現在の透明度
    fade_target: u8,                              // 目標透明度
    animation_timer_active: bool,                 // フェード用タイマーが動作中か
    selection_y: f32,                             // 選択ハイライトの現在位置
    selection_target_y: f32,                      // 選択ハイライトの目標位置
    selection_animation_active: bool,             // 選択位置のアニメーション中か
    applied_bounds: Option<(i32, i32, i32, i32)>, // 実際に設定したウィンドウ位置とサイズ
    anchor_locked: bool,                          // 表示中の候補ウィンドウの位置を固定する
}

static STATE: OnceLock<Mutex<WindowState>> = OnceLock::new(); // 候補ウィンドウの状態を保持するシングルトン

/// 候補ウィンドウの状態を取得する。
///
/// 戻り値:
/// * `&'static Mutex<WindowState>`: 候補ウィンドウの状態
fn state() -> &'static Mutex<WindowState> {
    STATE.get_or_init(|| {
        Mutex::new(WindowState {
            task_window: None,
            candidate_window: None,
            rect: RECT::default(),
            candidates: Vec::new(),
            selection: 0,
            visible: false,
            fade_alpha: 0,
            fade_target: 0,
            animation_timer_active: false,
            selection_y: 0.0,
            selection_target_y: 0.0,
            selection_animation_active: false,
            applied_bounds: None,
            anchor_locked: false,
        })
    })
}

/// レイアウト更新後に表示する候補の情報
struct PendingLayoutRequest {
    context: ITfContext,         // TSFコンテキスト
    composition: ITfComposition, // 表示対象のComposition
    client_id: u32,              // TSFクライアントID
    candidates: Vec<String>,     // 候補文字列のリスト
    selection: usize,            // 選択中の候補インデックス
    request_in_flight: bool,     // レイアウト変更要求が発行済みか
    active: bool,                // レイアウト変更通知が登録済みか
}

/// レイアウト変更通知の登録情報
struct LayoutSubscription {
    source: ITfSource,                          // ITfSourceオブジェクト
    cookie: u32,                                // UnadviseSinkで使うCookie
    _sink: ITfTextLayoutSink,                   // ITfTextLayoutSinkオブジェクト
    pending: Rc<RefCell<PendingLayoutRequest>>, // 保留中のレイアウト変更要求
}

// COMインターフェースはアドバイス登録したスレッドで管理する
thread_local! {
    static LAYOUT_SUBSCRIPTION: RefCell<Option<LayoutSubscription>> =
        RefCell::new(None);
}

/// 候補ウィンドウの表示位置を取得するための通知登録を解除する。
///
/// 引数:
/// * `expected`: 解除したいレイアウト変更要求（指定した場合、同じものだけ解除する）
fn remove_layout_subscription(expected: Option<&Rc<RefCell<PendingLayoutRequest>>>) {
    let subscription = LAYOUT_SUBSCRIPTION.with(|slot| {
        let mut slot = slot.borrow_mut();

        let should_remove = match (slot.as_ref(), expected) {
            (Some(current), Some(expected)) => Rc::ptr_eq(&current.pending, expected),
            (Some(_), None) => true,
            (None, _) => false,
        };

        if should_remove { slot.take() } else { None }
    });

    if let Some(subscription) = subscription {
        subscription.pending.borrow_mut().active = false;

        if let Err(error) = unsafe { subscription.source.UnadviseSink(subscription.cookie) } {
            log(&format!("[SamoyedIME] UnadviseSink failed: {:?}", error));
        } else {
            log("[SamoyedIME] Text layout sink unadvised");
        }
    }
}

/// テキストレイアウト変更を監視するSink。
#[implement(ITfTextLayoutSink)]
struct LayoutRetrySink {
    pending: Rc<RefCell<PendingLayoutRequest>>,
}

impl LayoutRetrySink {
    /// コンストラクタ。
    fn new(pending: Rc<RefCell<PendingLayoutRequest>>) -> Self {
        Self { pending }
    }
}

impl ITfTextLayoutSink_Impl for LayoutRetrySink_Impl {
    /// テキストレイアウト変更を受け取る。
    ///
    /// 引数:
    /// * `pic`: レイアウトが変化したContext
    /// * `lcode`: レイアウト変更コード
    /// * `_pview`: 対象のContextView
    ///
    /// 戻り値:
    /// * `WinResult<()>`: 処理結果
    fn OnLayoutChange(
        &self,
        pic: Ref<'_, ITfContext>,
        lcode: TfLayoutCode,
        _pview: Ref<'_, windows::Win32::UI::TextServices::ITfContextView>,
    ) -> WinResult<()> {
        if lcode != TF_LC_CHANGE {
            return Ok(());
        }

        let callback_context = pic.ok()?;

        let (context, client_id) = {
            let mut request = self.pending.borrow_mut();

            if !request.active
                || request.context.as_raw() != callback_context.as_raw()
                || request.request_in_flight
            {
                return Ok(());
            }

            request.request_in_flight = true;

            (request.context.clone(), request.client_id)
        };

        log("[SamoyedIME] Layout changed; requesting read edit session");

        let edit_session: ITfEditSession = LayoutRetryEditSession::new(self.pending.clone()).into();

        match unsafe {
            context.RequestEditSession(client_id, &edit_session, TF_ES_ASYNC | TF_ES_READ)
        } {
            Ok(hr) if hr.0 >= 0 => {
                log(&format!(
                    "[SamoyedIME] Layout retry edit session requested: {:?}",
                    hr
                ));
            }
            Ok(hr) => {
                self.pending.borrow_mut().request_in_flight = false;

                log(&format!(
                    "[SamoyedIME] Layout retry request failed: {:?}",
                    hr
                ));
            }
            Err(error) => {
                self.pending.borrow_mut().request_in_flight = false;

                log(&format!(
                    "[SamoyedIME] RequestEditSession for layout retry failed: {:?}",
                    error
                ));
            }
        }

        Ok(())
    }
}

/// レイアウト更新後にテキスト位置を再取得するEditSession
#[implement(ITfEditSession)]
struct LayoutRetryEditSession {
    pending: Rc<RefCell<PendingLayoutRequest>>, // 保留中のレイアウト要求
}

impl LayoutRetryEditSession {
    /// コンストラクタ。
    fn new(pending: Rc<RefCell<PendingLayoutRequest>>) -> Self {
        Self { pending }
    }
}

impl ITfEditSession_Impl for LayoutRetryEditSession_Impl {
    /// 現在のEditCookieでテキスト位置を取得し、候補ウィンドウを表示する。
    ///
    /// 引数:
    /// * `ec`: 新しいEditCookie
    ///
    /// 戻り値:
    /// * `WinResult<()>`: 処理結果
    fn DoEditSession(&self, ec: u32) -> WinResult<()> {
        let (context, composition) = {
            let request = self.pending.borrow();

            if !request.active {
                return Ok(());
            }

            (request.context.clone(), request.composition.clone())
        };

        // 古いEditCookieを使い回さず、このEditSessionのecで再取得
        let rect = match composition_rect(&context, ec, &composition) {
            Ok(rect) if rect.right > rect.left && rect.bottom > rect.top => rect,
            Ok(_) => {
                self.pending.borrow_mut().request_in_flight = false;

                log(
                    "[SamoyedIME] Layout retry returned an empty rectangle; waiting for next layout",
                );

                return Ok(());
            }
            Err(error) => {
                self.pending.borrow_mut().request_in_flight = false;

                log(&format!(
                    "[SamoyedIME] Layout retry GetTextExt failed: {:?}",
                    error
                ));

                return Ok(());
            }
        };

        let (candidates, selection) = {
            let request = self.pending.borrow();

            if !request.active || request.composition.as_raw() != composition.as_raw() {
                return Ok(());
            }

            (request.candidates.clone(), request.selection)
        };

        if let Err(error) = queue_candidate_window_update(rect, &candidates, selection) {
            self.pending.borrow_mut().request_in_flight = false;

            log(&format!(
                "[SamoyedIME] Layout retry window update failed: {:?}",
                error
            ));

            return Err(error);
        }

        log("[SamoyedIME] Candidate window displayed after layout update");

        // 成功した要求だけ登録解除
        remove_layout_subscription(Some(&self.pending));

        Ok(())
    }
}

/// 保留中の候補要求に対するレイアウト変更通知を解除する。
fn cancel_layout_subscription() {
    remove_layout_subscription(None);
}

/// 候補の文字位置が取得できなかった場合、レイアウト更新後の再取得を準備する。
///
/// 引数:
/// * `context`: ITfContextオブジェクト
/// * `client_id`: TSFクライアントID
/// * `composition`: 表示対象のComposition
/// * `candidates`: 候補文字列のリスト
/// * `selection`: 選択中の候補インデックス
///
/// 戻り値:
/// * `WinResult<()>`: 登録に成功した場合
fn defer_until_layout(
    context: &ITfContext,
    client_id: u32,
    composition: &ITfComposition,
    candidates: &[String],
    selection: usize,
) -> WinResult<()> {
    // 同じContextに対する登録が既にある場合、最新の候補情報へ更新
    let existing_pending = LAYOUT_SUBSCRIPTION.with(|slot| {
        let slot = slot.borrow();

        slot.as_ref().and_then(|subscription| {
            let pending = &subscription.pending;

            if pending.borrow().context.as_raw() == context.as_raw() {
                Some(pending.clone())
            } else {
                None
            }
        })
    });

    if let Some(pending) = existing_pending {
        let mut request = pending.borrow_mut();

        request.composition = composition.clone();
        request.client_id = client_id;
        request.candidates = candidates.to_vec();
        request.selection = selection.min(candidates.len().saturating_sub(1));
        request.active = true;

        log("[SamoyedIME] Pending layout request updated");
        return Ok(());
    }

    // 別のContextの登録が残っている場合は先に解除
    cancel_layout_subscription();

    let pending = Rc::new(RefCell::new(PendingLayoutRequest {
        context: context.clone(),
        composition: composition.clone(),
        client_id,
        candidates: candidates.to_vec(),
        selection: selection.min(candidates.len().saturating_sub(1)),
        request_in_flight: false,
        active: true,
    }));

    let source: ITfSource = context.cast()?;

    let sink: ITfTextLayoutSink = LayoutRetrySink::new(pending.clone()).into();

    let cookie = unsafe { source.AdviseSink(&ITfTextLayoutSink::IID, &sink)? };

    LAYOUT_SUBSCRIPTION.with(|slot| {
        *slot.borrow_mut() = Some(LayoutSubscription {
            source,
            cookie,
            _sink: sink,
            pending,
        });
    });

    log("[SamoyedIME] Text layout sink advised");
    Ok(())
}

/// 選択中の候補が表示領域内で占めるY座標を取得する。
///
/// 引数:
/// * `candidate_count`: 候補の総数
/// * `selection`: 選択中の候補インデックス
///
/// 戻り値:
/// * `f32`: 選択中の候補のY座標（ピクセル単位）
fn selection_row_top(candidate_count: usize, selection: usize) -> f32 {
    let visible_count = candidate_count.min(MAX_VISIBLE_CANDIDATES).max(1);

    let start_index = if candidate_count > visible_count {
        selection
            .saturating_sub(visible_count.saturating_sub(1))
            .min(candidate_count - visible_count)
    } else {
        0
    };

    let visible_index = selection.saturating_sub(start_index).min(visible_count - 1);

    (CANDIDATE_VERTICAL_PADDING + visible_index as i32 * CANDIDATE_ROW_HEIGHT) as f32
}

/// 指定された矩形が属するモニターの作業領域を取得する。
///
/// 引数:
/// * `rect`: 取得するモニターの矩形
///
/// 戻り値:
/// * `Option<RECT>`: 取得した作業領域、またはNone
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

/// 候補ウィンドウの位置とサイズを計算する。
///
/// 引数:
/// * `anchor`: アンカーの矩形
/// * `work_area`: 作業領域の矩形
/// * `desired_height`: 欲しい高さ
///
/// 戻り値:
/// * `(i32, i32, i32, i32)`: (left, top, width, height)
fn candidate_window_bounds(
    anchor: RECT,
    work_area: RECT,
    desired_height: i32,
) -> (i32, i32, i32, i32) {
    let work_width = (work_area.right - work_area.left).max(1);
    let work_height = (work_area.bottom - work_area.top).max(1);
    let width = CANDIDATE_WIDTH.min(work_width);
    let height = desired_height.clamp(1, work_height);
    let below = (work_area.bottom - anchor.bottom).max(0);
    let above = (anchor.top - work_area.top).max(0);

    let (top, height) = if below >= height {
        (anchor.bottom, height)
    } else if above >= height {
        (anchor.top - height, height)
    } else if below >= above {
        (anchor.bottom, height.min(below.max(1)))
    } else {
        let height = height.min(above.max(1));
        (anchor.top - height, height)
    };

    let left = anchor.left.clamp(work_area.left, work_area.right - width);
    let top = top.clamp(work_area.top, work_area.bottom - height);

    (left, top, width, height)
}

/// 候補ウィンドウの位置と候補情報を更新し、表示を要求する。
///
/// 引数:
/// * `rect`: Compositionの画面上の矩形
/// * `candidates`: 候補文字列のリスト
/// * `selection`: 選択中の候補インデックス
///
/// 戻り値:
/// * `WinResult<()>`: 表示要求の送信に成功した場合
fn queue_candidate_window_update(
    rect: RECT,
    candidates: &[String],
    selection: usize,
) -> WinResult<()> {
    let task_window = {
        let mut state = state().lock().unwrap();

        let Some(task_window) = state.task_window else {
            log("[SamoyedIME] Candidate window task window is unavailable");
            return Ok(());
        };

        let selection = selection.min(candidates.len().saturating_sub(1));
        let target_y = selection_row_top(candidates.len(), selection);

        let new_anchor = !state.anchor_locked || !state.visible || state.fade_target == 0;
        state.rect = rect;

        if new_anchor {
            state.applied_bounds = None;
            state.anchor_locked = true;
        }

        // 同じ候補一覧の選択変更だけアニメーション
        let same_candidate_list = state.candidates == candidates;

        if state.visible && !new_anchor && same_candidate_list {
            state.selection_target_y = target_y;
            state.selection_animation_active = (state.selection_y - target_y).abs() > 0.5;
        } else {
            state.selection_y = target_y;
            state.selection_target_y = target_y;
            state.selection_animation_active = false;
        }

        state.candidates = candidates.to_vec();
        state.selection = selection;

        task_window
    };

    unsafe {
        PostMessageW(
            Some(HWND(task_window as *mut _)),
            WM_UPDATE_CANDIDATE_WINDOW,
            WPARAM(0),
            LPARAM(0),
        )?;
    }

    Ok(())
}

/// 候補ウィンドウを隠すメッセージを送る。
fn post_hide_candidate_window() {
    let task_window = state().lock().unwrap().task_window;

    if let Some(task_window) = task_window {
        unsafe {
            let _ = PostMessageW(
                Some(HWND(task_window as *mut _)),
                WM_HIDE_CANDIDATE_WINDOW,
                WPARAM(0),
                LPARAM(0),
            );
        }
    }
}

/// 候補ウィンドウを初期化する。
///
/// 戻り値:
/// * `WinResult<()>`: 成功時はOk、失敗時はErr
pub fn initialize() -> WinResult<()> {
    let mut state = state().lock().unwrap();

    if let (Some(task), Some(candidate)) = (state.task_window, state.candidate_window) {
        if unsafe { IsWindow(Some(HWND(task as *mut _))).as_bool() }
            && unsafe { IsWindow(Some(HWND(candidate as *mut _))).as_bool() }
        {
            return Ok(());
        }

        state.task_window = None;
        state.candidate_window = None;
    }

    unsafe {
        let task_window = CreateWindowExW(
            Default::default(),
            w!("STATIC"),
            w!(""),
            Default::default(),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            None,
            None,
        )?;

        SetWindowLongPtrW(
            task_window,
            GWLP_WNDPROC,
            task_window_proc as *const () as isize,
        );

        let candidate_window = match CreateWindowExW(
            WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TOPMOST | WS_EX_LAYERED,
            w!("STATIC"),
            w!("Samoyed IME candidates"),
            WS_POPUP,
            0,
            0,
            CANDIDATE_WIDTH,
            CANDIDATE_ROW_HEIGHT,
            None,
            None,
            None,
            None,
        ) {
            Ok(window) => window,
            Err(error) => {
                let _ = DestroyWindow(task_window);
                return Err(error);
            }
        };

        // DWMに候補ウィンドウの角丸を指定
        let corner_preference = DWMWCP_ROUNDSMALL;

        match {
            DwmSetWindowAttribute(
                candidate_window,
                DWMWA_WINDOW_CORNER_PREFERENCE,
                &corner_preference as *const _ as *const c_void,
                std::mem::size_of_val(&corner_preference) as u32,
            )
        } {
            Ok(()) => {
                log("[SamoyedIME] Rounded window corners enabled");
            }
            Err(error) => {
                log(&format!(
                    "[SamoyedIME] Rounded window corners unavailable: {:?}",
                    error
                ));
            }
        }

        SetWindowLongPtrW(
            candidate_window,
            GWLP_WNDPROC,
            candidate_window_proc as *const () as isize,
        );

        state.task_window = Some(task_window.0 as isize);
        state.candidate_window = Some(candidate_window.0 as isize);
    }

    Ok(())
}

/// 候補ウィンドウを表示する。
///
/// 引数:
/// * `context`: ITfContextオブジェクト
/// * `edit_cookie`: 現在の編集クッキー
/// * `client_id`: TSFクライアントID
/// * `composition`: 表示対象のComposition
/// * `candidates`: 候補文字列のリスト
/// * `selection`: 選択中の候補インデックス
///
/// 戻り値:
/// * `WinResult<()>`: 表示要求に成功した場合
pub fn show(
    context: &ITfContext,
    edit_cookie: u32,
    client_id: Option<u32>,
    composition: &ITfComposition,
    candidates: &[String],
    selection: usize,
) -> WinResult<()> {
    log("[SamoyedIME] CandidateWindow::show begin");

    match composition_rect(context, edit_cookie, composition) {
        Ok(rect) if rect.right > rect.left && rect.bottom > rect.top => {
            log(&format!(
                "[SamoyedIME] composition_rect succeeded: left={}, top={}, right={}, bottom={}",
                rect.left, rect.top, rect.right, rect.bottom
            ));

            // 直接取得できた場合、古い再試行要求を解除
            cancel_layout_subscription();

            queue_candidate_window_update(rect, candidates, selection)
        }
        Ok(_) => {
            log("[SamoyedIME] composition_rect returned an empty rectangle");

            defer_candidate_window_until_layout(
                context,
                client_id,
                composition,
                candidates,
                selection,
            )
        }
        Err(error) if error.code() == TF_E_NOLAYOUT => {
            log("[SamoyedIME] TF_E_NOLAYOUT; waiting for layout change");

            defer_candidate_window_until_layout(
                context,
                client_id,
                composition,
                candidates,
                selection,
            )
        }
        Err(error) => Err(error),
    }
}

/// レイアウト更新後に候補を表示するよう登録する。
///
/// 引数:
/// * `context`: ITfContextオブジェクト
/// * `client_id`: TSFクライアントID
/// * `composition`: 表示対象のComposition
/// * `candidates`: 候補文字列のリスト
/// * `selection`: 選択中の候補インデックス
///
/// 戻り値:
/// * `WinResult<()>`: 登録に成功した場合
fn defer_candidate_window_until_layout(
    context: &ITfContext,
    client_id: Option<u32>,
    composition: &ITfComposition,
    candidates: &[String],
    selection: usize,
) -> WinResult<()> {
    let Some(client_id) = client_id else {
        log("[SamoyedIME] Cannot retry layout: client ID is unavailable");
        return Ok(());
    };

    defer_until_layout(context, client_id, composition, candidates, selection)
}

/// 候補ウィンドウを非表示にする。
pub fn hide() {
    cancel_layout_subscription();

    // 次の候補表示では新しい位置を取得
    state().lock().unwrap().anchor_locked = false;

    post_hide_candidate_window();
}

/// 候補ウィンドウを終了する。
pub fn shutdown() {
    // Deactivate時にContextとSinkの参照を残さない
    cancel_layout_subscription();

    let mut state = state().lock().unwrap();

    if let Some(candidate_window) = state.candidate_window {
        let hwnd = HWND(candidate_window as *mut _);

        unsafe {
            let _ = KillTimer(Some(hwnd), FADE_TIMER_ID);
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }

    state.visible = false;
    state.fade_alpha = 0;
    state.fade_target = 0;
    state.animation_timer_active = false;
    state.selection_animation_active = false;
    state.selection_y = state.selection_target_y;
    state.anchor_locked = false;
    state.applied_bounds = None;
}

/// 候補ウィンドウのタスクウィンドウのメッセージプロシージャ
///
/// 引数:
/// * `hwnd`: ウィンドウハンドル
/// * `message`: メッセージID
/// * `wparam`: WPARAM
/// * `lparam`: LPARAM
///
/// 戻り値:
/// * `LRESULT`: メッセージ処理結果
#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn task_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_UPDATE_CANDIDATE_WINDOW => {
            log("[SamoyedIME] Candidate update message begin");
            refresh_candidate_window(true);
            log("[SamoyedIME] Candidate update message end");
            LRESULT(0)
        }
        WM_HIDE_CANDIDATE_WINDOW => {
            refresh_candidate_window(false);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

/// 候補ウィンドウのメッセージプロシージャ
///
/// 引数:
/// * `hwnd`: ウィンドウハンドル
/// * `message`: メッセージID
/// * `wparam`: WPARAM
/// * `lparam`: LPARAM
///
/// 戻り値:
/// * `LRESULT`: メッセージ処理結果
#[allow(unsafe_op_in_unsafe_fn)]
unsafe extern "system" fn candidate_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    match message {
        WM_TIMER if wparam.0 == FADE_TIMER_ID => {
            advance_candidate_window_animations(hwnd);
            LRESULT(0)
        }

        WM_PAINT => {
            let mut paint = Default::default();
            let hdc = BeginPaint(hwnd, &mut paint);

            let mut client = RECT::default();
            let _ = GetClientRect(hwnd, &mut client);

            let width = client.right - client.left;
            let height = client.bottom - client.top;

            if width > 0 && height > 0 {
                // メモリDCを作成する。
                let memory_dc = CreateCompatibleDC(Some(hdc));

                if !memory_dc.0.is_null() {
                    let bitmap = CreateCompatibleBitmap(hdc, width, height);

                    if !bitmap.0.is_null() {
                        // ビットマップをメモリDCに選択
                        let previous_bitmap = SelectObject(memory_dc, HGDIOBJ(bitmap.0));

                        // メモリDCに全体を描画
                        paint_candidates(memory_dc, hwnd);

                        // 完成した画像を画面に一度だけ転送
                        let _ = BitBlt(hdc, 0, 0, width, height, Some(memory_dc), 0, 0, SRCCOPY);

                        // GDIオブジェクトを元に戻して解放
                        let _ = SelectObject(memory_dc, previous_bitmap);
                        let _ = DeleteObject(HGDIOBJ(bitmap.0));
                    } else {
                        // メモリビットマップ作成に失敗した場合のフォールバック
                        paint_candidates(hdc, hwnd);
                    }

                    let _ = DeleteDC(memory_dc);
                } else {
                    // メモリDC作成に失敗した場合のフォールバック
                    paint_candidates(hdc, hwnd);
                }
            }

            let _ = EndPaint(hwnd, &paint);
            LRESULT(0)
        }

        WM_ERASEBKGND => LRESULT(1),

        WM_NCDESTROY => DefWindowProcW(hwnd, message, wparam, lparam),

        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

/// 候補ウィンドウを更新する。
///
/// 引数:
/// * `show`: trueならフェードインして表示、falseならフェードアウトして非表示
fn refresh_candidate_window(show: bool) {
    let (handle, rect, alpha, start_timer, should_show_window, height) = {
        let mut state = state().lock().unwrap();

        let Some(handle) = state.candidate_window else {
            return;
        };

        // 更新前の表示状態を保存
        let was_visible = state.visible;

        if show {
            // 新しく表示するときだけ透明度を初期化
            if !was_visible {
                state.fade_alpha = 0;
                state.visible = true;
            }

            state.fade_target = 255;
        } else {
            if !was_visible {
                return;
            }

            state.fade_target = 0;
        }

        let visible_count = state.candidates.len().min(MAX_VISIBLE_CANDIDATES).max(1);

        let height = (visible_count as i32 * CANDIDATE_ROW_HEIGHT + CANDIDATE_VERTICAL_PADDING * 2)
            .clamp(
                CANDIDATE_ROW_HEIGHT + CANDIDATE_VERTICAL_PADDING * 2,
                MAX_CANDIDATE_HEIGHT,
            );

        let needs_animation =
            state.fade_alpha != state.fade_target || state.selection_animation_active;

        let start_timer = needs_animation && !state.animation_timer_active;

        if start_timer {
            state.animation_timer_active = true;
        }

        (
            handle,
            state.rect,
            state.fade_alpha,
            start_timer,
            show && !was_visible,
            height,
        )
    };

    let bounds = if show {
        match monitor_work_area(&rect) {
            Some(work_area) => candidate_window_bounds(rect, work_area, height),
            None => {
                log("[SamoyedIME] Could not get monitor work area; using the composition position");
                (rect.left, rect.bottom, CANDIDATE_WIDTH, height)
            }
        }
    } else {
        (rect.left, rect.bottom, CANDIDATE_WIDTH, height)
    };

    // 位置が2px以上変化した場合、またはサイズが変わった場合だけ移動
    let should_position = show
        && state().lock().unwrap().applied_bounds.is_none_or(|old| {
            (old.0 - bounds.0).abs() >= 2
                || (old.1 - bounds.1).abs() >= 2
                || old.2 != bounds.2
                || old.3 != bounds.3
        });

    let hwnd = HWND(handle as *mut _);

    unsafe {
        if show {
            // 初回表示時だけ透明度を初期化
            if should_show_window {
                if let Err(error) = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA)
                {
                    log(&format!(
                        "[SamoyedIME] Initial window alpha failed: {:?}",
                        error
                    ));
                }
            }

            // 実際に位置やサイズが変化した場合のみ配置を更新
            if should_position {
                match SetWindowPos(
                    hwnd,
                    Some(HWND_TOPMOST),
                    bounds.0,
                    bounds.1,
                    bounds.2,
                    bounds.3,
                    SWP_NOACTIVATE,
                ) {
                    Ok(()) => {
                        let mut state = state().lock().unwrap();
                        state.applied_bounds = Some(bounds);
                    }
                    Err(error) => {
                        log(&format!(
                            "[SamoyedIME] Candidate window positioning failed: {:?}",
                            error
                        ));
                    }
                }
            }

            // 既に表示中ならShowWindowを繰り返さない
            if should_show_window {
                let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
            }

            // 候補文字列と選択位置を再描画
            let _ = InvalidateRect(Some(hwnd), None, false);
        }

        // フェード・選択ハイライトのタイマーを開始
        if start_timer {
            let timer = SetTimer(Some(hwnd), FADE_TIMER_ID, FADE_TIMER_INTERVAL_MS, None);

            if timer == 0 {
                log("[SamoyedIME] Animation timer creation failed");
                finish_candidate_window_fade(hwnd);
            }
        }
    }
}

/// タイマーが使えない場合、アニメーションを即座に完了させる。
///
/// 引数:
/// * `hwnd`: 候補ウィンドウのハンドル
fn finish_candidate_window_fade(hwnd: HWND) {
    let (alpha, should_hide) = {
        let mut state = state().lock().unwrap();

        let alpha = state.fade_target;
        let should_hide = alpha == 0;

        state.fade_alpha = alpha;
        state.animation_timer_active = false;

        if should_hide {
            state.visible = false;
            state.anchor_locked = false;
            state.applied_bounds = None;
        }

        (alpha, should_hide)
    };

    unsafe {
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA);

        if should_hide {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// フェードと選択ハイライトのアニメーションを更新する。
///
/// 引数:
/// * `hwnd`: 候補ウィンドウのハンドル
fn advance_candidate_window_animations(hwnd: HWND) {
    let (alpha, alpha_changed, selection_changed, finished, should_hide) = {
        let mut state = state().lock().unwrap();

        let old_alpha = state.fade_alpha;

        let target_alpha = state.fade_target;

        state.fade_alpha = if state.fade_alpha < target_alpha {
            state.fade_alpha.saturating_add(FADE_STEP).min(target_alpha)
        } else {
            state.fade_alpha.saturating_sub(FADE_STEP).max(target_alpha)
        };

        let alpha_changed = old_alpha != state.fade_alpha;

        let old_y = state.selection_y;

        if state.selection_animation_active {
            let difference = state.selection_target_y - state.selection_y;

            if difference.abs() < 0.8 {
                state.selection_y = state.selection_target_y;
                state.selection_animation_active = false;
            } else {
                state.selection_y += difference * 0.35;
            }
        }

        let selection_changed = (old_y - state.selection_y).abs() > 0.1;

        let fade_finished = state.fade_alpha == target_alpha;
        let should_hide = fade_finished && target_alpha == 0;

        if should_hide {
            state.visible = false;
            state.anchor_locked = false;
            state.applied_bounds = None;
            state.selection_animation_active = false;
            state.selection_y = state.selection_target_y;
        }

        let finished = fade_finished && !state.selection_animation_active;

        if finished {
            state.animation_timer_active = false;
        }

        (
            state.fade_alpha,
            alpha_changed,
            selection_changed,
            finished,
            should_hide,
        )
    };

    unsafe {
        if alpha_changed {
            if let Err(error) = SetLayeredWindowAttributes(hwnd, COLORREF(0), alpha, LWA_ALPHA) {
                log(&format!(
                    "[SamoyedIME] Candidate window alpha update failed: {:?}",
                    error
                ));
            }
        }

        if selection_changed {
            let _ = InvalidateRect(Some(hwnd), None, false);
        }

        if finished {
            let _ = KillTimer(Some(hwnd), FADE_TIMER_ID);
        }

        if should_hide {
            let _ = ShowWindow(hwnd, SW_HIDE);
        }
    }
}

/// RGBの各成分からCOLORREFを生成する。
///
/// 引数:
/// * `r`: 赤成分
/// * `g`: 緑成分
/// * `b`: 青成分
///
/// 戻り値:
/// * `COLORREF`: RGB色
const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF((r as u32) | ((g as u32) << 8) | ((b as u32) << 16))
}

/// テキストを指定した矩形内に描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `value`: 描画する文字列
/// * `rect`: 描画先の矩形
/// * `flags`: DrawTextWの描画フラグ
fn draw_text_line(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    value: &str,
    rect: &mut RECT,
    flags: u32,
) {
    let mut wide: Vec<u16> = value.encode_utf16().collect();

    unsafe {
        let _ = DrawTextW(hdc, &mut wide, rect, DRAW_TEXT_FORMAT(flags));
    }
}

/// 角丸の矩形を描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 描画先の矩形
/// * `color`: 塗りつぶし色
/// * `radius`: 角丸の大きさ
fn fill_rounded_rect(
    hdc: windows::Win32::Graphics::Gdi::HDC,
    rect: &RECT,
    color: COLORREF,
    radius: i32,
) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let pen = CreatePen(PS_SOLID, 1, color);

        let old_brush = SelectObject(hdc, HGDIOBJ(brush.0));
        let old_pen = SelectObject(hdc, HGDIOBJ(pen.0));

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

        let _ = DeleteObject(HGDIOBJ(brush.0));
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

/// 候補ウィンドウを描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `hwnd`: ウィンドウハンドル
#[allow(unsafe_op_in_unsafe_fn)]
unsafe fn paint_candidates(hdc: windows::Win32::Graphics::Gdi::HDC, hwnd: HWND) {
    let mut client = RECT::default();
    let _ = GetClientRect(hwnd, &mut client);

    // 描画中にMutexを保持しないよう、必要な状態をコピー
    let (candidates, selection, selection_y) = {
        let state = state().lock().unwrap();
        (state.candidates.clone(), state.selection, state.selection_y)
    };

    // 背景と選択行の色を抑えめに
    let background_color = rgb(25, 27, 32);
    let selected_color = rgb(43, 49, 62);
    let accent_color = rgb(112, 145, 226);
    let border_color = rgb(48, 52, 61);
    let text_color = rgb(239, 241, 246);
    let muted_color = rgb(132, 140, 154);
    let selected_number_color = rgb(174, 193, 245);

    // 背景を塗りつぶす
    let background = CreateSolidBrush(background_color);
    let _ = FillRect(hdc, &client, background);
    let _ = DeleteObject(HGDIOBJ(background.0));

    // ウィンドウの輪郭を細く描き、背景との境界を控えめにする
    let border = CreateSolidBrush(border_color);
    let _ = windows::Win32::Graphics::Gdi::FrameRect(hdc, &client, border);
    let _ = DeleteObject(HGDIOBJ(border.0));

    // 候補文字列用と番号用のフォントを作成
    // フォント高さを16px程度に抑え、候補ウィンドウをコンパクトにする
    let font = CreateFontW(
        -16,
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
        0,
        w!("Segoe UI"),
    );
    let number_font = CreateFontW(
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
        0,
        w!("Segoe UI"),
    );

    let old_font = SelectObject(hdc, HGDIOBJ(font.0));
    let _ = SetBkMode(hdc, TRANSPARENT);

    // 表示領域に合わせて候補数を制限
    // 選択中の候補が表示範囲外にならないよう開始位置を調整
    let visible_rows =
        ((client.bottom - CANDIDATE_VERTICAL_PADDING * 2) / CANDIDATE_ROW_HEIGHT).max(1) as usize;
    let visible_count = candidates
        .len()
        .min(visible_rows)
        .min(MAX_VISIBLE_CANDIDATES);
    let start_index = if candidates.len() > visible_count && visible_count > 0 {
        selection
            .saturating_sub(visible_count.saturating_sub(1))
            .min(candidates.len() - visible_count)
    } else {
        0
    };

    // 現在位置に選択ハイライトを描画する。
    let row_top = selection_y.round() as i32;

    let row_rect = RECT {
        left: 5,
        top: row_top,
        right: client.right - 5,
        bottom: row_top + CANDIDATE_ROW_HEIGHT - 2,
    };

    fill_rounded_rect(hdc, &row_rect, selected_color, 9);

    // 左側のアクセントライン
    let accent_rect = RECT {
        left: row_rect.left + 1,
        top: row_rect.top + 7,
        right: row_rect.left + 3,
        bottom: row_rect.bottom - 7,
    };

    let accent_brush = CreateSolidBrush(accent_color);
    let _ = FillRect(hdc, &accent_rect, accent_brush);
    let _ = DeleteObject(HGDIOBJ(accent_brush.0));

    for (visible_index, (index, candidate)) in candidates
        .iter()
        .enumerate()
        .skip(start_index)
        .take(visible_count)
        .enumerate()
    {
        let top = CANDIDATE_VERTICAL_PADDING + visible_index as i32 * CANDIDATE_ROW_HEIGHT;
        let selected = index == selection;

        // 番号はバッジにせず、左側に小さく控えめに配置
        let mut number_rect = RECT {
            left: 12,
            top: top + 1,
            right: 29,
            bottom: top + CANDIDATE_ROW_HEIGHT - 1,
        };
        let _ = SelectObject(hdc, HGDIOBJ(number_font.0));
        let _ = SetTextColor(
            hdc,
            if selected {
                selected_number_color
            } else {
                muted_color
            },
        );
        draw_text_line(
            hdc,
            &(index + 1).to_string(),
            &mut number_rect,
            0x20 | 0x04 | 0x01,
        );

        // 候補文字列は番号と間隔を空ける
        let mut candidate_rect = RECT {
            left: 38,
            top: top + 1,
            right: client.right - 14,
            bottom: top + CANDIDATE_ROW_HEIGHT - 1,
        };
        let _ = SelectObject(hdc, HGDIOBJ(font.0));
        let _ = SetTextColor(hdc, text_color);
        draw_text_line(hdc, candidate, &mut candidate_rect, 0x20 | 0x04 | 0x8000);
    }

    // 描画後に元のフォントを復元して、作成したフォントを解放
    let _ = SelectObject(hdc, old_font);
    let _ = DeleteObject(HGDIOBJ(font.0));
    let _ = DeleteObject(HGDIOBJ(number_font.0));
}

/// 候補ウィンドウの位置を取得する。
///
/// 引数:
/// * `context`: ITfContextオブジェクト
/// * `edit_cookie`: 編集クッキー
/// * `composition`: ITfCompositionオブジェクト
///
/// 戻り値:
/// * `WinResult<RECT>`: 候補ウィンドウの位置とサイズ
fn composition_rect(
    context: &ITfContext,
    edit_cookie: u32,
    composition: &ITfComposition,
) -> WinResult<RECT> {
    let view = unsafe { context.GetActiveView()? };
    let range = unsafe { composition.GetRange()? };
    let mut rect = RECT::default();
    let mut clipped = BOOL(0);

    unsafe {
        view.GetTextExt(edit_cookie, &range, &mut rect, &mut clipped)?;
    }

    Ok(rect)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn candidate_window_flips_above_when_below_does_not_fit() {
        let anchor = RECT {
            left: 100,
            top: 1000,
            right: 200,
            bottom: 1020,
        };
        let work_area = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };

        assert_eq!(
            candidate_window_bounds(anchor, work_area, 270),
            (100, 730, 300, 270)
        );
    }

    #[test]
    fn candidate_window_stays_below_when_it_fits() {
        let anchor = RECT {
            left: 100,
            top: 100,
            right: 200,
            bottom: 120,
        };
        let work_area = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 1080,
        };

        assert_eq!(
            candidate_window_bounds(anchor, work_area, 270),
            (100, 120, 300, 270)
        );
    }

    #[test]
    fn candidate_window_clamps_to_work_area_when_neither_side_fits() {
        let anchor = RECT {
            left: 1800,
            top: 140,
            right: 1900,
            bottom: 160,
        };
        let work_area = RECT {
            left: 0,
            top: 0,
            right: 1920,
            bottom: 300,
        };

        assert_eq!(
            candidate_window_bounds(anchor, work_area, 270),
            (1620, 160, 300, 140)
        );
    }
}
