mod board;
mod comparison;
mod controls;
mod log_picker;
mod stop_links;
mod theme;
mod tooltips;

use self::{board::Board, controls::*};
use self::comparison::{Capture, Comparison, Reading, Source, CLIPBOARD_BUTTON, CONFIRM_BUTTON, IMPORT_BUTTON, MISSION_COMBO, OBJECTIVE_COMBO, SCAN_BUTTON};
use self::theme::Theme;
use star_citizen_hauling::{parser::Operation, places::{save_location_correction, Location}, watch::{follow, Event, HistoricalContract}};
use std::cell::RefCell;
use std::collections::BTreeMap;
use std::io;
use std::mem::MaybeUninit;
use std::path::Path;
use std::ptr::null;
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};

struct Ui {
    toggle: Handle,
    minimize: Handle,
    close: Handle,
    objectives: Handle,
    route: Handle,
    compare: Handle,
    capacity_input: Handle,
    capacity_button: Handle,
    list: Handle,
    comparison: Comparison,
    form: comparison::Controls,
    _tooltips: Option<tooltips::Tooltips>,
    stop_links: stop_links::StopLinks,
    ocr_sender: Sender<io::Result<Capture>>,
    ocr_results: Receiver<io::Result<Capture>>,
    pending_scan: Option<Acceptance>,
    active_scan: Option<Acceptance>,
    mission_readings: BTreeMap<String, Vec<Reading>>,
    mission_titles: BTreeMap<String, String>,
    history: Vec<HistoricalContract>,
    latest_auto: Option<String>,
    capture_hid_window: bool,
    discard_manual_scan: bool,
    board: Board,
    events: Receiver<io::Result<Event>>,
    topmost: bool,
    view: View,
}

struct Acceptance {
    mission: String,
    title: String,
    received: Instant,
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum View {
    Objectives,
    Route,
    Compare,
}

impl Ui {
    fn content(&self) -> Vec<board::Line> {
        let mut lines = vec![board::Line::Status(self.board.status_line())];
        if self.view != View::Compare && self.latest_auto.is_some() {
            lines.push(board::Line::Detail("Lecture du mobiGlas disponible dans Comparer.".into()));
        }
        lines.extend(match self.view {
            View::Compare => self.comparison.content(&self.board),
            View::Route => self.board.route_content(),
            View::Objectives => self.board.content(),
        });
        lines
    }

    fn select_mission(&mut self, mission: Option<String>) {
        self.comparison.import = None;
        let historical = mission.as_ref().and_then(|id| self.history.iter().find(|entry| &entry.mission == id));
        self.comparison.historical = historical.is_some();
        self.comparison.targets = if let Some(entry) = historical {
            entry.objectives.iter().map(|entry| (entry.objective.clone(), entry.location.clone())).collect()
        } else {
            mission.as_deref().map_or_else(Vec::new, |id| self.board.targets(id))
        };
        self.comparison.objective = (self.comparison.targets.len() == 1).then_some(0);
        self.comparison.mission = mission;
        if let Some((id, readings)) = self.comparison.mission.as_ref().and_then(|id| {
            self.mission_readings.get(id).map(|readings| (id, readings))
        }) {
            self.comparison.readings = readings.clone();
            let mut dropoffs = self.comparison.targets.iter().enumerate()
                .filter(|(_, (objective, _))| objective.operation == Operation::Dropoff);
            if let Some((index, _)) = dropoffs.next().filter(|_| dropoffs.next().is_none()) {
                self.comparison.objective = Some(index);
            }
            self.comparison.readings_for = Some(id.clone());
            self.comparison.notice = Some("Lecture du contrat sélectionné · vérifie le lieu avant de confirmer.".into());
        } else if self.comparison.readings_for.is_some() && self.comparison.readings_for != self.comparison.mission {
            self.comparison.readings.clear();
            self.comparison.readings_for = None;
            self.comparison.notice = None;
        } else if !self.comparison.readings.is_empty() {
            self.comparison.readings_for = self.comparison.mission.clone();
        }
    }

    fn toolbar(&self) -> [Handle; 6] {
        [self.objectives, self.route, self.compare, self.toggle, self.minimize, self.close]
    }

    fn sync_comparison(&mut self) {
        self.sync_missions();
        if self.comparison.historical {
            if self.comparison.mission.as_ref().is_some_and(|id| self.history.iter().any(|entry| &entry.mission == id)) {
                return;
            }
            self.select_mission(None);
        }
        if let Some(mission) = &self.comparison.mission {
            let selected = self.comparison.target().map(|(objective, _)| objective.objective_id.clone());
            self.comparison.targets = self.board.targets(mission);
            self.comparison.objective = selected.and_then(|id| {
                self.comparison.targets.iter().position(|(objective, _)| objective.objective_id == id)
            });
        } else if let [(mission, _)] = self.board.missions().as_slice() {
            self.select_mission(Some(mission.clone()));
        }
    }

