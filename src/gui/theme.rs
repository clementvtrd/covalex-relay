use super::{board::Line, controls::*};
use star_citizen_hauling::parser::Operation;
use std::ffi::c_void;
use std::fmt::Write;
use std::io;

const fn rgb(red: u8, green: u8, blue: u8) -> u32 {
    red as u32 | ((green as u32) << 8) | ((blue as u32) << 16)
}

const BACKGROUND: u32 = rgb(6, 14, 23);
const PANEL: u32 = rgb(12, 27, 40);
const RAISED: u32 = rgb(21, 43, 62);
const BORDER: u32 = rgb(47, 78, 99);
const BLUE_EDGE: u32 = rgb(71, 133, 171);
const CYAN: u32 = rgb(140, 216, 255);
const TEXT: u32 = rgb(231, 244, 252);
const MUTED: u32 = rgb(167, 193, 212);
const AMBER: u32 = rgb(255, 213, 147);
const BLUE_TINT: u32 = rgb(24, 56, 76);
const AMBER_TINT: u32 = rgb(63, 46, 39);
// Reserved for the exposed background around the controls.
pub(super) const TRANSPARENT_KEY: u32 = rgb(7, 15, 24);
const DC_BRUSH: i32 = 18;
const NULL_PEN: i32 = 8;
const LOAD_LIBRARY_SEARCH_SYSTEM32: u32 = 0x0800;
const BODY_FACE: &str = "Rajdhani Medium";
const DISPLAY_FACE: &str = "Rajdhani";

pub(super) enum Button {
    Tab(bool),
    Pin(bool),
    Primary,
    Secondary,
}

pub(super) enum Icon {
    Import,
    Objectives,
    Route,
    Compare,
    Pin,
    Minimize,
    Close,
    Capture,
    Clipboard,
    Confirm,
}

#[repr(C)]
pub(super) struct DrawItem {
    control_type: u32,
    control_id: u32,
    item_id: u32,
    item_action: u32,
    item_state: u32,
    window: Handle,
    dc: Handle,
    rect: Rect,
    item_data: usize,
}

#[link(name = "gdi32")]
extern "system" {
    fn CreateFontW(
        height: i32, width: i32, escapement: i32, orientation: i32, weight: i32,
        italic: u32, underline: u32, strike_out: u32, charset: u32, output_precision: u32,
        clip_precision: u32, quality: u32, pitch_and_family: u32, face: *const u16,
    ) -> Handle;
    fn DeleteObject(object: Handle) -> i32;
    fn SelectObject(dc: Handle, object: Handle) -> Handle;
    fn SetDCBrushColor(dc: Handle, color: u32) -> u32;
    fn SetTextColor(dc: Handle, color: u32) -> u32;
    fn SetBkColor(dc: Handle, color: u32) -> u32;
    fn SetBkMode(dc: Handle, mode: i32) -> i32;
    fn Polygon(dc: Handle, points: *const [i32; 2], count: i32) -> i32;
    fn CreatePen(style: i32, width: i32, color: u32) -> Handle;
    fn Polyline(dc: Handle, points: *const [i32; 2], count: i32) -> i32;
    fn AddFontMemResourceEx(data: *const c_void, length: u32, reserved: Handle, count: *mut u32) -> Handle;
    fn RemoveFontMemResourceEx(font: Handle) -> i32;
}

