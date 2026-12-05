use super::controls::*;

#[repr(C)]
struct CommonControls {
    size: u32,
    classes: u32,
}

#[repr(C)]
struct ToolInfo {
    size: u32,
    flags: u32,
    window: Handle,
    id: usize,
    bounds: Rect,
    instance: Handle,
    text: *const u16,
    data: isize,
}

#[link(name = "comctl32")]
extern "system" {
    fn InitCommonControlsEx(controls: *const CommonControls) -> i32;
}

pub(super) struct Tooltips {
    window: Handle,
    _labels: Vec<Vec<u16>>,
}

impl Tooltips {
    pub fn create(owner: Handle, tools: &[(Handle, &str)]) -> Option<Self> {
        const ICC_WIN95_CLASSES: u32 = 0xff;
        const WS_POPUP: u32 = 0x8000_0000;
        const WS_EX_TOPMOST: u32 = 0x0000_0008;
        const TTS_ALWAYSTIP_NOPREFIX: u32 = 3;
        const TTF_IDISHWND_SUBCLASS: u32 = 0x0011;
        const TTM_ADDTOOLW: u32 = 0x0432;
        let init = CommonControls { size: std::mem::size_of::<CommonControls>() as u32, classes: ICC_WIN95_CLASSES };
        // The labels outlive the tooltip HWND and tools belong to its UI thread.
        unsafe {
            if InitCommonControlsEx(&init) == 0 {
                return None;
            }
            let window = CreateWindowExW(
                WS_EX_TOPMOST, wide("tooltips_class32").as_ptr(), std::ptr::null(),
                WS_POPUP | TTS_ALWAYSTIP_NOPREFIX, 0, 0, 0, 0, owner, NULL,
                GetModuleHandleW(std::ptr::null()), NULL,
            );
            if window.is_null() {
                return None;
            }
            let labels: Vec<_> = tools.iter().map(|(_, label)| wide(label)).collect();
            let tooltips = Self { window, _labels: labels };
            for ((control, _), label) in tools.iter().zip(&tooltips._labels) {
                let info = ToolInfo {
                    size: std::mem::size_of::<ToolInfo>() as u32,
                    flags: TTF_IDISHWND_SUBCLASS,
                    window: owner, id: *control as usize,
                    bounds: Rect::default(), instance: NULL, text: label.as_ptr(), data: 0,
                };
                if SendMessageW(window, TTM_ADDTOOLW, 0, &info as *const ToolInfo as isize) == 0 {
                    return None;
                }
            }
            Some(tooltips)
        }
    }

    #[cfg(test)]
    pub fn count(&self) -> isize {
        const TTM_GETTOOLCOUNT: u32 = 0x040d;
        unsafe { SendMessageW(self.window, TTM_GETTOOLCOUNT, 0, 0) }
    }
}

impl Drop for Tooltips {
    fn drop(&mut self) {
        unsafe { DestroyWindow(self.window) };
    }
}