    fn sync_missions(&mut self) {
        self.comparison.missions = self.board.missions();
        self.comparison.missions.extend(self.history.iter().filter_map(|entry| {
            let objective = &entry.objectives.first()?.objective;
            let label = entry.title.as_deref().unwrap_or_else(|| self.board.cargo_label(objective));
            let short: String = entry.mission.chars().take(8).collect();
            Some((entry.mission.clone(), format!("Journal · [{short}] {label}")))
        }).take(10));
    }
}

thread_local! {
    static UI: RefCell<Option<Ui>> = const { RefCell::new(None) };
}

pub(crate) fn run_with_picker() -> io::Result<()> {
    if let Some(path) = log_picker::pick()? {
        run(&path)?;
    }
    Ok(())
}

pub(crate) fn run(path: &Path) -> io::Result<()> {
    let theme = Theme::load()?;
    let window = create_window()?;
    let (sender, events) = mpsc::channel();
    let board = Board::with_resources(crate::resources::Resources::for_log(path));
    if let Err(error) = install_controls(window, events, &theme, board) {
        // The window belongs to this thread and has not been shown.
        unsafe { DestroyWindow(window) };
        return Err(error);
    }
    let path = path.to_owned();
    // Send only the numeric HWND to the worker. All control updates run on the UI thread.
    let address = window as usize;
    std::thread::Builder::new().name("game-log".into()).spawn(move || {
        let notify = |event| {
            sender.send(event).map_err(|_| io::ErrorKind::BrokenPipe)?;
            // Posting a message is the Win32 cross-thread notification mechanism.
            if unsafe { PostMessageW(address as Handle, WM_RESULTS, 0, 0) } == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(())
        };
        if let Err(error) = follow(&path, |event| notify(Ok(event))) {
            let _ = notify(Err(error));
        }
    })?;

    detach_launch_console();
    const SW_SHOWNOACTIVATE: i32 = 4;
    // The local message pump owns the window until it is closed.
    unsafe {
        ShowWindow(window, SW_SHOWNOACTIVATE);
        loop {
            let mut message = MaybeUninit::uninit();
            match GetMessageW(message.as_mut_ptr(), NULL, 0, 0) {
                -1 => return Err(io::Error::last_os_error()),
                0 => return Ok(()),
                _ => {
                    let mut message = message.assume_init();
                    if IsDialogMessageW(window, &mut message) == 0 {
                        TranslateMessage(&message);
                        DispatchMessageW(&message);
                    }
                }
            }
        }
    }
}

fn create_window() -> io::Result<Handle> {
    const WS_EX_TOPMOST: u32 = 0x0000_0008;
    const WS_EX_LAYERED: u32 = 0x0008_0000;
    const WS_OVERLAPPED_RESIZABLE_MINIMIZABLE: u32 = 0x00ce_0000;
    const IDC_ARROW: *const u16 = 32512usize as *const u16;
    const CW_USEDEFAULT: i32 = i32::MIN;
    let class_name = wide("CovalexRelayWindow");
    let title = wide("Covalex Relay");
    // The strings and class descriptor remain alive until both Win32 calls return.
    unsafe {
        let instance = GetModuleHandleW(null());
        let class = WindowClass {
            style: 0x0003, // Redraw the full client area after a height or width change.
            procedure: window_proc,
            class_extra: 0,
            window_extra: 0,
            instance,
            icon: app_icon(32),
            cursor: LoadCursorW(NULL, IDC_ARROW),
            background: NULL,
            menu_name: null(),
            class_name: class_name.as_ptr(),
        };
        if RegisterClassW(&class) == 0 {
            return Err(io::Error::last_os_error());
        }
        let window = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_LAYERED, class_name.as_ptr(), title.as_ptr(), WS_OVERLAPPED_RESIZABLE_MINIMIZABLE,
            CW_USEDEFAULT, CW_USEDEFAULT, 460, 390, NULL, NULL, instance, NULL,
        );
        if window.is_null() {
            return Err(io::Error::last_os_error());
        }
        if let Err(error) = theme::initialize_transparency(window) {
            DestroyWindow(window);
            return Err(error);
        }
        refresh_frame(window);
        Ok(window)
    }
}

