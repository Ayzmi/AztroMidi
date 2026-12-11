use super::{Message, wide};
use crate::appearance::*;
use crate::settings::Settings;
use eframe::egui;
use std::cell::{Cell, RefCell};
use std::io;
use std::ptr::{null, null_mut};
use std::sync::mpsc::Sender;
use windows_sys::Win32::Foundation::*;
use windows_sys::Win32::Graphics::Gdi::*;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::UI::{
    HiDpi::{GetDpiForSystem, GetDpiForWindow},
    Input::KeyboardAndMouse::{
        ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
    },
    WindowsAndMessaging::*,
};

const CLASS: &str = "AztroMidi.Rust.Mini";
const WIDTH: i32 = 300;
const HEIGHT: i32 = 190;
const HEADER: i32 = 38;
const WM_MOUSELEAVE: u32 = 0x02A3;

#[derive(Clone, Copy, Debug)]
pub enum Action {
    Toggle,
    Stop,
    Previous,
    Next,
    Slower,
    Faster,
    Snap,
    Expand,
    Moved(f64, f64),
    Seek(f64),
}

#[derive(PartialEq)]
pub struct View {
    pub title: String,
    pub status: &'static str,
    pub output_problem: bool,
    pub elapsed: String,
    pub duration: String,
    pub speed: String,
    pub next: String,
    pub progress: f64,
    pub loop_region: Option<(f32, f32)>,
    pub playing: bool,
    pub snapped: bool,
}

pub struct Mini {
    hwnd: HWND,
    state: Box<State>,
}

struct State {
    send: Sender<Message>,
    ctx: egui::Context,
    view: RefCell<Option<View>>,
    drag: Cell<Option<(POINT, POINT)>>,
    clicked: Cell<Option<usize>>,
    hover: Cell<Option<usize>>,
    pressed: Cell<Option<usize>>,
    tracking: Cell<bool>,
    scrub: Cell<bool>,
    opacity: Cell<u8>,
}

impl State {
    fn notify(&self, action: Action) {
        let _ = self.send.send(Message::Mini(action));
        self.ctx.request_repaint();
    }
}

impl Mini {
    pub(super) fn new(send: Sender<Message>, ctx: &egui::Context) -> io::Result<Self> {
        let class = wide(CLASS);
        let module = unsafe { GetModuleHandleW(null()) };
        let mut state = Box::new(State {
            send,
            ctx: ctx.clone(),
            view: RefCell::new(None),
            drag: Cell::new(None),
            clicked: Cell::new(None),
            hover: Cell::new(None),
            pressed: Cell::new(None),
            tracking: Cell::new(false),
            scrub: Cell::new(false),
            opacity: Cell::new(0),
        });
        let hwnd = unsafe {
            let definition = WNDCLASSW {
                lpfnWndProc: Some(wnd_proc),
                hInstance: module,
                hCursor: LoadCursorW(null_mut(), IDC_ARROW),
                lpszClassName: class.as_ptr(),
                ..std::mem::zeroed()
            };
            RegisterClassW(&definition);
            CreateWindowExW(
                WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED,
                class.as_ptr(),
                wide("AztroMidi Mini Player").as_ptr(),
                WS_POPUP,
                0,
                0,
                WIDTH,
                HEIGHT,
                null_mut(),
                null_mut(),
                module,
                (&mut *state as *mut State).cast(),
            )
        };
        if hwnd.is_null() {
            return Err(io::Error::last_os_error());
        }
        Ok(Self { hwnd, state })
    }

