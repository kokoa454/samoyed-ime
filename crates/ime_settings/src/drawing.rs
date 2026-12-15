use std::ffi::c_void;
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::ptr::null_mut;

use crate::constants::*;
use windows::Win32::Foundation::{COLORREF, E_FAIL, RECT};
use windows::Win32::Graphics::Gdi::{
    AC_SRC_ALPHA, AC_SRC_OVER, AlphaBlend, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, BitBlt,
    CLEARTYPE_QUALITY, CLIP_DEFAULT_PRECIS, CreateCompatibleBitmap, CreateCompatibleDC,
    CreateFontW, CreatePen, CreateSolidBrush, DEFAULT_CHARSET, DEFAULT_PITCH, DIB_RGB_COLORS,
    DeleteDC, DeleteObject, DrawTextW, Ellipse, FillRect, GetDIBits, HDC, HGDIOBJ,
    OUT_DEFAULT_PRECIS, PS_SOLID, RoundRect, SRCCOPY, SelectObject, SetBkMode, SetDIBits,
    SetTextColor, TRANSPARENT,
};
use windows::Win32::UI::Controls::DRAWITEMSTRUCT;
use windows::Win32::UI::WindowsAndMessaging::{SPI_GETWORKAREA, SystemParametersInfoW};
use windows::core::{Result as WinResult, w};

/// 指定したサイズのウィンドウを画面中央へ配置する左上座標を取得する。
///
/// 引数:
/// * `width`: ウィンドウ幅
/// * `height`: ウィンドウ高さ
///
/// 戻り値:
/// * `(i32, i32)`: ウィンドウ左上座標
pub fn centered_window_position(width: i32, height: i32) -> (i32, i32) {
    let mut work_area = RECT::default();
    let result = unsafe {
        SystemParametersInfoW(
            SPI_GETWORKAREA,
            0,
            Some((&mut work_area as *mut RECT).cast::<c_void>()),
            Default::default(),
        )
    };

    if result.is_err() {
        return (0, 0);
    }

    let x = work_area.left + ((work_area.right - work_area.left - width) / 2).max(0);
    let y = work_area.top + ((work_area.bottom - work_area.top - height) / 2).max(0);

    (x, y)
}

