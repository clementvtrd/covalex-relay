use super::{board::{Line, StopAction}, controls::*};

const WM_MOUSEMOVE: u32 = 0x0200;
const WM_LBUTTONDOWN: u32 = 0x0201;
const WM_LBUTTONUP: u32 = 0x0202;
const WM_MOUSEWHEEL: u32 = 0x020a;
const EM_CHARFROMPOS: u32 = 0x00d7;
const WM_MOUSELEAVE: u32 = 0x02a3;
const EM_FINDTEXTEXW: u32 = 0x047c;
const EM_EXGETSEL: u32 = 0x0434;
const EM_EXSETSEL: u32 = 0x0437;
const EM_SETCHARFORMAT: u32 = 0x0444;
const STRIKEOUT: u32 = 0x0008;
const SCF_SELECTION: usize = 1;
const IDC_HAND: *const u16 = 32649usize as *const u16;

#[derive(Clone, Copy, Default)]
#[repr(C)]
struct Range {
    start: i32,
    end: i32,
}

#[repr(C)]
struct FindText {
    search: Range,
    text: *const u16,
    matched: Range,
}

#[repr(C)]
struct CharFormat {
    size: u32,
    mask: u32,
    effects: u32,
    height: i32,
    offset: i32,
    color: u32,
    charset: u8,
    pitch: u8,
    face: [u16; 32],
}

#[repr(C)]
struct TrackMouse {
    size: u32,
    flags: u32,
    window: Handle,
    hover_time: u32,
}

type SubclassProc = unsafe extern "system" fn(Handle, u32, usize, isize, usize, usize) -> isize;

