use std::ffi::c_void;
use std::io::{BufRead, BufReader, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Output, Stdio};
use std::sync::mpsc::{self};
use std::thread;
use std::time::Instant;

use crate::AppState;
use crate::constants::*;
use crate::message_box::*;
use ime_settings::assets::machine_install_root;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, KillTimer, PostMessageW, SMTO_ABORTIFHUNG, SendMessageTimeoutW, SetTimer,
    WM_SETTINGCHANGE,
};

#[derive(Clone, Copy, PartialEq, Eq)]
/// 実行タイプ
pub(crate) enum Operation {
    Install,   // インストール
    Uninstall, // アンインストール
}

#[repr(isize)]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
/// 進捗フェーズ
pub(crate) enum ProgressPhase {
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
    pub(crate) fn from_id(id: isize) -> Option<Self> {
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
    pub(crate) fn label(self) -> &'static str {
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
pub(crate) struct OperationResult {
    pub(crate) operation: Operation, // 実行タイプ
    pub(crate) success: bool,        // 成功したかどうか
    pub(crate) details: String,      // 詳細メッセージ
}

/// 操作を開始する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
/// * `operation`: 操作
pub(crate) fn start_operation(window: HWND, state: &mut AppState, operation: Operation) {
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
pub(crate) struct Invocation {
    pub(crate) script: PathBuf,      // 実行する PowerShell スクリプトのパス
    pub(crate) dll: Option<PathBuf>, // バンドルされた DLL のパス (存在する場合)
    pub(crate) settings_app: Option<PathBuf>, // 設定画面用実行ファイルのパス (存在する場合)
    pub(crate) tsf_module: Option<PathBuf>, // 現在の TSF 登録ヘルパー (必要な場合)
    pub(crate) fallback_script: Option<PathBuf>, // フォールバックIME切替ヘルパー (必要な場合)
}

/// 操作に応じた Invocation を取得する。
/// 引数:
/// * `operation`: 操作
///
/// 戻り値:
/// * `Result<Invocation, String>`: 成功した場合は Ok(Invocation), 失敗した場合は Err(error)
pub(crate) fn operation_invocation(operation: Operation) -> Result<Invocation, String> {
    match operation {
        Operation::Install => discover_install_assets(),
        Operation::Uninstall => {
            let install_root = machine_install_root()
                .ok_or_else(|| "ProgramFiles が見つかりません。".to_string())?;
            if !install_root.join(".samoyed-ime-install.json").is_file() {
                return Err("Samoyed IME はこのPCにインストールされていません。".to_string());
            }
            let (script, tsf_module, fallback_script) = discover_uninstall_assets()?;
            Ok(Invocation {
                script,
                dll: None,
                settings_app: None,
                tsf_module: Some(tsf_module),
                fallback_script,
            })
        }
    }
}

/// アンインストールに必要なファイルを探索する。
///
/// 戻り値:
/// * `Result<(PathBuf, PathBuf, Option<PathBuf>), String>`: 成功した場合は Ok((script, tsf_module, fallback_script)), 失敗した場合は Err(error)
pub(crate) fn discover_uninstall_assets() -> Result<(PathBuf, PathBuf, Option<PathBuf>), String> {
    let executable_dir = std::env::current_exe()
        .map_err(|error| format!("EXE の場所を取得できません: {error}"))?
        .parent()
        .ok_or_else(|| "EXE のフォルダーを取得できません。".to_string())?
        .to_path_buf();
    let repository_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    // OUT_DIR is target/release/build/ime_installer-*/out, check its parent for scripts
    let out_dir_scripts = executable_dir.join("scripts");
    let mut candidates = vec![
        out_dir_scripts.clone(),
        executable_dir.join("scripts"),
        executable_dir.clone(),
        repository_root.join("scripts"),
    ];
    if let Some(install_root) = machine_install_root() {
        candidates.push(install_root);
    }

    for script_dir in candidates {
        let script = script_dir.join("uninstall_user.ps1");
        let tsf_module = script_dir.join("user_tsf.psm1");
        if script.is_file() && tsf_module.is_file() {
            let fallback_script = script_dir.join("activate_fallback.ps1");
            let fallback_script = fallback_script.is_file().then_some(fallback_script);

            return Ok((script, tsf_module, fallback_script));
        }
    }

    Err("最新のアンインストーラーと TSF ヘルパーが見つかりません。EXE の隣に scripts フォルダーを配置してください。".to_string())
}

/// インストールに必要なファイルを探索する。
///
/// 戻り値:
/// * `Result<Invocation, String>`: 成功した場合は Ok(Invocation), 失敗した場合は Err(error)
pub(crate) fn discover_install_assets() -> Result<Invocation, String> {
    let executable_dir = std::env::current_exe()
        .map_err(|error| format!("EXE の場所を取得できません: {error}"))?
        .parent()
        .ok_or_else(|| "EXE のフォルダーを取得できません。".to_string())?
        .to_path_buf();

    let repository_root = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("..")
        .join("..");
    // OUT_DIR scripts (copied by build.rs)
    let out_dir_scripts = executable_dir.join("scripts");
    let candidates = [
        (
            out_dir_scripts.clone(),
            executable_dir.join("ime_tsf.dll"),
        ),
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
            "activate_fallback.ps1",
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
            fallback_script: None,
        });
    }

    Err(
        "インストーラーファイルが見つかりません。EXE の隣に scripts フォルダーを配置してください。"
            .to_string(),
    )
}

/// PowerShell を実行する。
///
/// 引数:
/// * `operation`: 操作
/// * `invocation`: 実行するスクリプトと DLL の情報
///
/// 戻り値:
/// * `OperationResult`: 実行結果
pub(crate) fn run_powershell(
    operation: Operation,
    invocation: Invocation,
    window_value: isize,
) -> OperationResult {
    let fallback_activated = if operation == Operation::Uninstall {
        activate_fallback_profile(
            invocation.fallback_script.as_deref(),
            invocation.tsf_module.as_deref(),
        )
    } else {
        true
    };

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
        Ok(mut result) => {
            if operation == Operation::Uninstall && result.success {
                // 入力方式変更を全プロセスに通知（既存スレッドへの即時反映はされないが標準手順）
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
            if operation == Operation::Uninstall && result.success && !fallback_activated {
                if !result.details.is_empty() {
                    result.details.push_str("\n");
                }
                result.details.push_str("Win+Space");
            }
            result
        }
        Err(details) => OperationResult {
            operation,
            success: false,
            details,
        },
    }
}

/// 非昇格のユーザーセッションでフォールバックIMEを有効化する。
///
/// 引数:
/// * `fallback_script`: フォールバックIME切替ヘルパーのパス
/// * `tsf_module`: TSF登録ヘルパーのパス
///
/// 戻り値:
/// * `bool`: フォールバックIMEを有効化できたかどうか
pub(crate) fn activate_fallback_profile(
    fallback_script: Option<&Path>,
    tsf_module: Option<&Path>,
) -> bool {
    let Some(fallback_script) = fallback_script else {
        return false;
    };

    let Some(system_root) = std::env::var_os("SystemRoot").map(PathBuf::from) else {
        return false;
    };
    let powershell = system_root
        .join("System32")
        .join("WindowsPowerShell")
        .join("v1.0")
        .join("powershell.exe");
    if !powershell.is_file() {
        return false;
    }

    if run_deelevated_powershell(&powershell, fallback_script, tsf_module) {
        return true;
    }

    run_fallback_via_runas(&system_root, &powershell, fallback_script, tsf_module)
}

/// 非昇格トークンで PowerShell ヘルパーを実行する。
///
/// 引数:
/// * `powershell`: PowerShell のパス
/// * `fallback_script`: フォールバックIME切替ヘルパーのパス
/// * `tsf_module`: TSF登録ヘルパーのパス
///
/// 戻り値:
/// * `bool`: ヘルパーが終了コード 0 を返したかどうか
pub(crate) fn run_deelevated_powershell(
    powershell: &Path,
    fallback_script: &Path,
    tsf_module: Option<&Path>,
) -> bool {
    use windows::Win32::Foundation::{CloseHandle, HANDLE};
    use windows::Win32::Security::{
        CreateRestrictedToken, DISABLE_MAX_PRIVILEGE, DuplicateTokenEx, LUA_TOKEN,
        SecurityIdentification, TOKEN_ACCESS_MASK, TOKEN_ADJUST_DEFAULT, TOKEN_ADJUST_PRIVILEGES,
        TOKEN_ASSIGN_PRIMARY, TOKEN_QUERY, TokenPrimary,
    };
    use windows::Win32::System::Threading::{
        CreateProcessAsUserW, GetCurrentProcess, GetExitCodeProcess, OpenProcessToken,
        PROCESS_INFORMATION, STARTUPINFOW, WaitForSingleObject,
    };
    use windows::core::PWSTR;

    const TOKEN_DUPLICATE_ACCESS: u32 = 0x0002;
    const SECURITY_MANDATORY_MEDIUM_RID: u32 = 0x2000;

    let mut raw_token = HANDLE::default();
    let mut token = HANDLE::default();

    if unsafe {
        OpenProcessToken(
            GetCurrentProcess(),
            TOKEN_ACCESS_MASK(TOKEN_DUPLICATE_ACCESS) | TOKEN_QUERY,
            &mut raw_token,
        )
    }
    .is_err()
    {
        return false;
    }

    let mut restricted_token = HANDLE::default();
    if unsafe {
        CreateRestrictedToken(
            raw_token,
            LUA_TOKEN | DISABLE_MAX_PRIVILEGE,
            None,
            None,
            None,
            &mut restricted_token,
        )
    }
    .is_ok()
    {
        if token_integrity_rid(restricted_token) == Some(SECURITY_MANDATORY_MEDIUM_RID)
            || set_token_medium_integrity(restricted_token)
        {
            token = restricted_token;
        } else {
            unsafe {
                let _ = CloseHandle(restricted_token);
            }
        }
    }

    if token.is_invalid() {
        let mut duplicated_token = HANDLE::default();
        if unsafe {
            DuplicateTokenEx(
                raw_token,
                TOKEN_ASSIGN_PRIMARY
                    | TOKEN_QUERY
                    | TOKEN_ADJUST_PRIVILEGES
                    | TOKEN_ADJUST_DEFAULT
                    | TOKEN_ACCESS_MASK(TOKEN_DUPLICATE_ACCESS),
                None,
                SecurityIdentification,
                TokenPrimary,
                &mut duplicated_token,
            )
        }
        .is_ok()
        {
            let _ = set_token_medium_integrity(duplicated_token);
            token = duplicated_token;
        }
    }

    let result = !token.is_invalid()
        && unsafe {
            let mut command_line: Vec<u16> = format!(
                "\"{}\" -NoProfile -ExecutionPolicy Bypass -File \"{}\"",
                powershell.display(),
                fallback_script.display()
            )
            .encode_utf16()
            .collect();
            if let Some(tsf_module) = tsf_module {
                command_line
                    .extend(format!(" -TsfModulePath \"{}\"", tsf_module.display()).encode_utf16());
            }
            command_line.push(0);

            let nul = nul_handle();
            let mut startup_info = STARTUPINFOW {
                cb: std::mem::size_of::<STARTUPINFOW>() as u32,
                ..Default::default()
            };
            if let Some(handle) = nul {
                startup_info.dwFlags = windows::Win32::System::Threading::STARTF_USESTDHANDLES;
                startup_info.hStdInput = handle;
                startup_info.hStdOutput = handle;
                startup_info.hStdError = handle;
            }
            let mut process_info: PROCESS_INFORMATION = std::mem::zeroed();

            let created = CreateProcessAsUserW(
                Some(token),
                windows::core::PCWSTR::null(),
                Some(PWSTR(command_line.as_mut_ptr())),
                None,
                None,
                nul.is_some(),
                windows::Win32::System::Threading::CREATE_NO_WINDOW,
                None,
                windows::core::PCWSTR::null(),
                &startup_info,
                &mut process_info,
            )
            .is_ok();

            if let Some(handle) = nul {
                let _ = CloseHandle(handle);
            }

            let succeeded = created && {
                let _ = WaitForSingleObject(process_info.hProcess, 0xFFFF_FFFF);
                let mut exit_code = 0u32;
                let code_ready = GetExitCodeProcess(process_info.hProcess, &mut exit_code).is_ok();
                let _ = CloseHandle(process_info.hThread);
                let _ = CloseHandle(process_info.hProcess);
                code_ready && exit_code == 0
            };

            succeeded
        };

    unsafe {
        if !token.is_invalid() {
            let _ = CloseHandle(token);
        }
        if !raw_token.is_invalid() {
            let _ = CloseHandle(raw_token);
        }
    }

    result
}

/// トークンの整合性レベル RID を取得する。
///
/// 引数:
/// * `token`: トークンのハンドル
///
/// 戻り値:
/// * `Option<u32>`: 整合性レベル RID
pub(crate) fn token_integrity_rid(token: windows::Win32::Foundation::HANDLE) -> Option<u32> {
    use windows::Win32::Security::{GetTokenInformation, TokenIntegrityLevel};

    let mut buffer = [0u8; 64];
    let mut returned = 0u32;
    unsafe {
        GetTokenInformation(
            token,
            TokenIntegrityLevel,
            Some(buffer.as_mut_ptr() as *mut c_void),
            buffer.len() as u32,
            &mut returned,
        )
    }
    .ok()?;

    let rid_offset = std::mem::size_of::<usize>() + std::mem::size_of::<u32>() + 8;
    let rid_bytes: [u8; 4] = buffer.get(rid_offset..rid_offset + 4)?.try_into().ok()?;
    Some(u32::from_le_bytes(rid_bytes))
}

/// トークンの整合性レベルを中へ設定する。
///
/// 引数:
/// * `token`: トークンのハンドル
///
/// 戻り値:
/// * `bool`: 設定できたかどうか
pub(crate) fn set_token_medium_integrity(token: windows::Win32::Foundation::HANDLE) -> bool {
    use windows::Win32::Security::{
        AllocateAndInitializeSid, FreeSid, PSID, SECURITY_MANDATORY_LABEL_AUTHORITY,
        SID_AND_ATTRIBUTES, SetTokenInformation, TOKEN_MANDATORY_LABEL, TokenIntegrityLevel,
    };

    const SE_GROUP_INTEGRITY: u32 = 0x20;
    const SECURITY_MANDATORY_MEDIUM_RID: u32 = 0x2000;

    let mut sid = PSID::default();
    if unsafe {
        AllocateAndInitializeSid(
            &SECURITY_MANDATORY_LABEL_AUTHORITY,
            1,
            SECURITY_MANDATORY_MEDIUM_RID,
            0,
            0,
            0,
            0,
            0,
            0,
            0,
            &mut sid,
        )
    }
    .is_err()
    {
        return false;
    }

    let label = TOKEN_MANDATORY_LABEL {
        Label: SID_AND_ATTRIBUTES {
            Sid: sid,
            Attributes: SE_GROUP_INTEGRITY,
        },
    };
    let ready = unsafe {
        SetTokenInformation(
            token,
            TokenIntegrityLevel,
            &label as *const TOKEN_MANDATORY_LABEL as *const c_void,
            std::mem::size_of::<TOKEN_MANDATORY_LABEL>() as u32,
        )
    }
    .is_ok();
    unsafe {
        let _ = FreeSid(sid);
    }
    ready
}

/// 標準入出力用の NUL ハンドルを取得する。
///
/// 戻り値:
/// * `Option<HANDLE>`: NUL ハンドル
pub(crate) fn nul_handle() -> Option<windows::Win32::Foundation::HANDLE> {
    use windows::Win32::Foundation::{GENERIC_READ, GENERIC_WRITE};
    use windows::Win32::Security::{SECURITY_ATTRIBUTES, SECURITY_DESCRIPTOR};
    use windows::Win32::Storage::FileSystem::{
        CreateFileW, FILE_ATTRIBUTE_NORMAL, FILE_SHARE_READ, FILE_SHARE_WRITE, OPEN_EXISTING,
    };
    use windows::core::{BOOL, w};

    let attributes = SECURITY_ATTRIBUTES {
        nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
        lpSecurityDescriptor: std::ptr::null_mut::<SECURITY_DESCRIPTOR>() as *mut c_void,
        bInheritHandle: BOOL(1),
    };
    unsafe {
        CreateFileW(
            w!("NUL"),
            (GENERIC_READ | GENERIC_WRITE).0,
            FILE_SHARE_READ | FILE_SHARE_WRITE,
            Some(&attributes),
            OPEN_EXISTING,
            FILE_ATTRIBUTE_NORMAL,
            None,
        )
        .ok()
    }
}

/// runas の基本ユーザーレベルで PowerShell ヘルパーを実行する。
///
/// 引数:
/// * `system_root`: Windows フォルダー
/// * `powershell`: PowerShell のパス
/// * `fallback_script`: フォールバックIME切替ヘルパーのパス
/// * `tsf_module`: TSF登録ヘルパーのパス
///
/// 戻り値:
/// * `bool`: ヘルパーが終了コード 0 を返したかどうか
pub(crate) fn run_fallback_via_runas(
    system_root: &Path,
    powershell: &Path,
    fallback_script: &Path,
    tsf_module: Option<&Path>,
) -> bool {
    let runas = system_root.join("System32").join("runas.exe");
    if !runas.is_file() {
        return false;
    }

    let mut command = Command::new(runas);
    command
        .arg("/trustlevel:0")
        .arg(powershell)
        .arg("-NoProfile")
        .arg("-ExecutionPolicy")
        .arg("Bypass")
        .arg("-File")
        .arg(fallback_script);
    if let Some(tsf_module) = tsf_module {
        command.arg("-TsfModulePath").arg(tsf_module);
    }
    use std::os::windows::process::CommandExt;
    command.creation_flags(CREATE_NO_WINDOW);

    command
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .status()
        .is_ok_and(|status| status.success())
}

/// PowerShell の子プロセスの出力をキャプチャする。
///
/// 引数:
/// * `child`: キャプチャする子プロセス
/// * `window_value`: ウィンドウの値
///
/// 戻り値:
/// * `Result<Output, String>`: キャプチャした出力、またはエラー
pub(crate) fn capture_child_output(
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
pub(crate) fn read_stdout_progress(
    stdout: impl Read,
    window_value: isize,
) -> std::io::Result<Vec<u8>> {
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
pub(crate) fn parse_progress_marker(line: &[u8]) -> Option<(u8, ProgressPhase)> {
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
pub(crate) fn output_result(operation: Operation, output: Output) -> OperationResult {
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
}