fn install_controls(window: Handle, events: Receiver<io::Result<Event>>, theme: &Theme, board: Board) -> io::Result<()> {
    const WS_TABSTOP: u32 = 0x0001_0000;
    const BS_OWNERDRAW: u32 = 0x000b;
    const WS_VSCROLL: u32 = 0x0020_0000;
    const ES_MULTILINE_AUTOVSCROLL_READONLY: u32 = 0x0844;
    let toggle = create_control(
        window, TOPMOST_BUTTON, "BUTTON", theme::toggle_label(true), WS_TABSTOP | BS_OWNERDRAW, 0,
    )?;
    let minimize = create_control(
        window, MINIMIZE_BUTTON, "BUTTON", "Réduire", WS_TABSTOP | BS_OWNERDRAW, 0,
    )?;
    let close = create_control(
        window, CLOSE_BUTTON, "BUTTON", "Fermer", WS_TABSTOP | BS_OWNERDRAW, 0,
    )?;
    let list = create_control(
        window, 102, "RICHEDIT50W", "",
        WS_TABSTOP | WS_VSCROLL | ES_MULTILINE_AUTOVSCROLL_READONLY, 0,
    )?;
    if !stop_links::attach(list) {
        return Err(io::Error::other("Impossible d’activer les arrêts interactifs."));
    }
    let objectives = create_control(
        window, OBJECTIVES_BUTTON, "BUTTON", "Objectifs", WS_TABSTOP | BS_OWNERDRAW, 0,
    )?;
    let route = create_control(
        window, ROUTE_BUTTON, "BUTTON", "Itinéraire", WS_TABSTOP | BS_OWNERDRAW, 0,
    )?;
    let compare = create_control(
        window, COMPARE_BUTTON, "BUTTON", "Comparer", WS_TABSTOP | BS_OWNERDRAW, 0,
    )?;
    const WS_BORDER: u32 = 0x0080_0000;
    const ES_NUMBER: u32 = 0x2000;
    const EM_SETCUEBANNER: u32 = 0x1501;
    const EM_SETLIMITTEXT: u32 = 0x00c5;
    let capacity_input = create_control(window, CAPACITY_INPUT, "EDIT", "", WS_TABSTOP | WS_BORDER | ES_NUMBER, 0)?;
    let capacity_button = create_control(
        window, CAPACITY_BUTTON, "BUTTON", "Appliquer la capacité de soute", WS_TABSTOP | BS_OWNERDRAW, 0,
    )?;
    unsafe {
        SendMessageW(capacity_input, EM_SETCUEBANNER, 1, wide("SCU max").as_ptr() as isize);
        SendMessageW(capacity_input, EM_SETLIMITTEXT, 10, 0);
        ShowWindow(capacity_input, 0);
        ShowWindow(capacity_button, 0);
    }
    if let Some(capacity) = board.capacity {
        set_text(capacity_input, &capacity.to_string());
    }
    layout_capacity(capacity_input, capacity_button);
    let form = comparison::Controls::create(window)?;
    form.show(false);
    let tips = tooltips::Tooltips::create(window, &[
        (objectives, "Objectifs"), (route, "Itinéraire"), (compare, "Comparer avec le mobiGlas"),
        (toggle, "Activer ou désactiver le premier plan"), (minimize, "Réduire"), (close, "Fermer"),
        (form.scan, comparison::SCAN_LABEL), (form.clipboard, comparison::CLIPBOARD_LABEL),
        (form.confirm, "Confirmer le lieu"),
        (form.import, comparison::IMPORT_LABEL),
        (capacity_input, "Capacité totale de la soute en SCU"),
        (capacity_button, "Appliquer la capacité (vide ou 0 pour désactiver)"),
    ]);
    let (ocr_sender, ocr_results) = mpsc::channel();
    let buttons: Vec<_> = [toggle, minimize, close, objectives, route, compare, capacity_input, capacity_button]
        .into_iter().chain(form.fields()).collect();
    theme.style(&buttons, list);
    layout(window, [objectives, route, compare, toggle, minimize, close], form.actions(), list, false);
    UI.with(|ui| *ui.borrow_mut() = Some(Ui {
        toggle, minimize, close, objectives, route, compare, capacity_input, capacity_button,
        list, board, events, _tooltips: tips,
        stop_links: stop_links::StopLinks::default(),
        topmost: true, view: View::Objectives,
        comparison: Comparison::default(), form, ocr_sender, ocr_results,
        pending_scan: None, active_scan: None, mission_readings: BTreeMap::new(),
        mission_titles: BTreeMap::new(),
        history: Vec::new(),
        latest_auto: None, capture_hid_window: false,
        discard_manual_scan: false,
    }));
    let lines = UI.with(|ui| ui.borrow().as_ref().unwrap().content());
    render_list(list, &lines, true);
    Ok(())
}

fn render_list(list: Handle, lines: &[board::Line], preserve_scroll: bool) {
    if preserve_scroll {
        theme::set_board(list, lines);
    } else {
        theme::set_board_at_top(list, lines);
    }
    let links = stop_links::StopLinks::from_document(list, lines);
    UI.with(|ui| {
        if let Some(ui) = ui.borrow_mut().as_mut() {
            ui.stop_links = links;
        }
    });
}

fn hover_stop(list: Handle, character: i32) -> bool {
    UI.with(|ui| ui.borrow_mut().as_mut().is_some_and(|ui| {
        ui.stop_links.hover(list, Some(character))
    }))
}

fn press_stop(character: i32) -> bool {
    UI.with(|ui| ui.borrow_mut().as_mut().is_some_and(|ui| ui.stop_links.press(character)))
}

fn release_stop(list: Handle, character: i32) -> bool {
    let lines = UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let ui = ui.as_mut()?;
        let actions = ui.stop_links.release(character)?;
        ui.board.complete_stop(actions);
        Some(ui.content())
    });
    if let Some(lines) = lines {
        render_list(list, &lines, true);
        return true;
    }
    false
}

fn leave_stop(list: Handle) {
    UI.with(|ui| {
        if let Some(ui) = ui.borrow_mut().as_mut() {
            ui.stop_links.leave(list);
        }
    });
}