    pub fn show(&self, settings: &Settings) {
        self.place(settings, true);
        self.opacity(settings.mini_opacity);
        unsafe {
            ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
    }

    pub fn update(&self, view: View, settings: &Settings) {
        self.place(settings, false);
        self.opacity(settings.mini_opacity);
        let mut contents = self.state.view.borrow_mut();
        if contents.as_ref() != Some(&view) {
            *contents = Some(view);
            unsafe {
                InvalidateRect(self.hwnd, null(), 0);
            }
        }
    }

    fn opacity(&self, value: f64) {
        let opacity = (value * 255.0).round() as u8;
        if self.state.opacity.get() != opacity {
            unsafe {
                SetLayeredWindowAttributes(self.hwnd, 0, opacity, LWA_ALPHA);
            }
            self.state.opacity.set(opacity);
        }
    }

    fn place(&self, settings: &Settings, initial: bool) {
        if self.state.drag.get().is_some() {
            return;
        }
        unsafe {
            let mut current: RECT = std::mem::zeroed();
            GetWindowRect(self.hwnd, &mut current);
            let (x, y, scale) = if let Some((roblox, rect)) = settings
                .mini_snap_to_roblox
                .then(super::roblox_rect)
                .flatten()
            {
                let scale = f64::from(GetDpiForWindow(roblox).max(96)) / 96.0;
                (
                    rect.right - physical(WIDTH + 6, scale),
                    rect.top + physical(46, scale),
                    scale,
                )
            } else if initial {
                let scale = f64::from(GetDpiForSystem().max(96)) / 96.0;
                let mut work: RECT = std::mem::zeroed();
                SystemParametersInfoW(SPI_GETWORKAREA, 0, (&mut work as *mut RECT).cast(), 0);
                let restored = settings
                    .mini_left
                    .zip(settings.mini_top)
                    .map(|(x, y)| POINT {
                        x: (x * scale) as i32,
                        y: (y * scale) as i32,
                    })
                    .filter(|point| {
                        let probe = POINT {
                            x: point.x + physical(40, scale),
                            y: point.y + physical(20, scale),
                        };
                        !MonitorFromPoint(probe, MONITOR_DEFAULTTONULL).is_null()
                    });
                let (x, y) = restored.map_or(
                    (
                        work.right - physical(WIDTH + 12, scale),
                        work.top + physical(60, scale),
                    ),
                    |point| (point.x, point.y),
                );
                (x, y, scale)
            } else {
                (current.left, current.top, dpi(self.hwnd))
            };
            let (width, height) = (physical(WIDTH, scale), physical(HEIGHT, scale));
            if current.left != x
                || current.top != y
                || current.right - current.left != width
                || current.bottom - current.top != height
            {
                SetWindowPos(self.hwnd, HWND_TOPMOST, x, y, width, height, SWP_NOACTIVATE);
            }
        }
    }
}

impl Drop for Mini {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.hwnd);
        }
    }
}

fn dpi(hwnd: HWND) -> f64 {
    f64::from(unsafe { GetDpiForWindow(hwnd) }.max(96)) / 96.0
}