#[link(name = "comctl32")]
extern "system" {
    fn SetWindowSubclass(window: Handle, procedure: SubclassProc, id: usize, data: usize) -> i32;
    fn DefSubclassProc(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize;
}

#[link(name = "user32")]
extern "system" {
    fn TrackMouseEvent(event: *mut TrackMouse) -> i32;
    fn SetCursor(cursor: Handle) -> Handle;
}

struct StopLink {
    range: Range,
    actions: Vec<StopAction>,
}

#[derive(Default)]
pub(super) struct StopLinks {
    stops: Vec<StopLink>,
    hovered: Option<usize>,
    pressed: Option<usize>,
}

impl StopLinks {
    pub fn from_document(window: Handle, lines: &[Line]) -> Self {
        let mut stops = Vec::new();
        let mut start = 0;
        for line in lines {
            if let Line::Stop(index, name, actions) = line {
                let title = wide(&format!("{index:02}\u{a0}\u{a0}{name}"));
                let mut find = FindText {
                    search: Range { start, end: -1 },
                    text: title.as_ptr(),
                    matched: Range::default(),
                };
                const FR_DOWN_MATCHCASE: usize = 5;
                // Query Rich Edit's actual character offsets in the rendered document.
                if unsafe { SendMessageW(window, EM_FINDTEXTEXW, FR_DOWN_MATCHCASE, &mut find as *mut FindText as isize) } >= 0 {
                    start = find.matched.end;
                    stops.push(StopLink { range: find.matched, actions: actions.clone() });
                }
            }
        }
        Self { stops, ..Self::default() }
    }

    fn at(&self, character: i32) -> Option<usize> {
        self.stops.iter().position(|stop| (stop.range.start..stop.range.end).contains(&character))
    }

    pub fn hover(&mut self, window: Handle, character: Option<i32>) -> bool {
        let next = character.and_then(|index| self.at(index));
        if self.hovered != next {
            if let Some(previous) = self.hovered {
                set_strike(window, self.stops[previous].range, false);
            }
            if let Some(index) = next {
                set_strike(window, self.stops[index].range, true);
            }
            if self.hovered.is_none() && next.is_some() {
                let mut tracking = TrackMouse {
                    size: std::mem::size_of::<TrackMouse>() as u32, flags: 2, window, hover_time: 0,
                };
                unsafe { TrackMouseEvent(&mut tracking) };
            }
            self.hovered = next;
        }
        next.is_some()
    }

    pub fn press(&mut self, character: i32) -> bool {
        self.pressed = self.at(character);
        self.pressed.is_some()
    }

    pub fn release(&mut self, character: i32) -> Option<Vec<StopAction>> {
        let pressed = self.pressed.take()?;
        (self.at(character) == Some(pressed)).then(|| self.stops[pressed].actions.clone())
    }

    pub fn leave(&mut self, window: Handle) {
        self.pressed = None;
        self.hover(window, None);
    }
}

fn set_strike(window: Handle, range: Range, enabled: bool) {
    let mut previous = Range::default();
    let format = char_format(if enabled { STRIKEOUT } else { 0 });
    // Apply only the strikeout bit and restore the user's text selection.
    unsafe {
        SendMessageW(window, EM_EXGETSEL, 0, &mut previous as *mut Range as isize);
        SendMessageW(window, EM_EXSETSEL, 0, &range as *const Range as isize);
        SendMessageW(window, EM_SETCHARFORMAT, SCF_SELECTION, &format as *const CharFormat as isize);
        SendMessageW(window, EM_EXSETSEL, 0, &previous as *const Range as isize);
    }
}

fn char_format(effects: u32) -> CharFormat {
    CharFormat {
        size: std::mem::size_of::<CharFormat>() as u32,
        mask: STRIKEOUT, effects, height: 0, offset: 0, color: 0,
        charset: 0, pitch: 0, face: [0; 32],
    }
}

pub(super) fn attach(window: Handle) -> bool {
    // The control and subclass both live on the UI thread.
    unsafe { SetWindowSubclass(window, on_mouse, 1, 0) != 0 }
}

fn character_at(window: Handle, coordinates: isize) -> i32 {
    let position = [coordinates as i16 as i32, (coordinates >> 16) as i16 as i32];
    unsafe { SendMessageW(window, EM_CHARFROMPOS, 0, position.as_ptr() as isize) as i32 }
}

unsafe extern "system" fn on_mouse(
    window: Handle, message: u32, wparam: usize, lparam: isize, _id: usize, _data: usize,
) -> isize {
    match message {
        WM_MOUSEMOVE => {
            if super::hover_stop(window, character_at(window, lparam)) {
                SetCursor(LoadCursorW(NULL, IDC_HAND));
                return 0;
            }
        }
        WM_LBUTTONDOWN if super::press_stop(character_at(window, lparam)) => return 0,
        WM_LBUTTONUP if super::release_stop(window, character_at(window, lparam)) => return 0,
        WM_MOUSELEAVE | WM_MOUSEWHEEL => super::leave_stop(window),
        _ => {}
    }
    DefSubclassProc(window, message, wparam, lparam)
}

#[cfg(test)]
pub(super) fn test_first_stop_position(window: Handle, links: &StopLinks) -> isize {
    let range = links.stops.first().unwrap().range;
    const EM_POSFROMCHAR: u32 = 0x00d6;
    let mut point = [0i32; 2];
    unsafe { SendMessageW(window, EM_POSFROMCHAR, point.as_mut_ptr() as usize, (range.start + 1) as isize) };
    ((point[0] + 1) as u16 as usize | ((point[1] + 4) as u16 as usize) << 16) as isize
}

#[cfg(test)]
pub(super) fn test_first_stop_is_struck(window: Handle, links: &StopLinks) -> bool {
    let range = links.stops.first().unwrap().range;
    let mut format = char_format(0);
    const EM_GETCHARFORMAT: u32 = 0x043a;
    unsafe {
        SendMessageW(window, EM_EXSETSEL, 0, &range as *const Range as isize);
        SendMessageW(window, EM_GETCHARFORMAT, SCF_SELECTION, &mut format as *mut CharFormat as isize);
    }
    format.effects & STRIKEOUT != 0
}