unsafe extern "system" fn window_proc(window: Handle, message: u32, wparam: usize, lparam: isize) -> isize {
    match message {
        WM_NCCALCSIZE if wparam != 0 => 0,
        WM_NCHITTEST => hit_test_frame(window, lparam),
        WM_GETMINMAXINFO => {
            // Windows provides the sizing structure for the duration of this message.
            (*(lparam as *mut SizeLimits)).minimum_track_size = [MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT];
            0
        }
        WM_SIZE => {
            let controls = UI.with(|ui| ui.borrow().as_ref().map(|ui| (ui.toolbar(), ui.list, ui.form, ui.view == View::Compare)));
            if let Some((toolbar, list, form, open)) = controls {
                layout(window, toolbar, form.actions(), list, open);
                if open {
                    form.layout(window);
                }
            }
            0
        }
        WM_COMMAND if wparam == TOPMOST_BUTTON => {
            let toggle = UI.with(|ui| ui.borrow().as_ref().map(|ui| (ui.toggle, !ui.topmost)));
            if let Some((toggle, enabled)) = toggle {
                if apply_topmost(window, enabled) {
                    UI.with(|ui| {
                        if let Some(ui) = ui.borrow_mut().as_mut() {
                            ui.topmost = enabled;
                        }
                    });
                    set_text(toggle, theme::toggle_label(enabled));
                    theme::InvalidateRect(toggle, null(), 0);
                }
            }
            0
        }
        WM_COMMAND if wparam == MINIMIZE_BUTTON => {
            const SW_MINIMIZE: i32 = 6;
            ShowWindow(window, SW_MINIMIZE);
            0
        }
        WM_COMMAND if wparam == CLOSE_BUTTON => {
            SendMessageW(window, WM_CLOSE, 0, 0);
            0
        }
        WM_ERASEBKGND => {
            let comparing = UI.with(|ui| ui.borrow().as_ref().is_some_and(|ui| ui.view == View::Compare));
            theme::paint_background(window, wparam as Handle, comparing);
            1
        }
        WM_COMMAND if wparam == OBJECTIVES_BUTTON => {
            switch_view(window, View::Objectives);
            0
        }
        WM_COMMAND if wparam == ROUTE_BUTTON => {
            switch_view(window, View::Route);
            0
        }
        WM_COMMAND if wparam == COMPARE_BUTTON => {
            switch_view(window, View::Compare);
            0
        }
        WM_COMMAND if wparam == CLIPBOARD_BUTTON => {
            start_ocr(window, Source::Clipboard);
            0
        }
        WM_COMMAND if wparam == SCAN_BUTTON => {
            start_ocr(window, Source::Game);
            0
        }
        WM_COMMAND if wparam == IMPORT_BUTTON => {
            import_contract(window);
            0
        }
        WM_COMMAND if wparam == CAPACITY_BUTTON => {
            apply_capacity();
            0
        }
        WM_COMMAND if wparam == CONFIRM_BUTTON => {
            confirm_location();
            0
        }
        WM_COMMAND if wparam == (1 << 16 | MISSION_COMBO) || wparam == (1 << 16 | OBJECTIVE_COMBO) => {
            select_comparison_row(wparam & 0xffff);
            0
        }
        WM_CTLCOLORSTATIC => theme::static_brush(wparam as Handle) as isize,
        WM_CTLCOLOREDIT | WM_CTLCOLORLISTBOX => theme::input_brush(wparam as Handle) as isize,
        WM_DRAWITEM if [MISSION_COMBO, OBJECTIVE_COMBO, comparison::PLACE_COMBO].contains(&wparam) => {
            theme::paint_combo(&*(lparam as *const theme::DrawItem));
            1
        }
        WM_DRAWITEM if [TOPMOST_BUTTON, MINIMIZE_BUTTON, CLOSE_BUTTON, OBJECTIVES_BUTTON, ROUTE_BUTTON, COMPARE_BUTTON, SCAN_BUTTON, CLIPBOARD_BUTTON, CONFIRM_BUTTON, IMPORT_BUTTON, CAPACITY_BUTTON].contains(&wparam) => {
            let (icon, kind) = UI.with(|ui| {
                use theme::Icon;
                let ui = ui.borrow();
                let view = ui.as_ref().map_or(View::Objectives, |ui| ui.view);
                match wparam {
                    TOPMOST_BUTTON => {
                        let enabled = ui.as_ref().is_none_or(|ui| ui.topmost);
                        (Icon::Pin, theme::Button::Pin(enabled))
                    }
                    MINIMIZE_BUTTON => (Icon::Minimize, theme::Button::Secondary),
                    CLOSE_BUTTON => (Icon::Close, theme::Button::Secondary),
                    OBJECTIVES_BUTTON => (Icon::Objectives, theme::Button::Tab(view == View::Objectives)),
                    ROUTE_BUTTON => (Icon::Route, theme::Button::Tab(view == View::Route)),
                    COMPARE_BUTTON => (Icon::Compare, theme::Button::Tab(view == View::Compare)),
                    SCAN_BUTTON => (Icon::Capture, theme::Button::Secondary),
                    CLIPBOARD_BUTTON => (Icon::Clipboard, theme::Button::Secondary),
                    IMPORT_BUTTON if ui.as_ref().is_some_and(|ui| ui.comparison.import.is_some()) => (Icon::Confirm, theme::Button::Primary),
                    IMPORT_BUTTON => (Icon::Import, theme::Button::Secondary),
                    _ => (Icon::Confirm, theme::Button::Primary),
                }
            });
            // Win32 supplies a pointer to DRAWITEMSTRUCT for this message.
            theme::paint_button(&*(lparam as *const theme::DrawItem), icon, kind);
            1
        }
        WM_RESULTS => {
            refresh(window);
            0
        }
        WM_OCR_RESULTS => {
            finish_ocr(window);
            0
        }
        WM_DESTROY => {
            UI.with(|ui| ui.borrow_mut().take());
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(window, message, wparam, lparam),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[link(name = "user32")]
    extern "system" {
        fn GetLayeredWindowAttributes(window: Handle, key: *mut u32, alpha: *mut u8, flags: *mut u32) -> i32;
        fn GetWindowRect(window: Handle, rect: *mut Rect) -> i32;
    }

    #[test]
    fn applies_transparency_to_the_outer_surface_and_keeps_the_text_panel_opaque() {
        assert!(!app_icon(24).is_null());
        assert!(!app_icon(32).is_null());
        let theme = Theme::load().unwrap();
        let window = create_window().unwrap();
        let (_sender, events) = mpsc::channel();
        install_controls(window, events, &theme, Board::default()).unwrap();

        let mut client = Rect::default();
        let mut frame = Rect::default();
        unsafe {
            assert_ne!(GetClientRect(window, &mut client), 0);
            assert_ne!(GetWindowRect(window, &mut frame), 0);
        }
        assert_eq!(client.right, frame.right - frame.left);
        assert_eq!(client.bottom, frame.bottom - frame.top);
        let hit = |x, y| {
            let packed = ((frame.left + x) as u16 as usize) | ((frame.top + y) as u16 as usize) << 16;
            unsafe { SendMessageW(window, WM_NCHITTEST, 0, packed as isize) }
        };
        assert_eq!(hit(30, 20), 2); // HTCAPTION
        assert_eq!(hit(client.right - 30, 22), 1); // HTCLIENT, over the close button
        assert_eq!(hit(client.right - 8, client.bottom - 8), 17); // HTBOTTOMRIGHT

        let controls = UI.with(|ui| {
            let ui = ui.borrow();
            let ui = ui.as_ref().unwrap();
            ui.toolbar().into_iter().chain(ui.form.actions()).collect::<Vec<_>>()
        });
        unsafe { MoveWindow(window, frame.left, frame.top, MIN_WINDOW_WIDTH, MIN_WINDOW_HEIGHT, 0) };
        let mut positions = Vec::new();
        for control in controls {
            let mut bounds = Rect::default();
            assert_ne!(unsafe { GetWindowRect(control, &mut bounds) }, 0);
            assert_eq!(bounds.top, frame.top + drag_grip().top);
            assert_eq!(bounds.bottom, frame.top + drag_grip().bottom);
            positions.push((bounds.left, bounds.right));
        }
        positions.sort_unstable();
        assert!(positions.windows(2).all(|pair| pair[0].1 <= pair[1].0));

        let mut flags = 0;
        let mut key = 0;
        // Verify the settings on the actual hidden HWND created during setup.
        let enabled = unsafe { GetLayeredWindowAttributes(window, &mut key, std::ptr::null_mut(), &mut flags) };
        assert_ne!(enabled, 0);
        assert_eq!(flags & 1, 1); // LWA_COLORKEY
        assert_eq!(key, theme::TRANSPARENT_KEY);
        let list = UI.with(|ui| {
            let ui = ui.borrow();
            let ui = ui.as_ref().unwrap();
            assert_eq!(ui._tooltips.as_ref().unwrap().count(), 12);
            ui.list
        });
        const EM_SETBKGNDCOLOR: u32 = 0x0443;
        // Rich Edit returns its previous background color when setting a new one.
        let panel = unsafe { SendMessageW(list, EM_SETBKGNDCOLOR, 0, 0) };
        assert_ne!(panel as u32, key);
        unsafe { SendMessageW(list, EM_SETBKGNDCOLOR, 0, panel) };

        verify_stop_interaction(window, list);
        unsafe { DestroyWindow(window) };
    }

    fn verify_stop_interaction(window: Handle, list: Handle) {
        use star_citizen_hauling::parser::{Objective, Operation};
        UI.with(|ui| {
            let mut ui = ui.borrow_mut();
            let board = &mut ui.as_mut().unwrap().board;
            for (operation, objective_id, place) in [
                (Operation::Pickup, "pickup_1", "Dépôt A"),
                (Operation::Dropoff, "dropoff_1", "Station B"),
            ] {
                board.observe(Event::Objective(Objective {
                    timestamp: String::new(), mission_id: "mission".into(),
                    objective_id: objective_id.into(), contract: "HaulCargo_Test".into(),
                    contract_definition_id: String::new(), operation, zone_host_id: 1,
                    zone_session: 0, position: [1.0, 2.0, 3.0],
                }, Location::Named(place.into())));
            }
        });
        switch_view(window, View::Route);
        let position = UI.with(|ui| {
            stop_links::test_first_stop_position(list, &ui.borrow().as_ref().unwrap().stop_links)
        });
        let struck = || UI.with(|ui| {
            stop_links::test_first_stop_is_struck(list, &ui.borrow().as_ref().unwrap().stop_links)
        });
        unsafe { SendMessageW(list, 0x0200, 0, position) }; // WM_MOUSEMOVE
        assert!(struck());
        unsafe { SendMessageW(list, 0x02a3, 0, 0) }; // WM_MOUSELEAVE
        assert!(!struck());
        unsafe {
            SendMessageW(list, 0x0201, 0, position); // WM_LBUTTONDOWN
            SendMessageW(list, 0x0202, 0, position); // WM_LBUTTONUP
        }
        UI.with(|ui| {
            let ui = ui.borrow();
            let lines = ui.as_ref().unwrap().board.route_content();
            let stops: Vec<_> = lines.iter().filter_map(|line| match line {
                board::Line::Stop(_, name, _) => Some(name.as_str()),
                _ => None,
            }).collect();
            assert_eq!(stops, ["Station B"]);
        });
    }
}

fn switch_view(window: Handle, view: View) {
    let update = UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let ui = ui.as_mut()?;
        if ui.view == view {
            return None;
        }
        ui.view = view;
        ui.comparison.import = None;
        if view == View::Compare {
            ui.sync_missions();
            if let Some(mission) = ui.latest_auto.clone().filter(|_| ui.comparison.mission.is_none()) {
                ui.select_mission(Some(mission));
            } else {
                ui.sync_comparison();
            }
        }
        Some((ui.toolbar(), ui.list, ui.form, [ui.capacity_input, ui.capacity_button],
            !ui.comparison.readings.is_empty(), ui.content()))
    });
    if let Some((toolbar, list, form, capacity_controls, has_capture, lines)) = update {
        let open = view == View::Compare;
        unsafe {
            theme::InvalidateRect(window, null(), 1);
            for tab in &toolbar[..3] {
                theme::InvalidateRect(*tab, null(), 0);
            }
        }
        layout(window, toolbar, form.actions(), list, open);
        form.show(open);
        unsafe {
            for control in capacity_controls {
                ShowWindow(control, if view == View::Route { 5 } else { 0 });
            }
        }
        if open {
            form.layout(window);
            render_list(list, &lines, false);
            render_comparison(false);
            if !has_capture {
                start_ocr(window, Source::Game);
            }
        } else {
            render_list(list, &lines, false);
        }
    }
}

