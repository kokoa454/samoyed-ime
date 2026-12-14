use crate::constants::*;
use crate::drawing::*;
use crate::model::{InputStyle, KanaLayout};
use crate::settings::{
    SettingsState, ease_out_cubic, invalidate_settings_status, refresh_settings_controls,
    settings_card_rect, settings_status_rect, toggle_animation_index, toggle_setting_value,
};
use windows::Win32::Foundation::{COLORREF, HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateCompatibleBitmap, CreateCompatibleDC, CreatePen, DeleteDC,
    DeleteObject, EndPaint, FW_BOLD, HDC, HGDIOBJ, InvalidateRect, LineTo, MoveToEx, PAINTSTRUCT,
    PS_SOLID, SRCCOPY, SelectObject,
};
use windows::Win32::UI::Controls::{
    DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_HOTLIGHT, ODS_SELECTED,
};
use windows::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuRadioItem, CreatePopupMenu, DestroyMenu, GetClientRect, GetWindowRect,
    MF_BYCOMMAND, MF_OWNERDRAW, SetForegroundWindow, TPM_RETURNCMD, TrackPopupMenu,
};
use windows::core::PCWSTR;

/// 設定画面のカードを描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `card`: カードの矩形
/// * `title`: カードのタイトル
/// * `description`: カードの説明文
/// * `accent`: カードのアクセントカラー
pub(crate) fn draw_settings_card(
    hdc: HDC,
    card: RECT,
    title: &str,
    description: &str,
    accent: COLORREF,
) {
    fill_round_rect(
        hdc,
        RECT {
            left: card.left,
            top: card.top + 5,
            right: card.right,
            bottom: card.bottom + 5,
        },
        rgb(233, 233, 230),
        rgb(233, 233, 230),
        10,
    );
    fill_round_rect(
        hdc,
        RECT {
            left: card.left,
            top: card.top + 2,
            right: card.right,
            bottom: card.bottom + 2,
        },
        rgb(241, 241, 238),
        rgb(241, 241, 238),
        10,
    );
    fill_round_rect(hdc, card, rgb(255, 255, 255), rgb(224, 225, 222), 10);
    fill_rect(
        hdc,
        RECT {
            left: card.left + 1,
            top: card.top + 18,
            right: card.left + 4,
            bottom: card.bottom - 18,
        },
        accent,
    );
    draw_text(
        hdc,
        title,
        RECT {
            left: card.left + 24,
            top: card.top + 18,
            right: card.right - 20,
            bottom: card.top + 46,
        },
        rgb(39, 45, 51),
        17,
        FW_BOLD.0 as i32,
        single_line_text(),
    );
    draw_text(
        hdc,
        description,
        RECT {
            left: card.left + 24,
            top: card.top + 46,
            right: card.right - 20,
            bottom: card.top + 66,
        },
        rgb(111, 117, 124),
        12,
        400,
        single_line_text(),
    );
}

/// 設定画面のタブボタンを描画する。
///
/// 引数:
/// * `item`: 描画するアイテムの情報
/// * `state`: 設定画面の状態
pub(crate) fn draw_settings_tab_button(item: &DRAWITEMSTRUCT, state: &SettingsState) {
    let index = (item.CtlID as usize).saturating_sub(SETTINGS_TAB_ID_BASE);
    let label = SETTINGS_TAB_LABELS.get(index).copied().unwrap_or("");
    let selected = index == state.selected_tab;
    let hovered = item.itemState.0 & ODS_HOTLIGHT.0 != 0;
    let rc = item.rcItem;

    let base_color = if hovered {
        rgb(243, 243, 240)
    } else {
        rgb(237, 237, 234)
    };
    fill_round_rect(item.hDC, rc, base_color, base_color, 8);

    let pill_scale = if selected { 1.0 } else { 0.0 };

    if pill_scale > 0.0 {
        let full_width = (rc.right - rc.left - 24).max(0);
        let bar_width = (full_width as f32 * pill_scale) as i32;
        let center_x = (rc.left + rc.right) / 2;
        fill_round_rect(
            item.hDC,
            RECT {
                left: center_x - bar_width / 2,
                top: rc.bottom - 6,
                right: center_x + bar_width / 2,
                bottom: rc.bottom - 3,
            },
            rgb(48, 116, 204),
            rgb(48, 116, 204),
            3,
        );
    }

    let emphasized = selected;
    let foreground = if emphasized {
        rgb(34, 41, 52)
    } else if hovered {
        rgb(52, 58, 64)
    } else {
        rgb(111, 117, 124)
    };
    let weight = if selected { FW_BOLD.0 as i32 } else { 400 };

    draw_text(item.hDC, label, rc, foreground, 13, weight, centered_text());
}

