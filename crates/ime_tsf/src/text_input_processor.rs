use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

use ime_core::{ImeSettings, ImeState, InputMode, InputStyle};
use windows::Win32::Foundation::{E_FAIL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::TextServices::{
    GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION, GUID_COMPARTMENT_KEYBOARD_OPENCLOSE,
    IEnumTfDisplayAttributeInfo, ITfCandidateListUIElement, ITfCompartmentMgr, ITfComposition,
    ITfContext, ITfDisplayAttributeInfo, ITfDisplayAttributeProvider,
    ITfDisplayAttributeProvider_Impl, ITfEditSession, ITfKeyEventSink, ITfKeystrokeMgr,
    ITfLangBarItem, ITfLangBarItemMgr, ITfLangBarItemSink, ITfTextInputProcessor,
    ITfTextInputProcessor_Impl, ITfThreadMgr, TF_CONVERSIONMODE_ALPHANUMERIC,
    TF_CONVERSIONMODE_FULLSHAPE, TF_CONVERSIONMODE_KATAKANA, TF_CONVERSIONMODE_NATIVE,
    TF_CONVERSIONMODE_ROMAN, TF_ES_ASYNCDONTCARE, TF_ES_READWRITE,
};
use windows::Win32::UI::WindowsAndMessaging::{
    CS_HREDRAW, CS_VREDRAW, CreateWindowExW, DefWindowProcW, DestroyWindow, GWLP_USERDATA,
    GetWindowLongPtrW, RegisterClassW, SetWindowLongPtrW, WINDOW_EX_STYLE, WINDOW_STYLE,
    WM_SETTINGCHANGE, WNDCLASSW,
};
use windows::core::{GUID, Interface, PCWSTR, Ref, Result as WinResult, implement};

use crate::LIVE_OBJECT_COUNT;
use crate::candidate_ui::CandidateUiState;
use crate::candidate_window;
use crate::display_attribute::{DisplayAttributeProvider, EnumDisplayAttributeInfo};
use crate::edit_session::{EditAction, SamoyedIMEEditSession};
use crate::key_event_sink::KeyEventSink;
use crate::lang_bar::SamoyedLangBarItem;
use crate::logging::log;
use crate::mode_indicator;

static DICTIONARY_PRELOAD_STARTED: AtomicBool = AtomicBool::new(false);

struct BackgroundModuleReference;

impl Drop for BackgroundModuleReference {
    /// BackgroundModuleReferenceのDrop実装。
    fn drop(&mut self) {
        LIVE_OBJECT_COUNT.fetch_sub(1, SeqCst);
    }
}

/// 辞書を非同期でプリロードする。
fn preload_dictionary_async() {
    if DICTIONARY_PRELOAD_STARTED.swap(true, SeqCst) {
        return;
    }

    LIVE_OBJECT_COUNT.fetch_add(1, SeqCst);

    if let Err(error) = std::thread::Builder::new()
        .name("SamoyedIME dictionary preload".to_string())
        .spawn(|| {
            let _module_reference = BackgroundModuleReference;
            ime_core::preload_dictionary();
        })
    {
        LIVE_OBJECT_COUNT.fetch_sub(1, SeqCst);
        DICTIONARY_PRELOAD_STARTED.store(false, SeqCst);
        log(&format!(
            "[SamoyedIME] Dictionary preload thread could not start: {:?}",
            error
        ));
    }
}

/// TSF Text Service本体
#[implement(ITfTextInputProcessor, ITfDisplayAttributeProvider)]
pub struct TextService {
    state: Arc<Mutex<SharedState>>, // TextServiceが共有する状態
    lang_bar_item: Mutex<Option<ITfLangBarItem>>, // LangBarItemへのポインタ
    settings_window: Mutex<Option<HWND>>, // 設定変更通知受信用のメッセージオンリーウィンドウ
}

impl TextService {
    /// コンストラクタ
    pub fn new() -> Self {
        LIVE_OBJECT_COUNT.fetch_add(1, SeqCst);

        log("[SamoyedIME] TextService::Create");

        let settings = ImeSettings::load_or_default();
        let mut ime_state = ImeState::new();
        ime_state.set_input_style(settings.input_style);

        Self {
            state: Arc::new(Mutex::new(SharedState {
                client_id: None,
                thread_mgr: None,
                keystroke_mgr: None,
                ime_state,
                settings,
                composition: None,
                eaten_keys: HashSet::new(),
                is_open: true,
                lang_bar_item_sinks: Vec::new(),
                next_lang_bar_sink_cookie: 1,
                candidate_ui: None,
                candidate_ui_state: None,
                candidate_ui_id: None,
            })),
            lang_bar_item: Mutex::new(None),
            settings_window: Mutex::new(None),
        }
    }
}

impl Drop for TextService {
    /// TextServiceのDrop実装
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_UNEXPECTED)`: 失敗した場合
    fn drop(&mut self) {
        LIVE_OBJECT_COUNT.fetch_sub(1, SeqCst);

        log("[SamoyedIME] TextService::Drop");
    }
}

impl ITfTextInputProcessor_Impl for TextService_Impl {
    /// Text Serviceを有効化する。
    ///
    /// 引数:
    /// * `ptim`: Thread Manager*
    /// * `tid`: Thread ID*
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_INVALIDARG)`: 引数が無効な場合
    /// * `Err(E_UNEXPECTED)`: 予期しないエラーが発生した場合
    fn Activate(&self, ptim: Ref<'_, ITfThreadMgr>, tid: u32) -> WinResult<()> {
        log("[SamoyedIME] TextService::Activate");

        // Thread Managerの取得
        let thread_mgr = ptim.ok()?;

        // ITfThreadMgrからITfKeystrokeMgrを取得
        let keystroke_mgr: ITfKeystrokeMgr = thread_mgr.cast()?;

        preload_dictionary_async();

        // 設定変更通知受信用のメッセージオンリーウィンドウを作成
        SharedState::create_settings_window(&self.state, &self.settings_window)?;

        // TextServiceの状態を更新
        {
            let mut state = self.state.lock().unwrap();

            state.client_id = Some(tid);
            state.thread_mgr = Some(thread_mgr.clone());
            state.keystroke_mgr = Some(keystroke_mgr.clone());
            state.ime_state.clear();
            state.settings = ImeSettings::load_or_default();
            let input_style = state.settings.input_style;
            state.ime_state.set_input_style(input_style);
            state.composition = None;
            state.eaten_keys.clear();
        }

        // 初期状態をコンパートメントに反映する(デフォルトはON)
        SharedState::set_keyboard_open(&self.state, true)?;

        // KeyEventSinkを生成
        let sink: ITfKeyEventSink = KeyEventSink::new(self.state.clone()).into();

        // KeyEventSinkをTSFへ登録
        unsafe {
            keystroke_mgr.AdviseKeyEventSink(tid, &sink, true)?;
        }

        // LangBarItemを登録する
        let samoyed_lang_bar = SamoyedLangBarItem::new(self.state.clone());
        let lang_bar_item_unk: ITfLangBarItem = samoyed_lang_bar.into();

        if let Ok(lang_bar_item_mgr) = thread_mgr.cast::<ITfLangBarItemMgr>() {
            unsafe {
                if let Err(e) = lang_bar_item_mgr.AddItem(&lang_bar_item_unk) {
                    log(&format!("[SamoyedIME] AddItem failed: {:?}", e));
                } else {
                    *self.lang_bar_item.lock().unwrap() = Some(lang_bar_item_unk);
                    log("[SamoyedIME] SamoyedLangBarItem registered successfully");
                }
            }
        }

        log("[SamoyedIME] KeyEventSink::Advised");

        if let Err(error) = candidate_window::initialize() {
            log(&format!(
                "[SamoyedIME] Candidate window initialization failed: {:?}",
                error
            ));
        }
        Ok(())
    }

    /// Text Serviceを無効化する。
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_UNEXPECTED)`: 失敗した場合
    fn Deactivate(&self) -> WinResult<()> {
        log("[SamoyedIME] TextService::Deactivate");
        candidate_window::shutdown();
        mode_indicator::shutdown();

        // 設定変更通知受信用ウィンドウを破棄
        SharedState::destroy_settings_window(&self.settings_window);

        // LangBarItemをTSFから削除
        let thread_mgr = {
            let state = self.state.lock().unwrap();
            state.thread_mgr.clone()
        };

        if let Some(lang_bar_item) = self.lang_bar_item.lock().unwrap().take() {
            if let Some(thread_mgr) = &thread_mgr {
                if let Ok(lang_bar_item_mgr) = thread_mgr.cast::<ITfLangBarItemMgr>() {
                    let _ = unsafe { lang_bar_item_mgr.RemoveItem(&lang_bar_item) };
                }
            }
        }

        // 状態をクリア
        let (client_id, keystroke_mgr) = {
            let mut state = self.state.lock().unwrap();

            let client_id = state.client_id.take();
            let keystroke_mgr = state.keystroke_mgr.take();

            state.thread_mgr = None;
            state.ime_state.clear();
            state.composition = None;
            state.eaten_keys.clear();

            (client_id, keystroke_mgr)
        };

        // KeyEventSinkの登録を解除
        if let (Some(client_id), Some(keystroke_mgr)) = (client_id, keystroke_mgr) {
            unsafe {
                keystroke_mgr.UnadviseKeyEventSink(client_id)?;
            }

            log("[SamoyedIME] KeyEventSink::Unadvised");
        }

        Ok(())
    }
}

impl ITfDisplayAttributeProvider_Impl for TextService_Impl {
    /// EnumDisplayAttributeInfoを取得する。
    ///
    /// 戻り値:
    /// * `Ok(IEnumTfDisplayAttributeInfo)`: EnumDisplayAttributeInfo
    /// * `Err(E_FAIL)`: 失敗した場合
    fn EnumDisplayAttributeInfo(&self) -> WinResult<IEnumTfDisplayAttributeInfo> {
        Ok(EnumDisplayAttributeInfo::new().into())
    }

    /// DisplayAttributeInfoを取得する。
    ///
    /// 引数:
    /// * `guid`: GUID
    ///
    /// 戻り値:
    /// * `Ok(ITfDisplayAttributeInfo)`: DisplayAttribute
    /// * `Err(E_FAIL)`: 失敗した場合
    fn GetDisplayAttributeInfo(&self, guid: *const GUID) -> WinResult<ITfDisplayAttributeInfo> {
        DisplayAttributeProvider::get_info(guid)
    }
}

/// TextServiceが共有する状態
pub struct SharedState {
    pub client_id: Option<u32>, // TSFシステムが管理するクライアントID
    pub thread_mgr: Option<ITfThreadMgr>, // TSF Thread Manager
    pub keystroke_mgr: Option<ITfKeystrokeMgr>, // KeystrokeMgrへのポインタ
    pub ime_state: ImeState,    // IMEの状態
    pub settings: ImeSettings,  // IMEの設定
    pub composition: Option<ITfComposition>, // 変換中のコンポジション
    pub eaten_keys: HashSet<u16>, // 入力済みのキー
    pub is_open: bool,          // キーボードが開いているかどうか
    pub lang_bar_item_sinks: Vec<(u32, ITfLangBarItemSink)>, // LangBarItemのSink一覧
    pub next_lang_bar_sink_cookie: u32, // 次のSink Cookie
    pub candidate_ui: Option<ITfCandidateListUIElement>, // 候補一覧UI
    pub candidate_ui_state: Option<Arc<Mutex<CandidateUiState>>>, // 候補一覧データ
    pub candidate_ui_id: Option<u32>, // TSF UI element ID
}

impl SharedState {
    /// TSFのキーボード開閉状態を設定し、ローカル状態も同時に更新する。
    ///
    /// 引数:
    /// * `state`: TextServiceの共有状態
    /// * `is_open`: 新しいキーボード開閉状態
    ///
    /// 戻り値:
    /// * `Ok(())`: 成功した場合
    /// * `Err(E_FAIL)`: Client IDまたはThread Managerが未設定の場合
    pub(crate) fn set_keyboard_open(state: &Arc<Mutex<Self>>, is_open: bool) -> WinResult<()> {
        let (thread_mgr, client_id) = {
            let state = state.lock().unwrap();

            let Some(thread_mgr) = state.thread_mgr.clone() else {
                return Err(E_FAIL.into());
            };

            let Some(client_id) = state.client_id else {
                return Err(E_FAIL.into());
            };

            (thread_mgr, client_id)
        };

        let compartment_mgr: ITfCompartmentMgr = thread_mgr.cast()?;

        let compartment =
            unsafe { compartment_mgr.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_OPENCLOSE)? };

        let value = VARIANT::from(if is_open { 1i32 } else { 0i32 });

        unsafe {
            compartment.SetValue(client_id, &value)?;
        }

        // TSF側の更新が成功したときだけローカル状態を合わせる
        {
            let mut state = state.lock().unwrap();
            state.is_open = is_open;
        }

        Self::sync_input_mode_compartment(state);

        Ok(())
    }

    /// 現在の入力モードをTSFの入力モードコンパートメントへ反映する。
    ///
    /// 引数:
    /// * `state`: TextServiceの共有状態
    pub(crate) fn sync_input_mode_compartment(state: &Arc<Mutex<Self>>) {
        let (thread_mgr, client_id, mode, is_open, roman_flag) = {
            let state = state.lock().unwrap();
            let (Some(thread_mgr), Some(client_id)) = (state.thread_mgr.clone(), state.client_id)
            else {
                return;
            };
            let roman_flag = if state.ime_state.get_input_style() == InputStyle::Romaji {
                TF_CONVERSIONMODE_ROMAN as i32
            } else {
                0
            };
            (
                thread_mgr,
                client_id,
                state.ime_state.get_input_mode(),
                state.is_open,
                roman_flag,
            )
        };

        let conversion_mode: i32 = if !is_open {
            TF_CONVERSIONMODE_ALPHANUMERIC as i32
        } else {
            match mode {
                InputMode::Hiragana => {
                    (TF_CONVERSIONMODE_NATIVE | TF_CONVERSIONMODE_FULLSHAPE) as i32 | roman_flag
                }
                InputMode::FullWidthKatakana => {
                    (TF_CONVERSIONMODE_NATIVE
                        | TF_CONVERSIONMODE_KATAKANA
                        | TF_CONVERSIONMODE_FULLSHAPE) as i32
                        | roman_flag
                }
                InputMode::HalfWidthKatakana => {
                    (TF_CONVERSIONMODE_NATIVE | TF_CONVERSIONMODE_KATAKANA) as i32 | roman_flag
                }
                InputMode::FullWidthAlphanumeric => {
                    (TF_CONVERSIONMODE_FULLSHAPE | TF_CONVERSIONMODE_ROMAN) as i32
                }
                InputMode::HalfWidthAlphanumeric => {
                    (TF_CONVERSIONMODE_ALPHANUMERIC | TF_CONVERSIONMODE_ROMAN) as i32
                }
            }
        };

        let Ok(compartment_mgr) = thread_mgr.cast::<ITfCompartmentMgr>() else {
            return;
        };
        let Ok(compartment) = (unsafe {
            compartment_mgr.GetCompartment(&GUID_COMPARTMENT_KEYBOARD_INPUTMODE_CONVERSION)
        }) else {
            return;
        };
        let value = VARIANT::from(conversion_mode);
        if let Err(e) = unsafe { compartment.SetValue(client_id, &value) } {
            log(&format!(
                "[SamoyedIME] SetValue INPUTMODE_CONVERSION failed: {:?}",
                e
            ));
        }
    }

    /// EditSessionを要求する。
    ///
    /// 引数:
    /// * `state`: TextServiceの共有状態
    /// * `context`: Context
    /// * `action`: EditSessionで実行する操作
    ///
    /// 戻り値:
    /// * `Ok(())`: EditSessionの要求に成功した場合
    /// * `Err(E_FAIL)`: Client IDが設定されていない場合
    pub(crate) fn request_edit_session(
        state: Arc<Mutex<Self>>,
        context: &ITfContext,
        action: EditAction,
    ) -> WinResult<()> {
        let client_id = {
            let state = state.lock().unwrap();

            let Some(client_id) = state.client_id else {
                log("[SamoyedIME] request_edit_session::Unavailable client_id");
                return Err(E_FAIL.into());
            };

            client_id
        };

        let edit_session: ITfEditSession =
            SamoyedIMEEditSession::new(context.clone(), state, action).into();

        let hr_session = unsafe {
            context.RequestEditSession(
                client_id,
                &edit_session,
                TF_ES_ASYNCDONTCARE | TF_ES_READWRITE,
            )?
        };

        log(&format!(
            "[SamoyedIME] RequestEditSession: HRESULT=0x{:08X}",
            hr_session.0 as u32
        ));

        hr_session.ok()?;

        Ok(())
    }

    /// 言語バーの表示更新通知をOS（TSF）へ送る。
    ///
    /// 引数:
    /// * `state`: TextServiceの共有状態
    pub(crate) fn notify_lang_bar_update(state: &Arc<Mutex<Self>>) {
        let sinks: Vec<ITfLangBarItemSink> = {
            let state = state.lock().unwrap();
            state
                .lang_bar_item_sinks
                .iter()
                .map(|(_, sink)| sink.clone())
                .collect()
        };

        const TF_LBI_STATUS: u32 = 1;
        const TF_LBI_ICON: u32 = 2;
        const TF_LBI_TEXT: u32 = 4;
        const TF_LBI_TOOLTIP: u32 = 8;

        for sink in sinks {
            if let Err(e) =
                unsafe { sink.OnUpdate(TF_LBI_STATUS | TF_LBI_ICON | TF_LBI_TEXT | TF_LBI_TOOLTIP) }
            {
                log(&format!("[SamoyedIME] OnUpdate failed: {:?}", e));
            }
        }
    }

    /// 設定ファイルから設定を再読み込みし、入力方式が変更されていれば適用する。
    ///
    /// 引数:
    /// * `state`: TextServiceの共有状態
    /// * `context`: 現在のContext (EditSession用、Noneの場合はローカル状態のみ更新)
    pub(crate) fn reload_settings(state: &Arc<Mutex<Self>>, context: Option<&ITfContext>) {
        let new_settings = ImeSettings::load_or_default();

        let (input_style_changed, new_style) = {
            let mut state = state.lock().unwrap();
            let old_style = state.settings.input_style;
            let changed = old_style != new_settings.input_style;
            let new_style = new_settings.input_style;
            state.settings = new_settings;
            if changed {
                state.ime_state.set_input_style(new_style);
            }
            (changed, new_style)
        };

        if input_style_changed {
            // EditSession経由でTSFに反映
            if let Some(ctx) = context {
                let _ = Self::request_edit_session(
                    state.clone(),
                    ctx,
                    EditAction::SetInputStyle(new_style),
                );
            }

            // コンパートメント同期
            Self::sync_input_mode_compartment(state);
            Self::notify_lang_bar_update(state);

            log(&format!(
                "[SamoyedIME] Settings reloaded, input_style={:?}",
                new_style
            ));
        }
    }

    /// 設定変更通知受信用のメッセージオンリーウィンドウを作成する。
    ///
    /// 引数:
    /// * `state`: 共有状態
    /// * `window_handle`: ウィンドウハンドルを格納するMutex
    ///
    /// 戻り値:
    /// * `WinResult<()>`: 成功した場合はOk(()), 失敗した場合はErr
    fn create_settings_window(
        state: &Arc<Mutex<SharedState>>,
        window_handle: &Mutex<Option<HWND>>,
    ) -> WinResult<()> {
        const CLASS_NAME: &str = "SamoyedIME_SettingsWindow";

        // ウィンドウクラスを登録
        let class_name_wide: Vec<u16> = CLASS_NAME.encode_utf16().chain(Some(0)).collect();
        let wc = WNDCLASSW {
            hInstance: unsafe {
                windows::Win32::System::LibraryLoader::GetModuleHandleW(None)?.into()
            },
            lpszClassName: PCWSTR(class_name_wide.as_ptr()),
            lpfnWndProc: Some(Self::settings_window_proc),
            style: CS_HREDRAW | CS_VREDRAW,
            ..Default::default()
        };

        unsafe {
            RegisterClassW(&wc);
        }

        // 非表示の通常ウィンドウを作成（HWND_BROADCASTを受信するため）
        let hwnd = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE(0x80), // WS_EX_TOOLWINDOW (タスクバーに出さない)
                PCWSTR(class_name_wide.as_ptr()),
                PCWSTR(std::ptr::null()),
                WINDOW_STYLE(0x80000000), // WS_POPUP
                -32000,                   // 画面外
                -32000,                   // 画面外
                0,
                0,
                None, // 親ウィンドウなし
                None,
                Some(wc.hInstance),
                Some(std::ptr::null_mut()),
            )
        }?;

        // ユーザーデータにSharedStateのArcへのポインタを設定
        let arc_ptr: *const Arc<Mutex<SharedState>> = &*state;
        unsafe {
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, arc_ptr as isize);
        }

        *window_handle.lock().unwrap() = Some(hwnd);
        log("[SamoyedIME] Settings notification window created");
        Ok(())
    }

    /// 設定変更通知受信用ウィンドウを破棄する。
    ///
    /// 引数:
    /// * `window_handle`: ウィンドウハンドルを格納するMutex
    fn destroy_settings_window(window_handle: &Mutex<Option<HWND>>) {
        if let Some(hwnd) = window_handle.lock().unwrap().take() {
            unsafe {
                let _ = DestroyWindow(hwnd);
            }
            log("[SamoyedIME] Settings notification window destroyed");
        }
    }

    /// 設定変更通知ウィンドウのウィンドウプロシージャ。
    ///
    /// WM_SETTINGCHANGE を受信したら設定を再読み込みする。
    unsafe extern "system" fn settings_window_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        if msg == WM_SETTINGCHANGE {
            // ユーザーデータからSharedStateのArcへのポインタを取得
            let arc_ptr =
                unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const Arc<Mutex<SharedState>> };
            if !arc_ptr.is_null() {
                let state = unsafe { &*arc_ptr };
                log("[SamoyedIME] WM_SETTINGCHANGE received, reloading settings");
                // Contextなしで再読み込み（ローカル状態のみ更新、コンパートメント同期も行う）
                SharedState::reload_settings(state, None);
            }
        }
        unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) }
    }
}