fn apply_capacity() {
    let input = UI.with(|ui| ui.borrow().as_ref().filter(|ui| ui.view == View::Route).map(|ui| ui.capacity_input));
    let Some(input) = input else { return; };
    let value = get_text(input);
    let text = value.trim();
    let parsed = if text.is_empty() { Ok(0) } else { text.parse::<u32>() };
    let update = UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let ui = ui.as_mut()?;
        if let Ok(value) = parsed {
            ui.board.capacity = std::num::NonZeroU32::new(value);
            ui.board.capacity_notice = crate::capacity::save(ui.board.capacity).err()
                .map(|error| format!("Capacité appliquée · sauvegarde impossible ({error})."));
        } else {
            ui.board.capacity_notice = Some("Saisis une capacité entière en SCU.".into());
        }
        Some((ui.list, ui.content()))
    });
    if let Some((list, lines)) = update {
        render_list(list, &lines, false);
    }
}

fn select_comparison_row(id: usize) {
    let form = UI.with(|ui| ui.borrow().as_ref().map(|ui| ui.form));
    let Some(form) = form else { return; };
    let control = if id == MISSION_COMBO { form.mission } else { form.objective };
    let selection = combo_selection(control).and_then(|index| index.checked_sub(1));
    UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let Some(ui) = ui.as_mut().filter(|ui| ui.view == View::Compare && ui.comparison.source.is_none()) else { return; };
        if id == MISSION_COMBO {
            let mission = selection.and_then(|index| ui.comparison.missions.get(index)).map(|(id, _)| id.clone());
            ui.select_mission(mission);
        } else {
            ui.comparison.objective = selection;
            ui.comparison.notice = None;
        }
    });
    render_comparison(false);
}