/// ラジオボタンの表示名を取得する。
///
/// 引数:
/// * `command_id`: コントロールID
///
/// 戻り値:
/// * `&'static str`: 表示名
pub(crate) fn settings_radio_label(command_id: usize) -> &'static str {
    match command_id {
        SETTINGS_ROMAJI_RADIO_ID => "ローマ字入力",
        _ => "かな入力",
    }
}

/// トグルスイッチの表示名を取得する。
///
/// 引数:
/// * `command_id`: コントロールID
///
/// 戻り値:
/// * `&'static str`: 表示名
pub(crate) fn settings_check_label(command_id: usize) -> &'static str {
    match command_id {
        SETTINGS_LIVE_CONVERSION_CHECK_ID => "ライブ変換を有効にする（将来実装予定）",
        SETTINGS_PREDICTION_CHECK_ID => "予測入力を有効にする（将来実装予定）",
        SETTINGS_LEARNING_CHECK_ID => "学習を有効にする",
        SETTINGS_SUPPRESS_LEARNING_CHECK_ID => "機密入力では学習を抑制する",
        _ => "デバッグログを出力する",
    }
}

/// 設定画面のラジオボタンを描画する。
///
/// 引数:
/// * `item`: 描画するアイテムの情報
/// * `state`: 設定画面の状態
pub(crate) fn draw_settings_radio(item: &DRAWITEMSTRUCT, state: &SettingsState) {
    let rc = item.rcItem;
    let checked = match item.CtlID as usize {
        SETTINGS_ROMAJI_RADIO_ID => state.settings.input_style == InputStyle::Romaji,
        _ => state.settings.input_style == InputStyle::Kana,
    };
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let hovered = item.itemState.0 & ODS_HOTLIGHT.0 != 0;
    let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
    let center_y = (rc.top + rc.bottom) / 2;

    fill_rect(item.hDC, rc, rgb(255, 255, 255));

    let outline_color = if disabled {
        rgb(209, 213, 219)
    } else if checked {
        rgb(48, 116, 204)
    } else if hovered {
        rgb(120, 130, 145)
    } else {
        rgb(160, 168, 178)
    };

    if focused && !disabled && state.show_focus_ring {
        draw_ellipse_outline(
            item.hDC,
            RECT {
                left: rc.left + 1,
                top: center_y - 11,
                right: rc.left + 23,
                bottom: center_y + 11,
            },
            rgb(180, 205, 240),
            rgb(255, 255, 255),
            2,
        );
    }

    draw_ellipse_outline(
        item.hDC,
        RECT {
            left: rc.left + 4,
            top: center_y - 8,
            right: rc.left + 20,
            bottom: center_y + 8,
        },
        outline_color,
        rgb(255, 255, 255),
        2,
    );

    if checked && !disabled {
        fill_ellipse(
            item.hDC,
            RECT {
                left: rc.left + 9,
                top: center_y - 3,
                right: rc.left + 15,
                bottom: center_y + 3,
            },
            rgb(48, 116, 204),
        );
    }

    let foreground = if disabled {
        rgb(170, 175, 180)
    } else if checked {
        rgb(34, 41, 52)
    } else {
        rgb(96, 103, 111)
    };
    draw_text(
        item.hDC,
        settings_radio_label(item.CtlID as usize),
        RECT {
            left: rc.left + 30,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        },
        foreground,
        13,
        if checked && !disabled {
            FW_BOLD.0 as i32
        } else {
            400
        },
        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x04 | 0x20),
    );
}

