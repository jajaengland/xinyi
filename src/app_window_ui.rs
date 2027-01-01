use crate::{
    desktop_ui::{Rect, Window},
    mouse_packet, window_protocol as api,
};
#[derive(Clone, Copy, PartialEq, Eq)]
enum Capture {
    Title,
    Close,
    Minimize,
    Maximize,
    Client,
    Resize,
}
#[derive(Clone, Copy)]
enum Placement { Normal, Maximized, Snapped }
#[derive(Clone, Copy)]
pub struct State {
    pub window: Window,
    pub x: i32,
    pub y: i32,
    pub focused: bool,
    pub minimizable: bool,
    pub buttons: u8,
    pub limits: Option<(i32, i32, i32, i32)>,
    pub work_area: Rect,
    preview: Option<Rect>,
    capture: Option<Capture>,
    offset: (i32, i32),
    maximized: Option<(Rect, i32, i32)>,
    snapped: Option<Rect>,
    placement: Option<(Rect, Placement)>,
    title_click: Option<(u32, i32, i32)>,
    press_at: (i32, i32),
    dragged: bool,
}
impl State {
    pub fn new(buttons: u8) -> Self {
        Self {
            window: Window {
                rect: Rect {
                    x: 72,
                    y: 88,
                    w: 656,
                    h: 438,
                },
                visible: true,
            },
            x: 400,
            y: 300,
            focused: true,
            minimizable: false,
            buttons,
            limits: None,
            work_area:Rect{x:0,y:24,w:crate::display_layout::width(),h:crate::display_layout::height()-24},
            preview: None,
            capture: None,
            offset: (0, 0),
            maximized: None,
            snapped: None,
            placement: None,
            title_click: None,
            press_at: (0, 0),
            dragged: false,
        }
    }
    pub fn sized(buttons: u8, width: i32, height: i32, x: i32, y: i32) -> Self {
        let mut state = Self::new(buttons);
        state.window.rect = Rect {
            x,
            y,
            w: width + 16,
            h: height + 38,
        };
        state
    }
    pub fn client(&self) -> Rect {
        let r = self.window.rect;
        if let Some((_, w, h)) = self.maximized {
            return Rect {
                x: r.x + (r.w - w) / 2,
                y: r.y + 28,
                w,
                h,
            };
        }
        Rect {
            x: r.x + 8,
            y: r.y + 34,
            w: r.w - 16,
            h: r.h - 38,
        }
    }
    pub fn restore(&mut self) {
        self.window.visible = true;
        let r = &mut self.window.rect;
        if self.maximized.is_none() {
            r.x = r.x.clamp(0, (self.work_area.w - r.w - 6).max(0));
            r.y = r.y.clamp(self.work_area.y, (self.work_area.y+self.work_area.h-6-r.h).max(self.work_area.y));
        }
        self.capture = None;
        self.preview = None;
        self.title_click = None;
    }
    pub fn is_maximized(&self) -> bool {
        self.maximized.is_some()
    }
    pub fn title(&self) -> Rect {
        let mut title = self.window.title();
        if self.is_maximized() { title.h = 22; }
        title
    }
    // Desktop buttons occupy the full title strip, including in compact mode.
    // Standalone foreground windows retain their single right-hand close box.
    pub fn close_button(&self) -> Rect {
        if self.minimizable { Rect { w: 24, ..self.title() } } else { self.window.close() }
    }
    pub fn minimize_button(&self) -> Rect {
        let mut r = self.close_button();
        r.x += r.w;
        r
    }
    pub fn maximize_button(&self) -> Rect {
        if !self.minimizable {
            let mut r = self.window.close();
            r.x -= 24;
            return r;
        }
        let mut r = self.minimize_button();
        r.x += r.w;
        r
    }
    pub fn maximize_pressed(&self) -> bool {
        self.capture == Some(Capture::Maximize) && self.maximize_button().contains(self.x, self.y)
    }
    fn toggle_maximize(&mut self) -> Option<api::Event> {
        // Reissue from the committed state if an earlier proposal was lost.
        // Repeated clicks cannot publish geometry before the app acknowledges it.
        let (a, b, w, h) = self.limits?;
        let usable_height=((self.work_area.h-32)/16)*16;
        if self.maximized.is_none() && (b>usable_height || a>self.work_area.w-8) {return None;}
        let (target, maximize, w, h) = if let Some((mut normal, _, _)) = self.maximized {
            let nw = (normal.w - 16).clamp(a, w);
            let nh = (normal.h - 38).clamp(b, h);
            normal.w = nw + 16;
            normal.h = nh + 38;
            (normal, false, nw, nh)
        } else {
            let mut area=self.work_area;
            if area.w>800 || area.h>600 {
                area.w=area.w.min(w+8);area.h=area.h.min(h+32);
            }
            (
                area,
                true,
                w.min(((self.work_area.w-8)/8)*8),
                h.min(usable_height),
            )
        };
        self.placement = Some((target, if maximize { Placement::Maximized } else { Placement::Normal }));
        Some(api::Event {
            kind: api::RESIZE,
            x: w,
            y: h,
            ..api::Event::default()
        })
    }
    pub fn shortcut_placement(&mut self, direction: u16) -> Option<api::Event> {
        let (min_w, min_h, max_w, max_h) = self.limits?;
        if direction == 0x100 {
            return if self.is_maximized() { None } else { self.toggle_maximize() };
        }
        if direction == 0x101 && self.is_maximized() { return self.toggle_maximize(); }
        let (rect, placement) = if direction == 0x101 {
            (self.snapped?, Placement::Normal)
        } else {
            let area = self.work_area;
            let half = area.w / 2;
            let w = ((half - 16) / 8 * 8).min(max_w);
            let h = ((area.h - 38) / 16 * 16).min(max_h);
            if w < min_w || h < min_h { return None; }
            (Rect {
                x: if direction == 0x102 { area.x } else { area.x + area.w - w - 16 },
                y: area.y, w: w + 16, h: h + 38,
            }, Placement::Snapped)
        };
        self.placement = Some((rect, placement));
        Some(api::Event { kind: api::RESIZE, x: rect.w - 16, y: rect.h - 38, ..api::Event::default() })
    }
    /// Publish placement only after the app accepts and surface allocation succeeds.
    pub fn resized(&mut self, w: i32, h: i32) {
        if let Some((rect, placement)) = self.placement.take() {
            let normal = self.maximized.map(|(normal, _, _)| normal)
                .or(self.snapped).unwrap_or(self.window.rect);
            self.maximized = matches!(placement, Placement::Maximized).then_some((normal, w, h));
            self.snapped = matches!(placement, Placement::Snapped).then_some(normal);
            self.window.rect = rect;
        } else {
            self.snapped = None;
            self.window.rect.w = w + 16;
            self.window.rect.h = h + 38;
        }
        self.title_click = None;
    }
    pub fn cancel_resize(&mut self) {
        self.placement = None;
    }
    pub fn preview(&self) -> Option<Rect> {
        self.preview
    }
    pub fn grip(&self) -> Rect {
        let r = self.window.rect;
        Rect {
            x: r.x + r.w - 14,
            y: r.y + r.h - 14,
            w: 14,
            h: 14,
        }
    }
    pub fn minimize_pressed(&self) -> bool {
        self.capture == Some(Capture::Minimize) && self.minimize_button().contains(self.x, self.y)
    }
    pub fn close_pressed(&self) -> bool {
        self.capture == Some(Capture::Close) && self.close_button().contains(self.x, self.y)
    }
    pub fn update(&mut self, input: mouse_packet::Event) -> (bool, Option<api::Event>) {
        self.update_at(input, 0)
    }
    pub fn update_at(
        &mut self,
        input: mouse_packet::Event,
        now: u32,
    ) -> (bool, Option<api::Event>) {
        self.update_with_drag_preview(input, now, false)
    }