fn start_ocr(window: Handle, source: Source) {
    let visible = unsafe { IsWindowVisible(window) != 0 && IsIconic(window) == 0 };
    let sender = UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let ui = ui.as_mut().filter(|ui| ui.comparison.source.is_none())?;
        if source == Source::Automatic {
            let acceptance = ui.pending_scan.take()?;
            if acceptance.received.elapsed() > Duration::from_secs(4) {
                return None;
            }
            ui.active_scan = Some(acceptance);
        } else if ui.view != View::Compare || ui.comparison.historical
            || (source == Source::Game && ui.comparison.mission.is_none()) {
            return None;
        } else {
            ui.comparison.import = None;
            if source != Source::Import {
                ui.comparison.readings.clear();
                ui.comparison.readings_for = None;
            }
            ui.comparison.notice = None;
        }
        ui.comparison.source = Some(source);
        ui.discard_manual_scan = false;
        ui.capture_hid_window = source.from_game() && visible;
        let expected_title = if source == Source::Game {
            ui.comparison.mission.as_ref().and_then(|mission| ui.mission_titles.get(mission)).cloned()
        } else {
            None
        };
        Some((ui.ocr_sender.clone(), ui.capture_hid_window, expected_title))
    });
    let Some((sender, hide, expected_title)) = sender else { return; };
    render_comparison(source == Source::Automatic);
    if hide {
        // Remove the overlay from the desktop pixels before the capture starts.
        unsafe { ShowWindow(window, 0) };
    }
    let address = window as usize;
    let worker = std::thread::Builder::new().name("mobiglas-ocr".into()).spawn(move || {
        if source == Source::Automatic {
            std::thread::sleep(Duration::from_millis(180));
        }
        let result = comparison::read_capture(source, matches!(source, Source::Automatic | Source::Import) || expected_title.is_some())
            .and_then(|capture| {
                if expected_title.as_ref().is_some_and(|title| !capture.has_title(title)) {
                    return Err(io::Error::other("Titre non reconnu pour ce contrat · ouvre le contrat sélectionné dans le mobiGlas, puis relance la capture."));
                }
                Ok(capture)
            });
        if sender.send(result).is_ok() {
            // Post the completion to the owning UI thread.
            unsafe { PostMessageW(address as Handle, WM_OCR_RESULTS, 0, 0) };
        }
    });
    if let Err(error) = worker {
        UI.with(|ui| {
            if let Some(ui) = ui.borrow_mut().as_mut() {
                ui.comparison.source = None;
                ui.active_scan = None;
                ui.capture_hid_window = false;
                if source != Source::Automatic {
                    ui.comparison.notice = Some(format!("Impossible de lancer la lecture · {error}"));
                }
            }
        });
        if hide {
            unsafe { ShowWindow(window, 4) };
        }
        render_comparison(false);
    }
}