/// 設定画面のトグルスイッチを描画する。
///
/// 引数:
/// * `item`: 描画するアイテムの情報
/// * `state`: 設定画面の状態
pub(crate) fn draw_settings_toggle(item: &DRAWITEMSTRUCT, state: &SettingsState) {
    let rc = item.rcItem;
    let checked = toggle_setting_value(&state.settings, item.CtlID as usize);
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let hovered = item.itemState.0 & ODS_HOTLIGHT.0 != 0;
    let focused = item.itemState.0 & ODS_FOCUS.0 != 0;
    let center_y = (rc.top + rc.bottom) / 2;

    let (anim_from, anim_progress) = match toggle_animation_index(item.CtlID as usize) {
        Some(index) => (
            state.toggle_anim_from[index],
            state.toggle_anim_progress[index],
        ),
        None => (checked, 1.0),
    };
    let effective = if anim_progress >= 1.0 {
        if checked { 1.0 } else { 0.0 }
    } else {
        let from_value = if anim_from { 1.0 } else { 0.0 };
        let to_value = if checked { 1.0 } else { 0.0 };
        from_value + (to_value - from_value) * ease_out_cubic(anim_progress)
    };

    fill_rect(item.hDC, rc, rgb(255, 255, 255));

    let track = RECT {
        left: rc.left + 2,
        top: center_y - 10,
        right: rc.left + 42,
        bottom: center_y + 10,
    };
    let off_fill = if hovered {
        rgb(198, 204, 212)
    } else {
        rgb(209, 213, 219)
    };
    let (track_fill, track_border) = if disabled {
        (rgb(226, 228, 230), rgb(226, 228, 230))
    } else {
        let color = lerp_color(off_fill, rgb(48, 116, 204), effective);
        (color, color)
    };
    fill_round_rect(item.hDC, track, track_fill, track_border, 20);

    if focused && !disabled && state.show_focus_ring {
        fill_round_rect(
            item.hDC,
            RECT {
                left: track.left - 2,
                top: track.top - 2,
                right: track.right + 2,
                bottom: track.bottom + 2,
            },
            rgb(255, 255, 255),
            rgb(180, 205, 240),
            22,
        );
        fill_round_rect(item.hDC, track, track_fill, track_border, 20);
    }

    let travel = (track.right - 19) - (track.left + 3);
    let knob_left = track.left + 3 + (effective * travel as f32).round() as i32;
    fill_ellipse(
        item.hDC,
        RECT {
            left: knob_left,
            top: center_y - 7,
            right: knob_left + 14,
            bottom: center_y + 7,
        },
        rgb(255, 255, 255),
    );

    let foreground = if disabled {
        rgb(170, 175, 180)
    } else {
        lerp_color(rgb(96, 103, 111), rgb(34, 41, 52), effective)
    };
    draw_text(
        item.hDC,
        settings_check_label(item.CtlID as usize),
        RECT {
            left: rc.left + 54,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        },
        foreground,
        13,
        if !disabled && effective > 0.5 {
            FW_BOLD.0 as i32
        } else {
            400
        },
        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x04 | 0x20),
    );
}