#[link(name = "user32")]
extern "system" {
    fn FillRect(dc: Handle, rect: *const Rect, brush: Handle) -> i32;
    fn FrameRect(dc: Handle, rect: *const Rect, brush: Handle) -> i32;
    fn DrawFocusRect(dc: Handle, rect: *const Rect) -> i32;
    fn DrawTextW(dc: Handle, text: *const u16, count: i32, rect: *mut Rect, format: u32) -> i32;
    fn DrawIconEx(dc: Handle, x: i32, y: i32, icon: Handle, width: i32, height: i32, step: u32, brush: Handle, flags: u32) -> i32;
    pub(super) fn InvalidateRect(window: Handle, rect: *const Rect, erase: i32) -> i32;
    fn SetLayeredWindowAttributes(window: Handle, color_key: u32, alpha: u8, flags: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn LoadLibraryExW(name: *const u16, file: Handle, flags: u32) -> Handle;
    fn FreeLibrary(module: Handle) -> i32;
}

pub(super) struct Theme {
    rich_edit: Handle,
    body_font: Handle,
    fonts: [Handle; 2],
}

impl Theme {
    pub(super) fn load() -> io::Result<Self> {
        // The class is registered by the system Rich Edit library and remains loaded with this theme.
        let rich_edit = unsafe {
            LoadLibraryExW(wide("Msftedit.dll").as_ptr(), NULL, LOAD_LIBRARY_SEARCH_SYSTEM32)
        };
        if rich_edit.is_null() {
            return Err(io::Error::last_os_error());
        }
        let fonts = [
            register_font(include_bytes!("../../assets/fonts/rajdhani/Rajdhani-Medium.ttf")),
            register_font(include_bytes!("../../assets/fonts/rajdhani/Rajdhani-Bold.ttf")),
        ];
        Ok(Self {
            rich_edit,
            body_font: font(if fonts[0].is_null() { "Segoe UI" } else { BODY_FACE }, -17, 400),
            fonts,
        })
    }

    pub(super) fn style(&self, controls: &[Handle], list: Handle) {
        const WM_SETFONT: u32 = 0x0030;
        const EM_SETBKGNDCOLOR: u32 = 0x0443;
        // Fonts and control handles remain valid for the duration of the message loop.
        unsafe {
            if !self.body_font.is_null() {
                for &control in controls {
                    SendMessageW(control, WM_SETFONT, self.body_font as usize, 1);
                }
            }
            SendMessageW(list, EM_SETBKGNDCOLOR, 0, PANEL as isize);
        }
    }
}

impl Drop for Theme {
    fn drop(&mut self) {
        // These are GDI and module handles owned by this theme.
        unsafe {
            DeleteObject(self.body_font);
            for font in self.fonts {
                if !font.is_null() {
                    RemoveFontMemResourceEx(font);
                }
            }
            FreeLibrary(self.rich_edit);
        }
    }
}

fn register_font(data: &'static [u8]) -> Handle {
    let mut count = 0;
    // The font is embedded in the binary and registered only in this process.
    unsafe { AddFontMemResourceEx(data.as_ptr().cast(), data.len() as u32, NULL, &mut count) }
}

fn font(face: &str, height: i32, weight: i32) -> Handle {
    // The face name is NUL terminated and remains alive for the call.
    unsafe { CreateFontW(height, 0, 0, 0, weight, 0, 0, 0, 1, 0, 0, 5, 0, wide(face).as_ptr()) }
}

unsafe fn bevel(dc: Handle, rect: Rect, cut: i32, color: u32) {
    let cut = cut.min((rect.right - rect.left) / 2).min((rect.bottom - rect.top) / 2);
    if cut <= 0 {
        return;
    }
    let Rect { left, top, right, bottom } = rect;
    let vertices = [
        [left + cut, top], [right, top], [right, bottom - cut],
        [right - cut, bottom], [left, bottom], [left, top + cut],
    ];
    let brush = SelectObject(dc, GetStockObject(DC_BRUSH));
    let pen = SelectObject(dc, GetStockObject(NULL_PEN));
    SetDCBrushColor(dc, color);
    Polygon(dc, vertices.as_ptr(), vertices.len() as i32);
    SelectObject(dc, pen);
    SelectObject(dc, brush);
}

pub(super) fn paint_background(window: Handle, dc: Handle, comparison_open: bool) {
    let mut bounds = Rect::default();
    // The DC is supplied by WM_ERASEBKGND for the window's current client area.
    unsafe {
        GetClientRect(window, &mut bounds);
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(dc, TRANSPARENT_KEY);
        FillRect(dc, &bounds, brush);
        let drag = drag_grip();
        bevel(dc, drag, 5, BORDER);
        bevel(dc, Rect { left: drag.left + 1, top: drag.top + 1, right: drag.right - 1, bottom: drag.bottom - 1 }, 4, PANEL);
        const DI_NORMAL: u32 = 3;
        let icon = app_icon(24);
        DrawIconEx(dc, drag.left + 2, drag.top + 2, icon, 23, 23, 0, NULL, DI_NORMAL);
        let content_top = if comparison_open { FORM_CONTENT_TOP } else { CONTENT_TOP };
        let frame = Rect { left: 10, top: content_top - 2, right: bounds.right - 18, bottom: bounds.bottom - 16 };
        SetDCBrushColor(dc, BORDER);
        FrameRect(dc, &frame, brush);
        SetDCBrushColor(dc, BLUE_EDGE);
        FillRect(dc, &Rect { right: (frame.left + 68).min(frame.right), bottom: frame.top + 1, ..frame }, brush);
        FillRect(dc, &Rect { left: (frame.right - 68).max(frame.left), top: frame.bottom - 1, ..frame }, brush);
        let grip = resize_grip(bounds);
        bevel(dc, grip, 4, PANEL);
        SetDCBrushColor(dc, BLUE_EDGE);
        for offset in [4, 8] {
            let corner = Rect { left: grip.right - offset, top: grip.bottom - offset, right: grip.right - offset + 2, bottom: grip.bottom - offset + 2 };
            FillRect(dc, &corner, brush);
        }
    }
}

pub(super) fn static_brush(dc: Handle) -> Handle {
    // The DC belongs to the static control's current paint operation.
    unsafe {
        SetBkMode(dc, 1);
        SetTextColor(dc, MUTED);
        SetBkColor(dc, PANEL);
        SetDCBrushColor(dc, PANEL);
        GetStockObject(DC_BRUSH)
    }
}

pub(super) fn input_brush(dc: Handle) -> Handle {
    // The control borrows this system brush for its paint operation.
    unsafe {
        SetTextColor(dc, TEXT);
        SetBkColor(dc, RAISED);
        SetDCBrushColor(dc, RAISED);
        GetStockObject(DC_BRUSH)
    }
}

pub(super) fn toggle_label(enabled: bool) -> &'static str {
    if enabled { "Épinglé" } else { "Épingler" }
}