fn finish_ocr(window: Handle) {
    let update = UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let ui = ui.as_mut()?;
        let result = ui.ocr_results.try_recv().ok()?.map(|mut capture| {
            capture.localize(&ui.board);
            capture
        });
        let source = ui.comparison.source.take()?;
        let mut matched = false;
        if source == Source::Automatic {
            if let (Some(acceptance), Ok(capture)) = (ui.active_scan.take(), result) {
                let targets = ui.board.targets(&acceptance.mission);
                if capture.matches_contract(&acceptance.title, &targets, &ui.board) {
                    matched = true;
                    let mission = acceptance.mission;
                    capture.apply_quantities(&mission, &mut ui.board);
                    ui.latest_auto = Some(mission.clone());
                    ui.mission_readings.insert(mission.clone(), capture.readings);
                    if ui.view == View::Compare
                        && ui.comparison.mission.as_ref().is_none_or(|selected| selected == &mission)
                        && ui.comparison.readings.is_empty()
                    {
                        let previous = ui.comparison.target().map(|(objective, _)| objective.objective_id.clone());
                        ui.select_mission(Some(mission));
                        if let Some(previous) = previous {
                            ui.comparison.objective = ui.comparison.targets.iter().position(|(objective, _)| objective.objective_id == previous);
                        }
                    }
                }
            }
        } else if source == Source::Import {
            match result.and_then(|capture| capture.import_plan()) {
                Ok(plan) if ui.view == View::Compare => ui.comparison.import = Some(plan),
                Ok(_) => {}
                Err(error) => ui.comparison.notice = Some(error.to_string()),
            }
        } else if !std::mem::take(&mut ui.discard_manual_scan) {
            match result {
                Ok(capture) => {
                    let updated = ui.comparison.mission.as_ref().map_or(0, |mission| {
                        capture.apply_quantities(mission, &mut ui.board)
                    });
                    matched = updated != 0;
                    if let Some(mission) = ui.comparison.mission.as_ref().filter(|_| source == Source::Game) {
                        ui.mission_readings.insert(mission.clone(), capture.readings.clone());
                    }
                    ui.comparison.readings = capture.readings;
                    ui.comparison.readings_for = ui.comparison.mission.clone();
                    ui.comparison.notice = Some(if updated > 0 {
                        "Quantités OCR ajoutées · itinéraire recalculé.".into()
                    } else {
                        "Vérifie le contrat et le lieu proposé avant de confirmer.".into()
                    });
                }
                Err(error) => ui.comparison.notice = Some(error.to_string()),
            }
        }
        let lines = (matched && ui.view != View::Compare).then(|| ui.content());
        Some((std::mem::take(&mut ui.capture_hid_window), ui.list, ui.view, lines, source))
    });
    if let Some((show, list, view, lines, source)) = update {
        if show {
            unsafe { ShowWindow(window, 4) };
        }
        if view == View::Compare {
            render_comparison(source == Source::Automatic);
        } else if let Some(lines) = lines {
            render_list(list, &lines, true);
        }
        start_ocr(window, Source::Automatic);
    }
}

fn import_contract(window: Handle) {
    let confirmed = UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let Some(ui) = ui.as_mut().filter(|ui| ui.view == View::Compare && ui.comparison.source.is_none()) else { return false; };
        if ui.comparison.historical {
            let Some(index) = ui.history.iter().position(|entry| Some(&entry.mission) == ui.comparison.mission.as_ref()) else { return false; };
            let entry = ui.history.remove(index);
            if let Some(title) = entry.title {
                ui.mission_titles.insert(entry.mission.clone(), title);
            }
            for record in entry.objectives {
                let key = (record.objective.mission_id.clone(), record.objective.objective_id.clone());
                ui.board.observe(Event::Objective(record.objective, record.location));
                if record.quantity.is_some() {
                    ui.board.observe(Event::QuantityUpdated(key.clone(), record.quantity));
                }
                if record.resource.is_some() {
                    ui.board.observe(Event::ResourceUpdated(key, record.resource));
                }
            }
            ui.sync_missions();
            ui.select_mission(Some(entry.mission));
            ui.comparison.notice = Some("Contrat du journal ajouté au suivi.".into());
            return true;
        }
        let Some(plan) = ui.comparison.import.take() else { return false; };
        let title = plan.title.clone();
        ui.comparison.notice = Some(if let Some(mission) = ui.board.import_contract(plan) {
            ui.mission_titles.insert(mission.clone(), title);
            ui.sync_missions();
            ui.select_mission(Some(mission));
            "Contrat importé · retrouve ses arrêts dans Objectifs et Itinéraire.".into()
        } else {
            "Un contrat avec les mêmes objectifs et la même cargaison est déjà affiché.".into()
        });
        true
    });
    if confirmed {
        render_comparison(false);
    } else {
        start_ocr(window, Source::Import);
    }
}