/// かな配列の選択メニューを表示する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: 設定画面の状態
pub(crate) fn show_kana_layout_menu(window: HWND, state: &mut SettingsState) {
    if state.settings.input_style != InputStyle::Kana {
        return;
    }

    let mut rect = RECT::default();
    let _ = unsafe { GetWindowRect(state.kana_layout_combo, &mut rect) };

    let menu = match unsafe { CreatePopupMenu() } {
        Ok(menu) => menu,
        Err(_) => return,
    };
    for (id, _layout) in [
        (SETTINGS_LAYOUT_JIS_ID, KanaLayout::Jis),
        (SETTINGS_LAYOUT_US_ID, KanaLayout::Us),
    ] {
        let _ = unsafe { AppendMenuW(menu, MF_OWNERDRAW, id, PCWSTR::null()) };
    }
    let selected_id = match state.settings.kana_layout {
        KanaLayout::Jis => SETTINGS_LAYOUT_JIS_ID,
        KanaLayout::Us => SETTINGS_LAYOUT_US_ID,
    };
    let _ = unsafe {
        CheckMenuRadioItem(
            menu,
            SETTINGS_LAYOUT_JIS_ID as u32,
            SETTINGS_LAYOUT_US_ID as u32,
            selected_id as u32,
            MF_BYCOMMAND.0,
        )
    };
    let _ = unsafe { SetForegroundWindow(window) };
    let command = unsafe {
        TrackPopupMenu(
            menu,
            TPM_RETURNCMD,
            rect.left,
            rect.bottom,
            None,
            window,
            None,
        )
        .0 as u32 as usize
    };
    let _ = unsafe { DestroyMenu(menu) };

    let new_layout = match command {
        SETTINGS_LAYOUT_JIS_ID => Some(KanaLayout::Jis),
        SETTINGS_LAYOUT_US_ID => Some(KanaLayout::Us),
        _ => None,
    };
    if let Some(layout) = new_layout {
        state.settings.kana_layout = layout;
        state.status_message.clear();
        refresh_settings_controls(state);
        unsafe {
            let _ = InvalidateRect(Some(state.kana_layout_combo), None, false);
        }
        invalidate_settings_status(window);
    }
}

/// 設定画面のかな配列ボタンを描画する。
///
/// 引数:
/// * `item`: 描画するアイテムの情報
/// * `layout`: 現在のかな配列
pub(crate) fn draw_settings_layout_button(item: &DRAWITEMSTRUCT, layout: KanaLayout) {
    let rc = item.rcItem;
    let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
    let hovered = item.itemState.0 & ODS_HOTLIGHT.0 != 0;

    let (background, border, foreground) = if disabled {
        (rgb(242, 242, 240), rgb(226, 228, 230), rgb(170, 175, 180))
    } else if hovered {
        (rgb(248, 250, 252), rgb(180, 188, 198), rgb(52, 58, 64))
    } else {
        (rgb(255, 255, 255), rgb(210, 214, 218), rgb(52, 58, 64))
    };
    fill_rect(item.hDC, rc, rgb(255, 255, 255));
    fill_round_rect(item.hDC, rc, background, border, 8);

    draw_text(
        item.hDC,
        layout.label(),
        RECT {
            left: rc.left + 12,
            top: rc.top,
            right: rc.right - 36,
            bottom: rc.bottom,
        },
        foreground,
        13,
        400,
        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x04 | 0x20),
    );

    let center_y = (rc.top + rc.bottom) / 2;
    let chevron_x = rc.right - 22;
    let chevron_color = if disabled {
        rgb(170, 175, 180)
    } else {
        rgb(120, 130, 145)
    };
    let pen = unsafe { CreatePen(PS_SOLID, 2, chevron_color) };
    let old_pen = unsafe { SelectObject(item.hDC, HGDIOBJ(pen.0)) };
    unsafe {
        let _ = MoveToEx(item.hDC, chevron_x - 6, center_y - 3, None);
        let _ = LineTo(item.hDC, chevron_x, center_y + 3);
        let _ = LineTo(item.hDC, chevron_x + 6, center_y - 3);
        let _ = SelectObject(item.hDC, old_pen);
        let _ = DeleteObject(HGDIOBJ(pen.0));
    }
}