#[repr(C)]
/// GDI+ の初期化情報を表す構造体
pub struct GdiplusStartupInput {
    pub version: u32,
    pub debug_event_callback: *mut c_void, // デバッグイベントコールバック関数のポインタ
    pub suppress_background_thread: i32,   // バックグラウンドスレッドの抑制フラグ
    pub suppress_external_codecs: i32,     // 外部コーデックの抑制フラグ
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
    pub fn GdiplusStartup(
        token: *mut usize,
        input: *const GdiplusStartupInput,
        output: *mut c_void,
    ) -> i32;
    pub fn GdiplusShutdown(token: usize);
    pub fn GdipLoadImageFromFile(path: *const u16, image: *mut *mut c_void) -> i32;
    pub fn GdipCreateFromHDC(hdc: *mut c_void, graphics: *mut *mut c_void) -> i32;
    pub fn GdipSetInterpolationMode(graphics: *mut c_void, mode: i32) -> i32;
    pub fn GdipDrawImageRectI(
        graphics: *mut c_void,
        image: *mut c_void,
        x: i32,
        y: i32,
        width: i32,
        height: i32,
    ) -> i32;
    pub fn GdipDeleteGraphics(graphics: *mut c_void) -> i32;
    pub fn GdipDisposeImage(image: *mut c_void) -> i32;
}
/// 楕円を輪郭で描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 描画する矩形
/// * `border`: 輪郭色
/// * `fill`: 塗り色
/// * `border_width`: 輪郭の太さ
pub fn draw_ellipse_outline(
    hdc: HDC,
    rect: RECT,
    border: COLORREF,
    fill: COLORREF,
    border_width: i32,
) {
    draw_shape_antialiased(hdc, rect, |dc, r, scale| {
        let brush = unsafe { CreateSolidBrush(fill) };
        let pen = unsafe { CreatePen(PS_SOLID, border_width * scale, border) };
        let old_brush = unsafe { SelectObject(dc, HGDIOBJ(brush.0)) };
        let old_pen = unsafe { SelectObject(dc, HGDIOBJ(pen.0)) };
        unsafe {
            let _ = Ellipse(dc, r.left, r.top, r.right, r.bottom);
            let _ = SelectObject(dc, old_pen);
            let _ = SelectObject(dc, old_brush);
            let _ = DeleteObject(HGDIOBJ(pen.0));
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    });
}

/// オーナー描画アイテムをメモリDCへ描画してから画面へ一度に転送する。
///
/// 引数:
/// * `item`: 描画するアイテムの情報
/// * `draw`: バッファ用アイテムを受け取る描画処理
pub fn draw_draw_item_buffered<F>(item: &DRAWITEMSTRUCT, draw: F)
where
    F: FnOnce(&DRAWITEMSTRUCT),
{
    let rc = item.rcItem;
    let width = (rc.right - rc.left).max(1);
    let height = (rc.bottom - rc.top).max(1);
    let mem_dc = unsafe { CreateCompatibleDC(Some(item.hDC)) };
    let bitmap = unsafe { CreateCompatibleBitmap(item.hDC, width, height) };
    if mem_dc.0.is_null() || bitmap.0.is_null() {
        draw(item);
        return;
    }

    let old_bitmap = unsafe { SelectObject(mem_dc, HGDIOBJ(bitmap.0)) };
    unsafe {
        let _ = BitBlt(
            mem_dc,
            0,
            0,
            width,
            height,
            Some(item.hDC),
            rc.left,
            rc.top,
            SRCCOPY,
        );
    }
    let mut buffered = *item;
    buffered.hDC = mem_dc;
    buffered.rcItem = RECT {
        left: 0,
        top: 0,
        right: width,
        bottom: height,
    };
    draw(&buffered);
    unsafe {
        let _ = BitBlt(
            item.hDC,
            rc.left,
            rc.top,
            width,
            height,
            Some(mem_dc),
            0,
            0,
            SRCCOPY,
        );
        let _ = SelectObject(mem_dc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(mem_dc);
    }
}

/// 矩形を上下のグラデーションで塗りつぶす。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 塗りつぶす矩形
/// * `top_color`: 上端の色
/// * `bottom_color`: 下端の色
pub fn fill_vertical_gradient(hdc: HDC, rect: RECT, top_color: COLORREF, bottom_color: COLORREF) {
    let height = (rect.bottom - rect.top).max(1);
    let top = top_color.0;
    let bottom = bottom_color.0;
    for y in (rect.top..rect.bottom).step_by(4) {
        let t = (y - rect.top) as f32 / height as f32;
        let channel = |shift: u32| -> u8 {
            let from = ((top >> shift) & 0xFF) as f32;
            let to = ((bottom >> shift) & 0xFF) as f32;
            (from + (to - from) * t).round() as u8
        };
        fill_rect(
            hdc,
            RECT {
                left: rect.left,
                top: y,
                right: rect.right,
                bottom: (y + 4).min(rect.bottom),
            },
            rgb(channel(0), channel(8), channel(16)),
        );
    }
}

/// 矩形を塗りつぶす。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 塗りつぶす矩形
/// * `color`: 塗りつぶす色
pub fn fill_rect(hdc: HDC, rect: RECT, color: COLORREF) {
    let brush = unsafe { CreateSolidBrush(color) };
    unsafe {
        let _ = FillRect(hdc, &rect, brush);
        let _ = DeleteObject(HGDIOBJ(brush.0));
    }
}

/// 図形をスーパーサンプリングでアンチエイリアス描画する。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 描画する矩形
/// * `draw`: スケーリング済みデバイスコンテキストと矩形と倍率を受け取る描画処理
pub fn draw_shape_antialiased<F>(hdc: HDC, rect: RECT, draw: F)
where
    F: FnOnce(HDC, RECT, i32),
{
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    if width <= 0 || height <= 0 {
        return;
    }

    let scale = if width <= 256 && height <= 256 {
        SHAPE_AA_SCALE
    } else {
        1
    };
    if scale == 1 {
        draw(hdc, rect, scale);
        return;
    }

    unsafe {
        let mem_dc = CreateCompatibleDC(Some(hdc));
        if mem_dc.0.is_null() {
            draw(hdc, rect, 1);
            return;
        }
        let bitmap = CreateCompatibleBitmap(hdc, width * scale, height * scale);
        if bitmap.0.is_null() {
            let _ = DeleteDC(mem_dc);
            draw(hdc, rect, 1);
            return;
        }
        let old_bitmap = SelectObject(mem_dc, HGDIOBJ(bitmap.0));

        let scaled_rect = RECT {
            left: 0,
            top: 0,
            right: width * scale,
            bottom: height * scale,
        };
        fill_rect(mem_dc, scaled_rect, rgb(255, 0, 255));
        draw(mem_dc, scaled_rect, scale);

        let mut info = BITMAPINFO::default();
        info.bmiHeader = BITMAPINFOHEADER {
            biSize: size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: width * scale,
            biHeight: -(height * scale),
            biPlanes: 1,
            biBitCount: 32,
            biCompression: 0,
            biSizeImage: 0,
            biXPelsPerMeter: 0,
            biYPelsPerMeter: 0,
            biClrUsed: 0,
            biClrImportant: 0,
        };
        let mut pixels = vec![0u8; (width * scale * height * scale * 4) as usize];
        let copied_lines = GetDIBits(
            mem_dc,
            bitmap,
            0,
            (height * scale) as u32,
            Some(pixels.as_mut_ptr().cast::<c_void>()),
            &mut info,
            DIB_RGB_COLORS,
        );

        if copied_lines > 0 {
            let mut blended = vec![0u8; (width * height * 4) as usize];
            let stride = (width * scale * 4) as usize;
            let samples = (scale * scale) as u32;
            for y in 0..height {
                for x in 0..width {
                    let (mut sum_r, mut sum_g, mut sum_b, mut count) = (0u32, 0u32, 0u32, 0u32);
                    for sy in 0..scale {
                        for sx in 0..scale {
                            let index = ((y * scale + sy) as usize) * stride
                                + ((x * scale + sx) as usize) * 4;
                            let (b, g, r) = (
                                pixels[index] as u32,
                                pixels[index + 1] as u32,
                                pixels[index + 2] as u32,
                            );
                            if !(r == 255 && g == 0 && b == 255) {
                                sum_r += r;
                                sum_g += g;
                                sum_b += b;
                                count += 1;
                            }
                        }
                    }
                    let out_index = ((y * width + x) * 4) as usize;
                    blended[out_index] = (sum_b / samples) as u8;
                    blended[out_index + 1] = (sum_g / samples) as u8;
                    blended[out_index + 2] = (sum_r / samples) as u8;
                    blended[out_index + 3] = (count * 255 / samples) as u8;
                }
            }

            let mut out_info = BITMAPINFO::default();
            out_info.bmiHeader = BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: 0,
                biSizeImage: 0,
                biXPelsPerMeter: 0,
                biYPelsPerMeter: 0,
                biClrUsed: 0,
                biClrImportant: 0,
            };
            let out_dc = CreateCompatibleDC(Some(mem_dc));
            let out_bitmap = CreateCompatibleBitmap(hdc, width, height);
            if !out_dc.0.is_null() && !out_bitmap.0.is_null() {
                let old_out_bitmap = SelectObject(out_dc, HGDIOBJ(out_bitmap.0));
                let _ = SetDIBits(
                    Some(out_dc),
                    out_bitmap,
                    0,
                    height as u32,
                    blended.as_ptr().cast::<c_void>(),
                    &out_info,
                    DIB_RGB_COLORS,
                );
                let blend = BLENDFUNCTION {
                    BlendOp: AC_SRC_OVER as u8,
                    BlendFlags: 0,
                    SourceConstantAlpha: 255,
                    AlphaFormat: AC_SRC_ALPHA as u8,
                };
                let _ = AlphaBlend(
                    hdc, rect.left, rect.top, width, height, out_dc, 0, 0, width, height, blend,
                );
                let _ = SelectObject(out_dc, old_out_bitmap);
                let _ = DeleteObject(HGDIOBJ(out_bitmap.0));
                let _ = DeleteDC(out_dc);
            }
        }

        let _ = SelectObject(mem_dc, old_bitmap);
        let _ = DeleteObject(HGDIOBJ(bitmap.0));
        let _ = DeleteDC(mem_dc);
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
pub fn fill_round_rect(hdc: HDC, rect: RECT, fill: COLORREF, border: COLORREF, radius: i32) {
    draw_shape_antialiased(hdc, rect, |dc, r, scale| {
        let brush = unsafe { CreateSolidBrush(fill) };
        let pen = unsafe { CreatePen(PS_SOLID, scale, border) };
        let old_brush = unsafe { SelectObject(dc, HGDIOBJ(brush.0)) };
        let old_pen = unsafe { SelectObject(dc, HGDIOBJ(pen.0)) };
        unsafe {
            let _ = RoundRect(
                dc,
                r.left,
                r.top,
                r.right,
                r.bottom,
                radius * scale,
                radius * scale,
            );
            let _ = SelectObject(dc, old_pen);
            let _ = SelectObject(dc, old_brush);
            let _ = DeleteObject(HGDIOBJ(pen.0));
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    });
}

/// 2色を補間する。
///
/// 引数:
/// * `from`: 補間元の色
/// * `to`: 補間先の色
/// * `progress`: 進行率 (0.0〜1.0)
///
/// 戻り値:
/// * `COLORREF`: 補間後の色
pub fn lerp_color(from: COLORREF, to: COLORREF, progress: f32) -> COLORREF {
    let t = progress.clamp(0.0, 1.0);
    let channel = |a: u32, b: u32| -> u32 { (a as f32 + (b as f32 - a as f32) * t).round() as u32 };
    let r = channel(from.0 & 0xFF, to.0 & 0xFF);
    let g = channel((from.0 >> 8) & 0xFF, (to.0 >> 8) & 0xFF);
    let b = channel((from.0 >> 16) & 0xFF, (to.0 >> 16) & 0xFF);
    COLORREF(r | (g << 8) | (b << 16))
}

/// 楕円を塗りつぶす。
///
/// 引数:
/// * `hdc`: デバイスコンテキストのハンドル
/// * `rect`: 塗りつぶす楕円の矩形
/// * `fill`: 塗りつぶす色
pub fn fill_ellipse(hdc: HDC, rect: RECT, fill: COLORREF) {
    draw_shape_antialiased(hdc, rect, |dc, r, _scale| {
        let brush = unsafe { CreateSolidBrush(fill) };
        let old_brush = unsafe { SelectObject(dc, HGDIOBJ(brush.0)) };
        let pen = unsafe { CreatePen(PS_SOLID, 0, fill) };
        let old_pen = unsafe { SelectObject(dc, HGDIOBJ(pen.0)) };
        unsafe {
            let _ = Ellipse(dc, r.left, r.top, r.right, r.bottom);
            let _ = SelectObject(dc, old_pen);
            let _ = SelectObject(dc, old_brush);
            let _ = DeleteObject(HGDIOBJ(pen.0));
            let _ = DeleteObject(HGDIOBJ(brush.0));
        }
    });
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
pub fn draw_text(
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

pub fn rgb(red: u8, green: u8, blue: u8) -> COLORREF {
    COLORREF(u32::from(red) | (u32::from(green) << 8) | (u32::from(blue) << 16))
}

pub fn centered_text() -> windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT {
    windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x01 | 0x04 | 0x20)
}

pub fn single_line_text() -> windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT {
    windows::Win32::Graphics::Gdi::DRAW_TEXT_FORMAT(0x20 | 0x8000)
}

/// ブランド画像を表す構造体
pub struct BrandImage {
    pub token: usize,       // GDI+ の初期化トークン
    pub image: *mut c_void, // GDI+ の画像オブジェクト
}
impl BrandImage {
    /// 指定されたパスからブランド画像を読み込む。
    ///
    /// 引数:
    /// * `path`: 画像ファイルのパス
    ///
    /// 戻り値:
    /// * `WinResult<Self>`: 成功した場合は BrandImage のインスタンス、失敗した場合はエラー
    pub fn load(path: &Path) -> WinResult<Self> {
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
    pub fn draw(&self, hdc: HDC, x: i32, y: i32, width: i32, height: i32) -> bool {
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