fn physical(value: i32, scale: f64) -> i32 {
    (f64::from(value) * scale).round() as i32
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Icon {
    Snap,
    Expand,
    Previous,
    Toggle,
    Stop,
    Next,
    Slower,
    Faster,
}

#[derive(Clone, Copy)]
struct Button {
    icon: Icon,
    rect: [i32; 4],
    action: Action,
}

const BUTTONS: [Button; 8] = [
    Button {
        icon: Icon::Snap,
        rect: [242, 8, 266, 30],
        action: Action::Snap,
    },
    Button {
        icon: Icon::Expand,
        rect: [270, 8, 294, 30],
        action: Action::Expand,
    },
    Button {
        icon: Icon::Previous,
        rect: [78, 122, 108, 150],
        action: Action::Previous,
    },
    Button {
        icon: Icon::Toggle,
        rect: [114, 118, 150, 154],
        action: Action::Toggle,
    },
    Button {
        icon: Icon::Stop,
        rect: [156, 122, 186, 150],
        action: Action::Stop,
    },
    Button {
        icon: Icon::Next,
        rect: [192, 122, 222, 150],
        action: Action::Next,
    },
    Button {
        icon: Icon::Slower,
        rect: [234, 122, 258, 150],
        action: Action::Slower,
    },
    Button {
        icon: Icon::Faster,
        rect: [262, 122, 286, 150],
        action: Action::Faster,
    },
];

fn button_at(x: i32, y: i32) -> Option<usize> {
    BUTTONS.iter().position(|button| {
        let [left, top, right, bottom] = button.rect;
        x >= left && x < right && y >= top && y < bottom
    })
}

unsafe extern "system" fn wnd_proc(hwnd: HWND, msg: u32, wparam: usize, lparam: isize) -> isize {
    unsafe {
        if msg == WM_NCCREATE {
            let create = &*(lparam as *const CREATESTRUCTW);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
        }
        let state = GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *const State;
        if let Some(state) = state.as_ref() {
            return match msg {
                WM_MOUSEACTIVATE => MA_NOACTIVATE as isize,
                WM_ERASEBKGND => 1,
                WM_CLOSE => {
                    state.notify(Action::Expand);
                    0
                }
                WM_PAINT => {
                    paint(hwnd, state);
                    0
                }
                WM_MOUSEMOVE => {
                    if state.scrub.get() {
                        let (x, _) = mouse(hwnd, lparam);
                        state.notify(Action::Seek(progress_at(x)));
                    } else if let Some((start, corner)) = state.drag.get() {
                        let mut now = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut now);
                        SetWindowPos(
                            hwnd,
                            null_mut(),
                            corner.x + now.x - start.x,
                            corner.y + now.y - start.y,
                            0,
                            0,
                            SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE,
                        );
                    } else {
                        let (x, y) = mouse(hwnd, lparam);
                        let hover = button_at(x, y);
                        if state.hover.get() != hover {
                            state.hover.set(hover);
                            InvalidateRect(hwnd, null(), 0);
                        }
                        if !state.tracking.get() {
                            let mut track: TRACKMOUSEEVENT = std::mem::zeroed();
                            track.cbSize = std::mem::size_of::<TRACKMOUSEEVENT>() as u32;
                            track.dwFlags = TME_LEAVE;
                            track.hwndTrack = hwnd;
                            TrackMouseEvent(&mut track);
                            state.tracking.set(true);
                        }
                    }
                    0
                }
                WM_MOUSELEAVE => {
                    state.tracking.set(false);
                    if state.hover.take().is_some() {
                        InvalidateRect(hwnd, null(), 0);
                    }
                    0
                }
                WM_LBUTTONDOWN => {
                    let (x, y) = mouse(hwnd, lparam);
                    if (84..=100).contains(&y) && (8..=292).contains(&x) {
                        state.scrub.set(true);
                        state.notify(Action::Seek(progress_at(x)));
                        SetCapture(hwnd);
                        return 0;
                    }
                    let hit = button_at(x, y);
                    state.pressed.set(hit);
                    state.clicked.set(hit);
                    if hit.is_none() && y < HEADER {
                        let mut at = POINT { x: 0, y: 0 };
                        let mut rect: RECT = std::mem::zeroed();
                        GetCursorPos(&mut at);
                        GetWindowRect(hwnd, &mut rect);
                        state.drag.set(Some((
                            at,
                            POINT {
                                x: rect.left,
                                y: rect.top,
                            },
                        )));
                        state.hover.set(None);
                    }
                    SetCapture(hwnd);
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_LBUTTONUP => {
                    if state.scrub.take() {
                        ReleaseCapture();
                        let (x, _) = mouse(hwnd, lparam);
                        state.notify(Action::Seek(progress_at(x)));
                        return 0;
                    }
                    let clicked = state.clicked.take();
                    let drag = state.drag.take();
                    state.pressed.set(None);
                    ReleaseCapture();
                    let (x, y) = mouse(hwnd, lparam);
                    if let Some(index) = clicked.filter(|index| button_at(x, y) == Some(*index)) {
                        state.notify(BUTTONS[index].action);
                    } else if let Some((_, before)) = drag {
                        let mut rect: RECT = std::mem::zeroed();
                        GetWindowRect(hwnd, &mut rect);
                        if (rect.left - before.x).abs() > 2 || (rect.top - before.y).abs() > 2 {
                            let scale = dpi(hwnd);
                            state.notify(Action::Moved(
                                f64::from(rect.left) / scale,
                                f64::from(rect.top) / scale,
                            ));
                        }
                    }
                    state.hover.set(button_at(x, y));
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                WM_CAPTURECHANGED => {
                    state.scrub.set(false);
                    state.drag.set(None);
                    state.clicked.set(None);
                    state.pressed.set(None);
                    InvalidateRect(hwnd, null(), 0);
                    0
                }
                _ => DefWindowProcW(hwnd, msg, wparam, lparam),
            };
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }
}

fn mouse(hwnd: HWND, lparam: isize) -> (i32, i32) {
    let scale = dpi(hwnd);
    (
        (f64::from(lparam as i16) / scale) as i32,
        (f64::from((lparam >> 16) as i16) / scale) as i32,
    )
}

fn progress_at(x: i32) -> f64 {
    ((f64::from(x) - 12.0) / 276.0).clamp(0.0, 1.0)
}

fn paint(hwnd: HWND, state: &State) {
    unsafe {
        let mut paint: PAINTSTRUCT = std::mem::zeroed();
        let target = BeginPaint(hwnd, &mut paint);
        let scale = dpi(hwnd);
        let (width, height) = (physical(WIDTH, scale), physical(HEIGHT, scale));
        let dc = CreateCompatibleDC(target);
        let bitmap = CreateCompatibleBitmap(target, width, height);
        let old_bitmap = SelectObject(dc, bitmap);
        let heading = font(scale, 14, 600);
        let small = font(scale, 11, 400);
        let tiny = font(scale, 9, 400);
        SetBkMode(dc, TRANSPARENT as i32);

        fill(dc, [0, 0, WIDTH, HEIGHT], scale, SURFACE);
        fill(dc, [1, 1, WIDTH - 1, HEADER], scale, NAVIGATION);
        fill(dc, [1, HEADER - 1, WIDTH - 1, HEADER], scale, SEPARATOR);
        outline(dc, [0, 0, WIDTH, HEIGHT], scale, OUTLINE);
        round_fill(dc, [12, 15, 18, 21], scale, 1, BRAND);
        text(
            dc,
            "AztroMidi",
            [24, 8, 200, 30],
            scale,
            TEXT,
            DT_LEFT,
            heading,
        );

        let contents = state.view.borrow();
        if let Some(view) = contents.as_ref() {
            text(
                dc,
                &view.title,
                [12, 42, 288, 64],
                scale,
                TEXT,
                DT_LEFT,
                heading,
            );
            let status_color = if view.output_problem {
                WARNING
            } else if view.playing {
                ACCENT
            } else {
                MUTED
            };
            round_fill(dc, [13, 72, 19, 78], scale, 3, status_color);
            text(
                dc,
                view.status,
                [24, 66, 210, 84],
                scale,
                status_color,
                DT_LEFT,
                small,
            );
            text(
                dc,
                &view.speed,
                [212, 66, 288, 84],
                scale,
                MUTED,
                DT_RIGHT,
                small,
            );
            round_fill(dc, [12, 92, 288, 96], scale, 2, OUTLINE);
            if let Some((start, end)) = view.loop_region {
                let left = 12 + (276.0 * start.clamp(0.0, 1.0)) as i32;
                let right = 12 + (276.0 * end.clamp(0.0, 1.0)) as i32;
                if right > left {
                    round_fill(
                        dc,
                        [left, 92, right, 96],
                        scale,
                        2,
                        mix(BRAND, SURFACE, 0.62),
                    );
                }
            }
            let played = 12 + (276.0 * view.progress.clamp(0.0, 1.0)) as i32;
            if played > 12 {
                round_fill(dc, [12, 92, played, 96], scale, 2, BRAND);
            }
            text(
                dc,
                &view.elapsed,
                [12, 100, 90, 116],
                scale,
                MUTED,
                DT_LEFT,
                tiny,
            );
            text(
                dc,
                &view.duration,
                [210, 100, 288, 116],
                scale,
                MUTED,
                DT_RIGHT,
                tiny,
            );
            for (index, button) in BUTTONS.iter().enumerate() {
                draw_button(
                    dc,
                    *button,
                    scale,
                    view,
                    state.hover.get() == Some(index),
                    state.pressed.get() == Some(index),
                );
            }
            round_fill(dc, [12, 160, 288, 182], scale, 5, NAVIGATION);
            round_outline(dc, [12, 160, 288, 182], scale, 5, SEPARATOR);
            text(dc, "NEXT", [18, 160, 48, 182], scale, MUTED, DT_LEFT, tiny);
            let next = if view.next.is_empty() {
                "—"
            } else {
                view.next.as_str()
            };
            text(
                dc,
                next,
                [50, 160, 282, 182],
                scale,
                if view.next.is_empty() { MUTED } else { ACCENT },
                DT_LEFT,
                small,
            );
        }

        BitBlt(target, 0, 0, width, height, dc, 0, 0, SRCCOPY);
        DeleteObject(heading);
        DeleteObject(small);
        DeleteObject(tiny);
        SelectObject(dc, old_bitmap);
        DeleteObject(bitmap);
        DeleteDC(dc);
        EndPaint(hwnd, &paint);
    }
}

fn draw_button(dc: HDC, button: Button, scale: f64, view: &View, hover: bool, pressed: bool) {
    let primary = button.icon == Icon::Toggle;
    let selected = button.icon == Icon::Snap && view.snapped;
    let (background, border, foreground) = if primary {
        let fill = if pressed {
            mix(BRAND, BASE, 0.18)
        } else if hover {
            ACCENT
        } else {
            BRAND
        };
        (fill, fill, BASE)
    } else if selected {
        (
            if hover {
                mix(SELECTION, HOVER, 0.22)
            } else {
                SELECTION
            },
            ACCENT,
            ACCENT,
        )
    } else {
        let fill = if pressed {
            mix(HOVER, BASE, 0.18)
        } else if hover {
            HOVER
        } else {
            CONTROL
        };
        (fill, OUTLINE, TEXT)
    };
    let radius = if primary { 6 } else { 5 };
    round_fill(dc, button.rect, scale, radius, background);
    if border != background {
        round_outline(dc, button.rect, scale, radius, border);
    }
    icon(
        dc,
        button.icon,
        button.rect,
        scale,
        foreground,
        view.playing,
    );
}

fn icon(dc: HDC, kind: Icon, rect: [i32; 4], scale: f64, color: egui::Color32, playing: bool) {
    unsafe {
        let rect = scaled(rect, scale);
        let cx = (rect.left + rect.right) / 2;
        let cy = (rect.top + rect.bottom) / 2;
        let u = |value: i32| physical(value, scale);
        let brush = CreateSolidBrush(colorref(color));
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        match kind {
            Icon::Toggle => {
                if playing {
                    let bar = u(3).max(1);
                    let gap = u(3).max(1);
                    let height = u(12).max(2);
                    let top = cy - height / 2;
                    let left = cx - gap - bar;
                    FillRect(
                        dc,
                        &RECT {
                            left,
                            top,
                            right: left + bar,
                            bottom: top + height,
                        },
                        brush,
                    );
                    let right = cx + gap;
                    FillRect(
                        dc,
                        &RECT {
                            left: right,
                            top,
                            right: right + bar,
                            bottom: top + height,
                        },
                        brush,
                    );
                } else {
                    let points = [
                        POINT {
                            x: cx - u(4),
                            y: cy - u(7),
                        },
                        POINT {
                            x: cx - u(4),
                            y: cy + u(7),
                        },
                        POINT {
                            x: cx + u(7),
                            y: cy,
                        },
                    ];
                    Polygon(dc, points.as_ptr(), points.len() as i32);
                }
            }
            Icon::Stop => {
                let half = u(5).max(1);
                FillRect(
                    dc,
                    &RECT {
                        left: cx - half,
                        top: cy - half,
                        right: cx + half,
                        bottom: cy + half,
                    },
                    brush,
                );
            }
            Icon::Previous | Icon::Next => {
                let direction = if kind == Icon::Previous { -1 } else { 1 };
                let bar_x = cx + direction * u(6);
                FillRect(
                    dc,
                    &RECT {
                        left: bar_x - u(1),
                        top: cy - u(6),
                        right: bar_x + u(1),
                        bottom: cy + u(6),
                    },
                    brush,
                );
                let points = [
                    POINT {
                        x: cx - direction * u(5),
                        y: cy - u(6),
                    },
                    POINT {
                        x: cx - direction * u(5),
                        y: cy + u(6),
                    },
                    POINT {
                        x: cx + direction * u(3),
                        y: cy,
                    },
                ];
                Polygon(dc, points.as_ptr(), points.len() as i32);
            }
            Icon::Slower | Icon::Faster => {
                FillRect(
                    dc,
                    &RECT {
                        left: cx - u(4),
                        top: cy - u(1),
                        right: cx + u(4),
                        bottom: cy + u(1),
                    },
                    brush,
                );
                if kind == Icon::Faster {
                    FillRect(
                        dc,
                        &RECT {
                            left: cx - u(1),
                            top: cy - u(4),
                            right: cx + u(1),
                            bottom: cy + u(4),
                        },
                        brush,
                    );
                }
            }
            Icon::Snap => {
                let monitor = RECT {
                    left: cx - u(7),
                    top: cy - u(5),
                    right: cx + u(3),
                    bottom: cy + u(4),
                };
                FrameRect(dc, &monitor, brush);
                FillRect(
                    dc,
                    &RECT {
                        left: cx + u(5),
                        top: cy - u(7),
                        right: cx + u(7),
                        bottom: cy + u(6),
                    },
                    brush,
                );
            }
            Icon::Expand => {
                let outer = RECT {
                    left: cx - u(7),
                    top: cy - u(7),
                    right: cx + u(7),
                    bottom: cy + u(7),
                };
                FrameRect(dc, &outer, brush);
                let inner = RECT {
                    left: cx - u(3),
                    top: cy - u(3),
                    right: cx + u(3),
                    bottom: cy + u(3),
                };
                FrameRect(dc, &inner, brush);
            }
        }
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

fn mix(from: egui::Color32, to: egui::Color32, amount: f32) -> egui::Color32 {
    let amount = amount.clamp(0.0, 1.0);
    let blend = |a: u8, b: u8| (f32::from(a) + (f32::from(b) - f32::from(a)) * amount) as u8;
    egui::Color32::from_rgb(
        blend(from.r(), to.r()),
        blend(from.g(), to.g()),
        blend(from.b(), to.b()),
    )
}

fn colorref(color: egui::Color32) -> COLORREF {
    u32::from(color.r()) | u32::from(color.g()) << 8 | u32::from(color.b()) << 16
}

fn scaled([left, top, right, bottom]: [i32; 4], dpi: f64) -> RECT {
    RECT {
        left: physical(left, dpi),
        top: physical(top, dpi),
        right: physical(right, dpi),
        bottom: physical(bottom, dpi),
    }
}

fn fill(dc: HDC, rect: [i32; 4], scale: f64, color: egui::Color32) {
    unsafe {
        let brush = CreateSolidBrush(colorref(color));
        FillRect(dc, &scaled(rect, scale), brush);
        DeleteObject(brush);
    }
}

fn outline(dc: HDC, rect: [i32; 4], scale: f64, color: egui::Color32) {
    unsafe {
        let brush = CreateSolidBrush(colorref(color));
        FrameRect(dc, &scaled(rect, scale), brush);
        DeleteObject(brush);
    }
}

fn round_fill(dc: HDC, rect: [i32; 4], scale: f64, radius: i32, color: egui::Color32) {
    unsafe {
        let brush = CreateSolidBrush(colorref(color));
        let old_brush = SelectObject(dc, brush);
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let rect = scaled(rect, scale);
        let diameter = physical(radius * 2, scale).max(2);
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            diameter,
            diameter,
        );
        SelectObject(dc, old_pen);
        SelectObject(dc, old_brush);
        DeleteObject(brush);
    }
}

fn round_outline(dc: HDC, rect: [i32; 4], scale: f64, radius: i32, color: egui::Color32) {
    unsafe {
        let pen = CreatePen(PS_SOLID, 1, colorref(color));
        let old_pen = SelectObject(dc, pen);
        let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
        let rect = scaled(rect, scale);
        let diameter = physical(radius * 2, scale).max(2);
        RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            diameter,
            diameter,
        );
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DeleteObject(pen);
    }
}

fn font(scale: f64, size: i32, weight: i32) -> HFONT {
    let face = wide("Segoe UI");
    unsafe {
        CreateFontW(
            -physical(size, scale),
            0,
            0,
            0,
            weight,
            0,
            0,
            0,
            1,
            0,
            0,
            5,
            0,
            face.as_ptr(),
        )
    }
}

fn text(
    dc: HDC,
    label: &str,
    rect: [i32; 4],
    scale: f64,
    color: egui::Color32,
    align: u32,
    font: HFONT,
) {
    let mut rect = scaled(rect, scale);
    let wide = wide(label);
    unsafe {
        let old = SelectObject(dc, font);
        SetTextColor(dc, colorref(color));
        DrawTextW(
            dc,
            wide.as_ptr(),
            (wide.len() - 1) as i32,
            &mut rect,
            align | DT_SINGLELINE | DT_VCENTER | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
        SelectObject(dc, old);
    }
}