pub(super) fn initialize_transparency(window: Handle) -> io::Result<()> {
    const LWA_COLORKEY: u32 = 1;
    // The top-level HWND was created with WS_EX_LAYERED.
    if unsafe { SetLayeredWindowAttributes(window, TRANSPARENT_KEY, 255, LWA_COLORKEY) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}

pub(super) fn paint_button(item: &DrawItem, icon: Icon, kind: Button) {
    const ODS_SELECTED: u32 = 0x0001;
    const ODS_DISABLED: u32 = 0x0004;
    let active_tab = matches!(kind, Button::Tab(true));
    let (mut fill, mut text, frame) = match kind {
        Button::Tab(true) => (BLUE_TINT, CYAN, BLUE_EDGE),
        Button::Tab(false) => (PANEL, MUTED, BORDER),
        Button::Pin(true) => (PANEL, CYAN, BORDER),
        Button::Pin(false) => (PANEL, MUTED, BORDER),
        Button::Primary => (CYAN, BACKGROUND, CYAN),
        Button::Secondary => (RAISED, TEXT, BORDER),
    };
    if item.item_state & ODS_DISABLED != 0 {
        fill = PANEL;
        text = MUTED;
    } else if item.item_state & ODS_SELECTED != 0 {
        fill = if matches!(kind, Button::Primary) { rgb(180, 232, 255) } else { BORDER };
    }
    // DRAWITEMSTRUCT supplies a borrowed DC and rectangle valid during this notification.
    unsafe {
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(item.dc, TRANSPARENT_KEY);
        FillRect(item.dc, &item.rect, brush);
        bevel(item.dc, item.rect, 5, if item.item_state & ODS_DISABLED != 0 { BORDER } else { frame });
        let inside = Rect { left: item.rect.left + 1, top: item.rect.top + 1, right: item.rect.right - 1, bottom: item.rect.bottom - 1 };
        bevel(item.dc, inside, 4, fill);
        if active_tab {
            let underline = Rect { left: inside.left, right: inside.right - 5, top: inside.bottom - 2, bottom: inside.bottom };
            SetDCBrushColor(item.dc, CYAN);
            FillRect(item.dc, &underline, brush);
        }
        draw_icon(item, icon, text);
        if item.item_state & 0x0010 != 0 {
            DrawFocusRect(item.dc, &inside);
        }
    }
}

unsafe fn draw_icon(item: &DrawItem, icon: Icon, color: u32) {
    let paths: &[&[[i32; 2]]] = match icon {
        Icon::Objectives => &[
            &[[1, 3], [3, 3]], &[[6, 3], [14, 3]],
            &[[1, 8], [3, 8]], &[[6, 8], [14, 8]],
            &[[1, 13], [3, 13]], &[[6, 13], [14, 13]],
        ],
        Icon::Route => &[
            &[[2, 4], [2, 7], [12, 7], [12, 12]],
            &[[2, 1], [4, 3], [2, 5], [0, 3], [2, 1]],
            &[[12, 10], [14, 12], [12, 14], [10, 12], [12, 10]],
        ],
        Icon::Compare => &[
            &[[1, 5], [1, 1], [5, 1]], &[[10, 1], [14, 1], [14, 5]],
            &[[14, 10], [14, 14], [10, 14]], &[[5, 14], [1, 14], [1, 10]],
            &[[4, 7], [11, 7]], &[[4, 10], [8, 10]],
        ],
        Icon::Pin => &[
            &[[5, 2], [12, 2], [10, 5], [10, 7], [13, 10], [3, 10], [6, 7], [6, 5], [5, 2]],
            &[[8, 10], [8, 15]],
        ],
        Icon::Minimize => &[&[[2, 10], [13, 10]]],
        Icon::Close => &[&[[3, 3], [12, 12]], &[[12, 3], [3, 12]]],
        Icon::Capture => &[
            &[[1, 4], [5, 4], [6, 2], [10, 2], [11, 4], [14, 4], [14, 13], [1, 13], [1, 4]],
            &[[6, 7], [10, 7], [10, 10], [6, 10], [6, 7]],
        ],
        Icon::Clipboard => &[
            &[[6, 3], [3, 3], [3, 14], [12, 14], [12, 3], [10, 3]],
            &[[6, 1], [10, 1], [10, 5], [6, 5], [6, 1]],
            &[[5, 10], [7, 8], [9, 10], [11, 7]],
        ],
        Icon::Confirm => &[&[[2, 8], [6, 12], [14, 3]]],
        Icon::Import => &[&[[3, 8], [13, 8]], &[[8, 3], [8, 13]]],
    };
    let pen = CreatePen(0, 2, color);
    if pen.is_null() {
        return;
    }
    let x = (item.rect.left + item.rect.right - 15) / 2;
    let y = (item.rect.top + item.rect.bottom - 15) / 2;
    let old = SelectObject(item.dc, pen);
    for path in paths {
        let points: Vec<_> = path.iter().map(|&[dx, dy]| [x + dx, y + dy]).collect();
        Polyline(item.dc, points.as_ptr(), points.len() as i32);
    }
    SelectObject(item.dc, old);
    DeleteObject(pen);
}

pub(super) fn paint_combo(item: &DrawItem) {
    const CB_GETLBTEXTLEN: u32 = 0x0149;
    const CB_GETLBTEXT: u32 = 0x0148;
    const ODS_SELECTED: u32 = 0x0001;
    const ODS_DISABLED: u32 = 0x0004;
    // An empty combo box sends an item ID of -1. Its frame still needs painting.
    unsafe {
        let brush = GetStockObject(DC_BRUSH);
        SetDCBrushColor(item.dc, if item.item_state & ODS_SELECTED != 0 { BLUE_TINT } else { RAISED });
        FillRect(item.dc, &item.rect, brush);
        if item.item_id == u32::MAX {
            return;
        }
        let index = item.item_id as usize;
        let length = SendMessageW(item.window, CB_GETLBTEXTLEN, index, 0);
        if length < 0 {
            return;
        }
        let mut label = vec![0u16; length as usize + 1];
        if SendMessageW(item.window, CB_GETLBTEXT, index, label.as_mut_ptr() as isize) >= 0 {
            let color = if item.item_state & ODS_DISABLED != 0 { MUTED } else { TEXT };
            paint_draw_text(item, label.as_ptr(), color, false);
        }
    }
}

unsafe fn paint_draw_text(item: &DrawItem, label: *const u16, text: u32, centered: bool) {
    const ODS_FOCUS: u32 = 0x0010;
    const WM_GETFONT: u32 = 0x0031;
    const DT_SINGLELINE_VCENTER_END_ELLIPSIS: u32 = 0x8024;
        SetBkMode(item.dc, 1);
        SetTextColor(item.dc, text);
        let font = SendMessageW(item.window, WM_GETFONT, 0, 0) as Handle;
        let previous = if font.is_null() { NULL } else { SelectObject(item.dc, font) };
        let mut rect = Rect { left: item.rect.left + 8, right: item.rect.right - 8, ..item.rect };
        DrawTextW(item.dc, label, -1, &mut rect, DT_SINGLELINE_VCENTER_END_ELLIPSIS | u32::from(centered));
        if !previous.is_null() {
            SelectObject(item.dc, previous);
        }
        if item.item_state & ODS_FOCUS != 0 {
            let focus = Rect { left: item.rect.left + 3, top: item.rect.top + 3, right: item.rect.right - 3, bottom: item.rect.bottom - 4 };
            DrawFocusRect(item.dc, &focus);
        }
}

pub(super) fn set_board(window: Handle, lines: &[Line]) {
    render_board(window, lines, true);
}

pub(super) fn set_board_at_top(window: Handle, lines: &[Line]) {
    render_board(window, lines, false);
}

fn render_board(window: Handle, lines: &[Line], preserve_scroll: bool) {
    const EM_SETTEXTEX: u32 = 0x0461;
    const EM_GETSCROLLPOS: u32 = 0x04dd;
    const EM_SETSCROLLPOS: u32 = 0x04de;
    #[repr(C)]
    struct SetTextEx { flags: u32, code_page: u32 }
    let options = SetTextEx { flags: 0, code_page: 0 };
    let mut scroll = [0i32; 2];
    let mut document = format!(
        r"{{\rtf1\ansi\uc1{{\fonttbl{{\f0 {BODY_FACE};}}{{\f1 {DISPLAY_FACE};}}}}{{\colortbl;"
    );
    for color in [TEXT, CYAN, AMBER, MUTED, BLUE_TINT, AMBER_TINT] {
        let _ = write!(document, "\\red{}\\green{}\\blue{};", color & 255, (color >> 8) & 255, color >> 16);
    }
    document.push_str(r"}\f0 ");
    for line in lines {
        match line {
            Line::Status(status) => {
                document.push_str(r"\pard\f0\li300\ri280\sb155\sa40\fs21\cf2 ");
                escape_rtf(&mut document, status);
                document.push_str(r"\par ");
            }
            Line::Lead(title, detail) => {
                document.push_str(r"\pard\f1\li300\ri280\sb110\sa45\fs36\cf1\b ");
                escape_rtf(&mut document, title);
                document.push_str(r"\b0\par\pard\f0\li300\ri280\sb0\sa215\fs23\cf4 ");
                escape_rtf(&mut document, detail);
                document.push_str(r"\par ");
            }
            Line::Place(name) => {
                document.push_str(r"\pard\f1\li300\ri280\sb85\sa95\fs29\cf1\b ");
                escape_rtf(&mut document, name);
                document.push_str(r"\b0\par ");
            }
            Line::Stop(index, name, _) => {
                document.push_str(r"\pard\f1\li300\ri280\sb95\sa95\fs22\cf2\highlight5\b ");
                let _ = write!(document, "{index:02}");
                document.push_str(r"\highlight0\fs25\cf1\~\~");
                escape_rtf(&mut document, name);
                document.push_str(r"\b0\par ");
            }
            Line::Objective(operation, name, reference) => {
                document.push_str(r"\pard\f1\li1490\fi-1190\ri280\tx1490\sb40\sa100\fs19 ");
                document.push_str(match operation {
                    Operation::Pickup => r"\cf2\highlight5\b  RETRAIT ",
                    Operation::Dropoff => r"\cf3\highlight6\b  D\u201?P\u212?T ",
                });
                document.push_str(r"\b0\highlight0\tab\f0\cf1\fs24 ");
                escape_rtf(&mut document, name);
                if let Some(reference) = reference {
                    document.push_str(r"\cf4\fs20\~\~[");
                    escape_rtf(&mut document, reference);
                    document.push(']');
                }
                document.push_str(r"\par ");
            }
            Line::Detail(text) => {
                document.push_str(r"\pard\f0\li300\ri280\sb40\sa80\fs22\cf4 ");
                escape_rtf(&mut document, text);
                document.push_str(r"\par ");
            }
            Line::Gap => document.push_str(r"\pard\li300\ri280\sb0\sa0\fs12\par "),
        }
    }
    document.push_str("}\0");
    // The ASCII RTF document and parameter buffers remain live for these synchronous calls.
    unsafe {
        if preserve_scroll {
            SendMessageW(window, EM_GETSCROLLPOS, 0, scroll.as_mut_ptr() as isize);
        }
        SendMessageW(window, EM_SETTEXTEX, &options as *const SetTextEx as usize, document.as_ptr() as isize);
        SendMessageW(window, EM_SETSCROLLPOS, 0, scroll.as_ptr() as isize);
    }
}

fn escape_rtf(document: &mut String, text: &str) {
    for unit in text.encode_utf16() {
        match unit {
            0x5c | 0x7b | 0x7d => {
                document.push('\\');
                document.push(char::from(unit as u8));
            }
            0x20..=0x7e => document.push(char::from(unit as u8)),
            _ => { let _ = write!(document, "\\u{}?", unit as i16); }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "gdi32")]
    extern "system" {
        fn CreateCompatibleDC(dc: Handle) -> Handle;
        fn DeleteDC(dc: Handle) -> i32;
        fn GetTextFaceW(dc: Handle, count: i32, face: *mut u16) -> i32;
        fn GetGlyphIndicesW(dc: Handle, text: *const u16, count: i32, glyphs: *mut u16, flags: u32) -> u32;
    }

    #[test]
    fn windows_selects_both_embedded_faces_with_french_glyphs() {
        let theme = Theme::load().unwrap();
        assert!(theme.fonts.iter().all(|handle| !handle.is_null()));
        let display = font(DISPLAY_FACE, -24, 700);
        let sample: Vec<u16> = "Dépôt à Éverus · Soute vérifiée".encode_utf16().collect();
        // A memory DC verifies realized fonts and glyphs without opening a window.
        unsafe {
            let dc = CreateCompatibleDC(NULL);
            assert!(!dc.is_null());
            for (handle, expected) in [(theme.body_font, BODY_FACE), (display, DISPLAY_FACE)] {
                let previous = SelectObject(dc, handle);
                let mut face = [0; 32];
                assert!(GetTextFaceW(dc, 32, face.as_mut_ptr()) > 0);
                let length = face.iter().position(|&unit| unit == 0).unwrap();
                assert_eq!(String::from_utf16_lossy(&face[..length]), expected);
                let mut glyphs = vec![0; sample.len()];
                let count = GetGlyphIndicesW(dc, sample.as_ptr(), sample.len() as i32, glyphs.as_mut_ptr(), 1);
                assert_eq!(count as usize, sample.len());
                assert!(!glyphs.contains(&0xffff));
                SelectObject(dc, previous);
            }
            DeleteDC(dc);
            DeleteObject(display);
        }
    }
}