/// かな配列メニューの項目を描画する。
///
/// 引数:
/// * `item`: 描画するアイテムの情報
/// * `layout`: 現在のかな配列
pub(crate) fn draw_settings_menu_item(item: &DRAWITEMSTRUCT, layout: KanaLayout) {
    let rc = item.rcItem;
    let (label, checked) = match item.itemID as usize {
        SETTINGS_LAYOUT_JIS_ID => (KanaLayout::Jis.label(), layout == KanaLayout::Jis),
        _ => (KanaLayout::Us.label(), layout == KanaLayout::Us),
    };
    let hovered = item.itemState.0 & ODS_SELECTED.0 != 0;
    let center_y = (rc.top + rc.bottom) / 2;

    fill_rect(
        item.hDC,
        rc,
        if hovered {
            rgb(242, 243, 245)
        } else {
            rgb(249, 249, 249)
        },
    );

    if checked {
        fill_ellipse(
            item.hDC,
            RECT {
                left: rc.left + 11,
                top: center_y - 4,
                right: rc.left + 19,
                bottom: center_y + 4,
            },
            rgb(48, 116, 204),
        );
    }

    draw_text(
        item.hDC,
        label,
        RECT {
            left: rc.left + 28,
            top: rc.top,
            right: rc.right,
            bottom: rc.bottom,
        },
        if checked {
            rgb(34, 41, 52)
        } else {
            rgb(52, 58, 64)
        },
        13,
        if checked { FW_BOLD.0 as i32 } else { 400 },
        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x04 | 0x20),
    );
}

/// 設定画面のボタンを描画する。
///
/// 引数:
/// * `item`: 描画するアイテムの情報
pub(crate) fn draw_settings_button(item: &DRAWITEMSTRUCT) {
    let hovered = item.itemState.0 & ODS_HOTLIGHT.0 != 0;
    let is_save = item.CtlID as usize == SETTINGS_SAVE_BUTTON_ID;
    let label = match item.CtlID as usize {
        SETTINGS_SAVE_BUTTON_ID => "設定を保存",
        SETTINGS_RESET_BUTTON_ID => "既定値に戻す",
        SETTINGS_USER_DICT_BUTTON_ID => "ユーザー辞書を開く",
        _ => "閉じる",
    };

    let (background, border, foreground) = if is_save {
        let background = if hovered {
            rgb(58, 124, 208)
        } else {
            rgb(48, 116, 204)
        };
        (background, background, rgb(255, 255, 255))
    } else if hovered {
        (rgb(237, 240, 244), rgb(200, 206, 214), rgb(52, 58, 64))
    } else {
        (rgb(255, 255, 255), rgb(210, 214, 218), rgb(52, 58, 64))
    };

    fill_round_rect(item.hDC, item.rcItem, background, border, 6);
    draw_text(
        item.hDC,
        label,
        item.rcItem,
        foreground,
        13,
        FW_BOLD.0 as i32,
        centered_text(),
    );
}

