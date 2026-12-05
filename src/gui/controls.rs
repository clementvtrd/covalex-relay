use std::ffi::c_void;
use std::io;
use std::ptr::null_mut;

pub(super) type Handle = *mut c_void;
pub(super) const NULL: Handle = null_mut();
const ICON_RESOURCE: *const u16 = 1usize as *const u16;
pub(super) const WM_SIZE: u32 = 0x0005;
pub(super) const WM_DESTROY: u32 = 0x0002;
pub(super) const WM_ERASEBKGND: u32 = 0x0014;
pub(super) const WM_DRAWITEM: u32 = 0x002b;
pub(super) const WM_CTLCOLORSTATIC: u32 = 0x0138;
pub(super) const WM_CTLCOLOREDIT: u32 = 0x0133;
pub(super) const WM_CTLCOLORLISTBOX: u32 = 0x0134;
pub(super) const WM_GETMINMAXINFO: u32 = 0x0024;
pub(super) const WM_CLOSE: u32 = 0x0010;
pub(super) const WM_NCCALCSIZE: u32 = 0x0083;
pub(super) const WM_NCHITTEST: u32 = 0x0084;
pub(super) const WM_COMMAND: u32 = 0x0111;
pub(super) const WM_RESULTS: u32 = 0x8001;
pub(super) const TOPMOST_BUTTON: usize = 100;
pub(super) const ROUTE_BUTTON: usize = 104;
pub(super) const COMPARE_BUTTON: usize = 105;
pub(super) const OBJECTIVES_BUTTON: usize = 111;
pub(super) const MINIMIZE_BUTTON: usize = 117;
pub(super) const CLOSE_BUTTON: usize = 118;
pub(super) const CAPACITY_INPUT: usize = 119;
pub(super) const CAPACITY_BUTTON: usize = 120;
pub(super) const WM_OCR_RESULTS: u32 = 0x8002;

pub(super) const MIN_WINDOW_WIDTH: i32 = 360;
pub(super) const MIN_WINDOW_HEIGHT: i32 = 300;
pub(super) const CONTENT_TOP: i32 = 49;
pub(super) const FORM_CONTENT_TOP: i32 = 150;
const ICON_SIZE: i32 = 27;
const ICON_STEP: i32 = 31;
const TOOLBAR_TOP: i32 = 10;

pub(super) fn drag_grip() -> Rect {
    Rect { left: 12, top: TOOLBAR_TOP, right: 12 + ICON_SIZE, bottom: TOOLBAR_TOP + ICON_SIZE }
}

type WindowProc = unsafe extern "system" fn(Handle, u32, usize, isize) -> isize;