    pub fn update_with_drag_preview(
        &mut self,
        input: mouse_packet::Event,
        now: u32,
        outline: bool,
    ) -> (bool, Option<api::Event>) {
        self.update_with_move(input, now, outline, false)
    }
    pub fn update_with_move(&mut self, input: mouse_packet::Event, now: u32, outline: bool, alt: bool)
        -> (bool, Option<api::Event>) {
        let old = (
            self.window,
            self.focused,
            self.close_pressed(),
            self.minimize_pressed(),
            self.maximize_pressed(),
            self.preview,
        );
        let captured = self.capture;
        self.x = (self.x + input.dx as i32).clamp(0, crate::display_layout::width()-1);
        self.y = (self.y + input.dy as i32).clamp(0, crate::display_layout::height()-1);
        let pressed = input.buttons & !self.buttons;
        let released = self.buttons & !input.buttons;
        self.buttons = input.buttons;
        if input.lost {
            self.capture = None;
            self.preview = None;
            self.title_click = None;
            return (
                true,
                Some(api::Event {
                    kind: api::RESET,
                    buttons: input.buttons as u32,
                    ..api::Event::default()
                }),
            );
        }
        if pressed & 1 != 0 {
            self.focused = self.window.rect.contains(self.x, self.y);
            self.capture = if alt && self.client().contains(self.x, self.y)
                && !self.is_maximized() && self.placement.is_none() {
                Some(Capture::Title)
            } else if self.close_button().contains(self.x, self.y) {
                Some(Capture::Close)
            } else if self.limits.is_some() && self.maximize_button().contains(self.x, self.y) {
                Some(Capture::Maximize)
            } else if self.minimizable && self.minimize_button().contains(self.x, self.y) {
                Some(Capture::Minimize)
            } else if self.limits.is_some()
                && !self.is_maximized()
                && self.placement.is_none()
                && self.grip().contains(self.x, self.y)
            {
                Some(Capture::Resize)
            } else if self.title().contains(self.x, self.y) {
                Some(Capture::Title)
            } else if self.client().contains(self.x, self.y) {
                Some(Capture::Client)
            } else {
                None
            };
            self.offset = (self.x - self.window.rect.x, self.y - self.window.rect.y);
            self.press_at = (self.x, self.y);
            self.dragged = false;
            if self.capture != Some(Capture::Title) {
                self.title_click = None;
            }
        }
        if input.buttons & 1 != 0 || released & 1 != 0 {
            if self.capture == Some(Capture::Title) {
                self.dragged |=
                    (self.x - self.press_at.0).abs() > 4 || (self.y - self.press_at.1).abs() > 4;
                if self.dragged && !self.is_maximized() && self.placement.is_none() {
                    let mut r = self.window.rect;
                    r.x = (self.x - self.offset.0).clamp(32 - r.w, self.work_area.x+self.work_area.w-32);
                    r.y = (self.y - self.offset.1).clamp(self.work_area.y,self.work_area.y+self.work_area.h-32);
                    if outline && released & 1 == 0 {
                        self.preview = Some(r);
                    } else {
                        self.window.rect = r;
                        self.preview = None;
                    }
                }
            }
        }
        if released & 1 != 0
            && self.capture == Some(Capture::Minimize)
            && self.minimize_button().contains(self.x, self.y)
        {
            self.window.visible = false;
            self.focused = false;
            self.capture = None;
        }
        let mut resize = None;
        if released & 1 != 0 {
            if self.capture == Some(Capture::Maximize)
                && self.maximize_button().contains(self.x, self.y)
            {
                resize = self.toggle_maximize();
            } else if self.capture == Some(Capture::Title) {
                if !self.dragged && self.title().contains(self.x, self.y) {
                    let double = self.title_click.is_some_and(|(tick, x, y)| {
                        now.wrapping_sub(tick) <= 35
                            && (self.x - x).abs() <= 4
                            && (self.y - y).abs() <= 4
                    });
                    if double {
                        self.title_click = None;
                        resize = self.toggle_maximize();
                    } else {
                        self.title_click = Some((now, self.x, self.y));
                    }
                } else {
                    self.title_click = None;
                }
            }
        }
        if self.capture == Some(Capture::Resize) {
            if let Some((a, b, c, d)) = self.limits {
                let r = self.window.rect;
                let w = (((self.x - r.x + (r.w - self.offset.0) - 16 + 4) / 8) * 8).clamp(a, c);
                let h = (((self.y - r.y + (r.h - self.offset.1) - 38 + 8) / 16) * 16).clamp(b, d);
                self.preview = Some(Rect {
                    w: w + 16,
                    h: h + 38,
                    ..r
                });
                if released & 1 != 0 {
                    if w != r.w - 16 || h != r.h - 38 {
                        resize = Some(api::Event {
                            kind: api::RESIZE,
                            x: w,
                            y: h,
                            ..api::Event::default()
                        });
                    }
                    self.preview = None;
                }
            }
        }
        let client = self.client();
        let mut event = resize;
        if released & 1 != 0
            && self.capture == Some(Capture::Close)
            && self.close_button().contains(self.x, self.y)
        {
            event = Some(api::Event {
                kind: api::CLOSE,
                ..api::Event::default()
            });
        } else if self.capture == Some(Capture::Client)
            || (client.contains(self.x, self.y)
                && self.focused
                && captured.is_none()
                && self.capture.is_none())
        {
            event = Some(api::Event {
                kind: api::POINTER,
                x: self.x - client.x,
                y: self.y - client.y,
                buttons: input.buttons as u32,
                ..api::Event::default()
            });
        }
        if released & 1 != 0 {
            self.capture = None;
        }
        (
            old != (
                self.window,
                self.focused,
                self.close_pressed(),
                self.minimize_pressed(),
                self.maximize_pressed(),
                self.preview,
            ),
            event,
        )
    }
}