/// 設定画面を描画する。
///
/// 引数:
/// * `window`: ウィンドウのハンドル
/// * `state`: 設定画面の状態
pub(crate) fn paint_settings_window(window: HWND, state: &SettingsState) {
    let mut paint = PAINTSTRUCT::default();
    let hdc = unsafe { BeginPaint(window, &mut paint) };
    let mut client = RECT::default();
    let _ = unsafe { GetClientRect(window, &mut client) };

    let width = client.right.max(1);
    let height = client.bottom.max(1);
    let mem_dc = unsafe { CreateCompatibleDC(Some(hdc)) };
    let bitmap = unsafe { CreateCompatibleBitmap(hdc, width, height) };
    if mem_dc.0.is_null() || bitmap.0.is_null() {
        draw_settings_window_content(hdc, client, state);
        unsafe {
            let _ = EndPaint(window, &paint);
        }
        return;
    }

    let old_bitmap = unsafe { SelectObject(mem_dc, HGDIOBJ(bitmap.0)) };
    draw_settings_window_content(mem_dc, client, state);
    unsafe {
        let _ = BitBlt(hdc, 0, 0, width, height, Some(mem_dc), 0, 0, SRCCOPY);
        let _ = SelectObject(mem_dc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(mem_dc);
        let _ = EndPaint(window, &paint);
    }
}

/// 設定画面の内容をデバイスコンテキストへ描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `client`: クライアント領域の矩形
/// * `state`: 設定画面の状態
pub(crate) fn draw_settings_window_content(hdc: HDC, client: RECT, state: &SettingsState) {
    fill_vertical_gradient(hdc, client, rgb(250, 250, 248), rgb(238, 239, 236));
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

    let card = settings_card_rect(client.right, client.bottom);
    let note_rect = RECT {
        left: card.left + 24,
        top: card.bottom - 72,
        right: card.right - 24,
        bottom: card.bottom - 16,
    };

    draw_settings_card(
        hdc,
        card,
        SETTINGS_TAB_LABELS[state.selected_tab],
        SETTINGS_TAB_DESCRIPTIONS[state.selected_tab],
        rgb(48, 116, 204),
    );

    if state.selected_tab == 0 {
        draw_text(
            hdc,
            "かな入力の処理は現在未実装です。\n選択してもローマ字入力として動作します。",
            note_rect,
            rgb(111, 117, 124),
            12,
            400,
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x10),
        );
    }
    if state.selected_tab == 1 {
        draw_text(
            hdc,
            "ライブ変換・予測入力は将来実装予定です。設定値は保存されますが、まだ動作には影響しません。ユーザー辞書も将来実装予定です。",
            note_rect,
            rgb(111, 117, 124),
            12,
            400,
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x10),
        );
    }
    if state.selected_tab == 2 {
        draw_text(
            hdc,
            "入力内容は外部へ送信されません。パスワード等の機密入力では学習を抑制します。",
            note_rect,
            rgb(111, 117, 124),
            12,
            400,
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x10),
        );
    }
    if state.selected_tab == 3 {
        draw_text(
            hdc,
            "タスクバーの「あ / A」アイコンを右クリックすると文字種と入力方式を切り替えられます。\n\n半角/全角 : IME オン / オフ\nSpace : 漢字変換 / 次候補\n↑ / ↓ : 変換候補を選択\n← / → : 文節を移動\nShift + ← / → : 文節長を変更\nF6 〜 F10 : 文字種を変換\n無変換 : かな種別を切り替え\nEsc : 変換をキャンセル",
            RECT {
                left: card.left + 24,
                top: card.top + 76,
                right: card.right - 24,
                bottom: card.bottom - 16,
            },
            rgb(105, 111, 116),
            12,
            400,
            windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x10),
        );
    }

    let (status_text, status_color, status_dot) = if !state.status_message.is_empty() {
        (
            state.status_message.as_str(),
            rgb(52, 58, 64),
            rgb(48, 116, 204),
        )
    } else if state.settings != state.saved_settings {
        (
            "未保存の変更があります。",
            rgb(160, 100, 30),
            rgb(217, 164, 65),
        )
    } else {
        ("設定は保存済みです。", rgb(80, 88, 96), rgb(46, 160, 67))
    };
    let status_rect = settings_status_rect(client.right, client.bottom);
    let status_center_y = (status_rect.top + status_rect.bottom) / 2;
    fill_ellipse(
        hdc,
        RECT {
            left: status_rect.left + 2,
            top: status_center_y - 4,
            right: status_rect.left + 10,
            bottom: status_center_y + 4,
        },
        status_dot,
    );
    draw_text(
        hdc,
        status_text,
        RECT {
            left: status_rect.left + 18,
            top: status_rect.top,
            right: status_rect.right,
            bottom: status_rect.bottom,
        },
        status_color,
        12,
        400,
        windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x04 | 0x20),
    );
}