fn confirm_location() {
    let target = UI.with(|ui| {
        let ui = ui.borrow();
        let ui = ui.as_ref().filter(|ui| ui.view == View::Compare && ui.comparison.source.is_none())?;
        let target = ui.comparison.target()?;
        Some((ui.form.place, target.clone(), ui.board.is_imported(&target.0)))
    });
    let Some((entry, (objective, current), imported)) = target else { return; };
    let text = get_text(entry);
    let name = text.trim();
    let same = matches!(current, Location::Named(ref value) if value == name);
    let result = if name.is_empty() || same {
        Ok(false)
    } else if imported {
        Ok(true)
    } else {
        save_location_correction(&objective, name).map(|()| true)
    };
    UI.with(|ui| {
        let mut ui = ui.borrow_mut();
        let Some(ui) = ui.as_mut() else { return; };
        let updated = matches!(result, Ok(true)) || same;
        let quantity_added = updated && ui.comparison.confirmed_quantity(&objective, name)
            .is_some_and(|quantity| ui.board.remember_ocr_quantity(&objective, quantity));
        ui.comparison.notice = Some(match result {
            Ok(true) => {
                ui.board.observe(Event::LocationUpdated(objective, Location::Named(name.into())));
                ui.sync_comparison();
                if quantity_added { format!("Lieu et quantité confirmés · {name}") }
                else { format!("Lieu confirmé · {name}") }
            }
            Ok(false) if quantity_added => "Quantité ajoutée · itinéraire recalculé.".into(),
            Ok(false) if same => "Ce lieu correspond déjà à celui affiché.".into(),
            Ok(false) => "Choisis ou saisis le lieu à confirmer.".into(),
            Err(error) => format!("Correction impossible · {error}"),
        });
    });
    render_comparison(true);
}

fn render_comparison(preserve_entry: bool) {
    let rendering = UI.with(|ui| {
        let ui = ui.borrow();
        let ui = ui.as_ref().filter(|ui| ui.view == View::Compare)?;
        Some((ui.list, ui.form, ui.comparison.snapshot(), ui.content()))
    });
    if let Some((list, controls, form, lines)) = rendering {
        let draft = preserve_entry.then(|| get_text(controls.place));
        controls.render(form);
        unsafe { theme::InvalidateRect(controls.import, null(), 0) };
        if let Some(draft) = draft.filter(|text| !text.is_empty()) {
            set_text(controls.place, &draft);
        }
        render_list(list, &lines, true);
    }
}

fn refresh(window: Handle) {
    let update = UI.with(|ui| {
        let mut storage = ui.borrow_mut();
        let ui = storage.as_mut()?;
        let previous = ui.board.status_line();
        let mut changed = false;
        while let Ok(event) = ui.events.try_recv() {
            match event {
                Ok(Event::History(recent)) => {
                    ui.history = recent;
                    changed = true;
                }
                Ok(Event::ContractEnded(mission)) => {
                    let previous = ui.history.len();
                    ui.history.retain(|entry| entry.mission != mission);
                    changed |= ui.history.len() != previous;
                    ui.mission_readings.remove(&mission);
                    ui.mission_titles.remove(&mission);
                    if ui.latest_auto.as_ref() == Some(&mission) {
                        ui.latest_auto = None;
                        changed = true;
                    }
                    if ui.pending_scan.as_ref().is_some_and(|scan| scan.mission == mission) {
                        ui.pending_scan = None;
                    }
                    if ui.active_scan.as_ref().is_some_and(|scan| scan.mission == mission) {
                        ui.active_scan = None;
                    }
                    if ui.comparison.mission.as_ref() == Some(&mission) {
                        ui.discard_manual_scan = matches!(ui.comparison.source, Some(Source::Game | Source::Clipboard));
                        ui.select_mission(None);
                        changed = true;
                    }
                    changed |= ui.board.observe(Event::ContractEnded(mission));
                }
                Ok(Event::Objective(objective, location)) => {
                    ui.history.retain(|entry| entry.mission != objective.mission_id);
                    changed |= ui.board.observe(Event::Objective(objective, location));
                }
                Ok(Event::ContractAccepted { mission, title }) => {
                    ui.mission_titles.insert(mission.clone(), title.clone());
                    ui.pending_scan = Some(Acceptance { mission, title, received: Instant::now() });
                }
                Ok(event) => changed |= ui.board.observe(event),
                Err(error) => ui.board.status = format!("Surveillance arrêtée · {error}"),
            }
        }
        changed |= ui.board.status_line() != previous;
        let comparison_changed = changed && ui.view == View::Compare;
        if comparison_changed {
            ui.sync_comparison();
        }
        Some((ui.list, (changed && !comparison_changed).then(|| ui.content()), comparison_changed))
    });
    // Release the state borrow before calling functions that may dispatch window messages.
    if let Some((list, content, comparison_changed)) = update {
        if let Some(lines) = content {
            render_list(list, &lines, true);
        }
        if comparison_changed {
            render_comparison(true);
        }
    }
    start_ocr(window, Source::Automatic);
}
