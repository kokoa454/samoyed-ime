use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;

use crate::drawing::BrandImage;
use windows::Win32::Foundation::E_FAIL;
use windows::Win32::UI::WindowsAndMessaging::{HICON, IMAGE_ICON, LR_LOADFROMFILE, LoadImageW};
use windows::core::{PCWSTR, Result as WinResult};

/// アプリケーションのアイコンを読み込む。
///
/// 戻り値:
/// * `WinResult<HICON>`: 成功した場合は Ok(HICON), 失敗した場合は Err(error)
pub fn load_app_icon() -> WinResult<HICON> {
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
pub fn load_app_logo() -> WinResult<BrandImage> {
    BrandImage::load(&app_asset_path("samoyed-ime.png")?)
}

/// 指定されたファイル名のアプリケーションアセットのパスを取得する。
///
/// 引数:
/// * `file_name`: ファイル名
///
/// 戻り値:
/// * `WinResult<PathBuf>`: 成功した場合は Ok(PathBuf), 失敗した場合は Err(error)
pub fn app_asset_path(file_name: &str) -> WinResult<PathBuf> {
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
pub fn machine_install_root() -> Option<PathBuf> {
    std::env::var_os("ProgramFiles").map(|path| PathBuf::from(path).join("SamoyedIME"))
}
