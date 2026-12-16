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
/// * `details`: スクリプトの出力
pub(crate) fn show_completion_dialog(owner: Option<HWND>, operation: Operation, details: &str) {
    let (title, mut message) = match operation {
        Operation::Install => (
            "インストール完了",
            "Samoyed IMEをインストールしました。\n入力方式の切り替えから選択できます。".to_string(),
        ),
        Operation::Uninstall => (
            "アンインストール完了",
            "Samoyed IMEをアンインストールしました。".to_string(),
        ),
    };

    if operation == Operation::Uninstall {
        message.push_str(
            "\n起動中のアプリで Samoyed IME が使われている場合、そのアプリを再起動してください。",
        );
    }

    if details.contains("next restart") {
        message.push_str("\n完全なアンインストールは再起動後に行われます。");
    }
    if details.contains("Win+Space") {
        message.push_str(
            "\nまだSamoyed IMEで入力が続く場合は Win+Space で入力方式を切り替えてください。",
        );
    }

    show_message_box_with_style(owner, &message, title, MB_ICONINFORMATION);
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
