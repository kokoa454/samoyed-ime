use windows::Win32::Foundation::HWND;
use windows::Win32::UI::WindowsAndMessaging::{
    MB_ICONERROR, MB_OK, MESSAGEBOX_STYLE, MessageBoxW,
};
use windows::core::PCWSTR;

/// メッセージボックスを表示する。
///
/// 引数:
/// * `owner`: 親ウィンドウのハンドル (None の場合は親ウィンドウなし)
/// * `text`: メッセージテキスト
/// * `title`: メッセージボックスのタイトル
pub fn show_message_box(owner: Option<HWND>, text: &str, title: &str) {
    show_message_box_with_style(owner, text, title, MB_ICONERROR);
}

/// メッセージボックスを表示する。
///
/// 引数:
/// * `owner`: 親ウィンドウのハンドル (None の場合は親ウィンドウなし)
/// * `text`: メッセージテキスト
/// * `title`: メッセージボックスのタイトル
/// * `icon`: メッセージボックスのアイコンスタイル
pub fn show_message_box_with_style(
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
