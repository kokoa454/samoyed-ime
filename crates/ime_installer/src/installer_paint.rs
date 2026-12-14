use crate::AppState;
use crate::constants::*;
use crate::message_box::*;
use crate::operation::*;
use ime_settings::drawing::*;
use windows::Win32::Foundation::{COLORREF, E_FAIL, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, DeleteDC, DeleteObject,
    EndPaint, FW_BOLD, GetDC, HDC, HGDIOBJ, PAINTSTRUCT, ReleaseDC, SRCCOPY, SelectObject,
};
use windows::Win32::UI::Controls::{DRAWITEMSTRUCT, ODS_DISABLED, ODS_HOTLIGHT, ODS_SELECTED};
use windows::Win32::UI::WindowsAndMessaging::{GetClientRect, KillTimer};
use windows::core::Result as WinResult;

/// ウィンドウを描画する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
pub(crate) fn paint_window(window: HWND, state: &mut AppState) {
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
pub(crate) fn draw_action_card(
    hdc: HDC,
    card: RECT,
    title: &str,
    description: &str,
    accent: COLORREF,
) {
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
pub(crate) fn draw_action_button(item: &DRAWITEMSTRUCT, state: &AppState) {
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

/// 進捗バーを描画する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: アプリケーションの状態
///
/// 戻り値:
/// * `WinResult<()>`: 成功した場合は Ok(()), 失敗した場合は Err(error)
pub(crate) fn draw_progress_bar(window: HWND, state: &AppState) -> WinResult<()> {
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
pub(crate) fn draw_progress_bar_to(window: HWND, target: HDC, state: &AppState) -> WinResult<()> {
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
