use crate::operation::Operation;
pub(crate) use ime_settings::message_box::show_message_box;
use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONINFORMATION, MB_OK, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::PCWSTR;

/// 操作完了のダイアログを表示する。
///
/// 引数:
/// * `owner`: 親ウィンドウのハンドル (None の場合は親ウィンドウなし)
/// * `operation`: 操作の種類 (インストールまたはアンインストール)
pub(crate) fn show_completion_dialog(owner: Option<HWND>, operation: Operation) {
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
pub(crate) fn show_message_box_with_style(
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