#[repr(C)]
pub(super) struct WindowClass {
    pub style: u32,
    pub procedure: WindowProc,
    pub class_extra: i32,
    pub window_extra: i32,
    pub instance: Handle,
    pub icon: Handle,
    pub cursor: Handle,
    pub background: Handle,
    pub menu_name: *const u16,
    pub class_name: *const u16,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub(super) struct Rect {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[repr(C)]
pub(super) struct SizeLimits {
    reserved: [i32; 2],
    maximum_size: [i32; 2],
    maximum_position: [i32; 2],
    pub minimum_track_size: [i32; 2],
    maximum_track_size: [i32; 2],
}

#[repr(C)]
pub(super) struct Message {
    window: Handle,
    message: u32,
    wparam: usize,
    lparam: isize,
    time: u32,
    x: i32,
    y: i32,
    private: u32,
}

#[link(name = "kernel32")]
extern "system" {
    pub(super) fn GetModuleHandleW(name: *const u16) -> Handle;
    fn GetConsoleProcessList(processes: *mut u32, count: u32) -> u32;
    fn FreeConsole() -> i32;
}

#[link(name = "gdi32")]
extern "system" {
    pub(super) fn GetStockObject(index: i32) -> Handle;
}

#[link(name = "user32")]
extern "system" {
    pub(super) fn RegisterClassW(class: *const WindowClass) -> u16;
    pub(super) fn CreateWindowExW(
        extended_style: u32, class: *const u16, title: *const u16, style: u32,
        x: i32, y: i32, width: i32, height: i32, parent: Handle, menu: Handle,
        instance: Handle, param: Handle,
    ) -> Handle;
    pub(super) fn LoadCursorW(instance: Handle, name: *const u16) -> Handle;
    fn LoadImageW(instance: Handle, name: *const u16, kind: u32, width: i32, height: i32, flags: u32) -> Handle;
    pub(super) fn GetClientRect(window: Handle, rect: *mut Rect) -> i32;
    fn ScreenToClient(window: Handle, point: *mut [i32; 2]) -> i32;
    pub(super) fn MoveWindow(window: Handle, x: i32, y: i32, width: i32, height: i32, repaint: i32) -> i32;
    pub(super) fn ShowWindow(window: Handle, command: i32) -> i32;
    pub(super) fn IsWindowVisible(window: Handle) -> i32;
    pub(super) fn IsIconic(window: Handle) -> i32;
    pub(super) fn DestroyWindow(window: Handle) -> i32;
    pub(super) fn GetMessageW(message: *mut Message, window: Handle, min: u32, max: u32) -> i32;
    pub(super) fn IsDialogMessageW(window: Handle, message: *mut Message) -> i32;
    pub(super) fn TranslateMessage(message: *const Message) -> i32;
    pub(super) fn DispatchMessageW(message: *const Message) -> isize;
    pub(super) fn PostMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> i32;
    pub(super) fn PostQuitMessage(code: i32);
    pub(super) fn DefWindowProcW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn SetWindowTextW(window: Handle, title: *const u16) -> i32;
    fn GetWindowTextLengthW(window: Handle) -> i32;
    fn GetWindowTextW(window: Handle, text: *mut u16, count: i32) -> i32;
    pub(super) fn EnableWindow(window: Handle, enabled: i32) -> i32;
    pub(super) fn SendMessageW(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
    fn SetWindowPos(window: Handle, after: Handle, x: i32, y: i32, width: i32, height: i32, flags: u32) -> i32;
}

pub(super) fn app_icon(size: i32) -> Handle {
    const IMAGE_ICON: u32 = 1;
    const LR_SHARED: u32 = 0x8000;
    // Load the PE's primary icon group. Shared handles are owned by the system.
    unsafe {
        LoadImageW(GetModuleHandleW(std::ptr::null()), ICON_RESOURCE, IMAGE_ICON, size, size, LR_SHARED)
    }
}

pub(super) fn get_text(window: Handle) -> String {
    // Both calls are on the window thread and the allocated buffer includes the terminator.
    unsafe {
        let length = GetWindowTextLengthW(window);
        let mut buffer = vec![0; length as usize + 1];
        let copied = GetWindowTextW(window, buffer.as_mut_ptr(), length + 1);
        String::from_utf16_lossy(&buffer[..copied as usize])
    }
}

pub(super) fn detach_launch_console() {
    let mut processes = [0; 2];
    // Detach only from a console Windows created for this GUI process.
    unsafe {
        if GetConsoleProcessList(processes.as_mut_ptr(), processes.len() as u32) == 1 {
            FreeConsole();
        }
    }
}

pub(super) fn combo_items(window: Handle, items: &[String], selection: Option<usize>) {
    const CB_RESETCONTENT: u32 = 0x014b;
    const CB_ADDSTRING: u32 = 0x0143;
    const CB_SETCURSEL: u32 = 0x014e;
    // Combo boxes copy each string synchronously.
    unsafe {
        SendMessageW(window, CB_RESETCONTENT, 0, 0);
        for item in items {
            SendMessageW(window, CB_ADDSTRING, 0, wide(item).as_ptr() as isize);
        }
        SendMessageW(window, CB_SETCURSEL, selection.unwrap_or(usize::MAX), 0);
    }
}

pub(super) fn combo_selection(window: Handle) -> Option<usize> {
    const CB_GETCURSEL: u32 = 0x0147;
    // The control returns CB_ERR when no row is selected.
    usize::try_from(unsafe { SendMessageW(window, CB_GETCURSEL, 0, 0) }).ok()
}

pub(super) fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16()
        .map(|code| if code == 0 { 0xfffd } else { code })
        .chain([0])
        .collect()
}

pub(super) fn set_text(window: Handle, text: &str) {
    // The UTF-16 buffer is live through the synchronous call.
    unsafe { SetWindowTextW(window, wide(text).as_ptr()) };
}

pub(super) fn create_control(
    parent: Handle, id: usize, class: &str, title: &str, style: u32, extended_style: u32,
) -> io::Result<Handle> {
    const WS_CHILD_VISIBLE: u32 = 0x5000_0000;
    const WM_SETFONT: u32 = 0x0030;
    const DEFAULT_GUI_FONT: i32 = 17;
    // The class and title strings remain valid through CreateWindowExW.
    unsafe {
        let control = CreateWindowExW(
            extended_style, wide(class).as_ptr(), wide(title).as_ptr(),
            WS_CHILD_VISIBLE | style, 0, 0, 0, 0, parent, id as Handle, NULL, NULL,
        );
        if control.is_null() {
            return Err(io::Error::last_os_error());
        }
        SendMessageW(control, WM_SETFONT, GetStockObject(DEFAULT_GUI_FONT) as usize, 1);
        Ok(control)
    }
}

pub(super) fn layout(window: Handle, toolbar: [Handle; 6], actions: [Handle; 3], list: Handle, comparison_open: bool) {
    let [objectives, route, compare, toggle, minimize, close] = toolbar;
    let mut rect = Rect::default();
    // The handles refer to the current window and its child controls.
    unsafe {
        GetClientRect(window, &mut rect);
        let left = drag_grip().right + 7;
        for (index, control) in [objectives, route, compare].into_iter().enumerate() {
            MoveWindow(control, left + index as i32 * ICON_STEP, TOOLBAR_TOP, ICON_SIZE, ICON_SIZE, 1);
        }
        for (index, control) in actions.into_iter().enumerate() {
            MoveWindow(control, left + 3 * ICON_STEP + 8 + index as i32 * ICON_STEP, TOOLBAR_TOP, ICON_SIZE, ICON_SIZE, 1);
        }
        let right = rect.right - 12 - ICON_SIZE - 2 * ICON_STEP;
        for (index, control) in [toggle, minimize, close].into_iter().enumerate() {
            MoveWindow(control, right + index as i32 * ICON_STEP, TOOLBAR_TOP, ICON_SIZE, ICON_SIZE, 1);
        }
        let top = if comparison_open { FORM_CONTENT_TOP } else { CONTENT_TOP };
        MoveWindow(list, 12, top, (rect.right - 32).max(0), (rect.bottom - top - 18).max(0), 1);
    }
}

pub(super) fn resize_grip(bounds: Rect) -> Rect {
    Rect { left: bounds.right - 18, top: bounds.bottom - 17, right: bounds.right - 3, bottom: bounds.bottom - 2 }
}

pub(super) fn layout_capacity(input: Handle, button: Handle) {
    let left = drag_grip().right + 7 + 3 * ICON_STEP + 8;
    unsafe {
        MoveWindow(input, left, TOOLBAR_TOP, 57, ICON_SIZE, 1);
        MoveWindow(button, left + 63, TOOLBAR_TOP, ICON_SIZE, ICON_SIZE, 1);
    }
}

pub(super) fn hit_test_frame(window: Handle, location: isize) -> isize {
    const HTCLIENT: isize = 1;
    const HTCAPTION: isize = 2;
    const HTBOTTOMRIGHT: isize = 17;
    let mut point = [location as i16 as i32, (location >> 16) as i16 as i32];
    let mut bounds = Rect::default();
    // WM_NCHITTEST supplies signed screen coordinates, including on monitors left of the primary.
    unsafe {
        if ScreenToClient(window, &mut point) == 0 || GetClientRect(window, &mut bounds) == 0 {
            return HTCLIENT;
        }
    }
    let [x, y] = point;
    let grip = resize_grip(bounds);
    if (grip.left..grip.right).contains(&x) && (grip.top..grip.bottom).contains(&y) {
        return HTBOTTOMRIGHT;
    }
    let left = x < 6;
    let right = x >= bounds.right - 6;
    let top = y < 5;
    let bottom = y >= bounds.bottom - 6;
    match (left, right, top, bottom) {
        (true, _, true, _) => 13, // HTTOPLEFT
        (_, true, true, _) => 14, // HTTOPRIGHT
        (true, _, _, true) => 16, // HTBOTTOMLEFT
        (_, true, _, true) => HTBOTTOMRIGHT,
        (true, _, _, _) => 10, // HTLEFT
        (_, true, _, _) => 11, // HTRIGHT
        (_, _, true, _) => 12, // HTTOP
        (_, _, _, true) => 15, // HTBOTTOM
        _ if (drag_grip().left..drag_grip().right).contains(&x)
            && (drag_grip().top..drag_grip().bottom).contains(&y) => HTCAPTION,
        _ => HTCLIENT,
    }
}

pub(super) fn refresh_frame(window: Handle) {
    const SWP_FRAMECHANGED_KEEP_POSITION_SIZE_ORDER: u32 = 0x0037;
    // Ask Windows to recalculate the client frame without moving the window.
    unsafe { SetWindowPos(window, NULL, 0, 0, 0, 0, SWP_FRAMECHANGED_KEEP_POSITION_SIZE_ORDER) };
}

pub(super) fn apply_topmost(window: Handle, enabled: bool) -> bool {
    const SWP_NOSIZE_NOMOVE_NOACTIVATE: u32 = 0x0013;
    const HWND_TOPMOST: Handle = -1isize as Handle;
    const HWND_NOTOPMOST: Handle = -2isize as Handle;
    // Update placement without moving, resizing or activating the window.
    unsafe {
        let after = if enabled { HWND_TOPMOST } else { HWND_NOTOPMOST };
        SetWindowPos(window, after, 0, 0, 0, 0, SWP_NOSIZE_NOMOVE_NOACTIVATE) != 0
    }
}
