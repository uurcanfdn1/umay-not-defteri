use std::cell::Cell;

use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        UI::{
            Controls::{
                DRAWITEMSTRUCT, ODS_DISABLED, ODS_FOCUS, ODS_SELECTED, TOOLTIPS_CLASSW,
                TTF_IDISHWND, TTF_SUBCLASS, TTM_ADDTOOLW, TTTOOLINFOW, WM_MOUSELEAVE,
            },
            HiDpi::GetDpiForWindow,
            Input::KeyboardAndMouse::{
                GetCapture, ReleaseCapture, SetCapture, TME_LEAVE, TRACKMOUSEEVENT, TrackMouseEvent,
            },
            Shell::{DefSubclassProc, GetWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{PCWSTR, PWSTR, Result, w},
};

use crate::theme::{Palette, rgb};

pub const TAB: u16 = 510;
pub const CLOSE_TAB: u16 = 511;
pub const ADD_TAB: u16 = 512;
pub const TAB_LIST: u16 = 513;
pub const STATUS: u16 = 514;

#[derive(Clone, Copy)]
pub enum Icon {
    New,
    Open,
    Save,
    Undo,
    Redo,
    Cut,
    Copy,
    Paste,
    Find,
    Replace,
    Document,
    Plus,
    Close,
    Down,
}

pub struct Tool {
    pub command: u16,
    pub caption: PCWSTR,
    pub icon: Icon,
    pub separator: bool,
}

#[derive(Clone, Copy)]
pub struct TabButtons {
    pub title: HWND,
    pub close: HWND,
}

impl TabButtons {
    pub fn create(parent: HWND, instance: HINSTANCE) -> Result<Self> {
        let title = button(parent, instance, TAB, w!("Adsız"))?;
        match button(parent, instance, CLOSE_TAB, w!("Sekmeyi kapat")) {
            Ok(close) => Ok(Self { title, close }),
            Err(error) => {
                let _ = unsafe { DestroyWindow(title) };
                Err(error)
            }
        }
    }

    pub fn destroy(self) {
        unsafe {
            let _ = DestroyWindow(self.close);
            let _ = DestroyWindow(self.title);
        }
    }
}

pub struct Chrome {
    pub status: HWND,
    pub add: HWND,
    pub list: HWND,
    tools: Vec<(HWND, &'static Tool)>,
    font: Cell<HFONT>,
    dpi: Cell<u32>,
}

impl Chrome {
    pub fn create(parent: HWND, instance: HINSTANCE, tools: &'static [Tool]) -> Result<Self> {
        let tooltip = unsafe {
            CreateWindowExW(
                WS_EX_TOPMOST,
                TOOLTIPS_CLASSW,
                PCWSTR::null(),
                WS_POPUP | WINDOW_STYLE(1),
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                Some(instance),
                None,
            )
        }
        .ok();
        let mut controls = Vec::with_capacity(tools.len());
        for tool in tools {
            let hwnd = button(parent, instance, tool.command, tool.caption)?;
            tip(tooltip, parent, hwnd, tool.caption);
            controls.push((hwnd, tool));
        }
        let add = button(parent, instance, ADD_TAB, w!("Yeni sekme (Ctrl+T)"))?;
        let list = button(parent, instance, TAB_LIST, w!("Açık sekmeler"))?;
        tip(tooltip, parent, add, w!("Yeni sekme (Ctrl+T)"));
        tip(tooltip, parent, list, w!("Açık sekmeler"));
        let status = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                w!("STATIC"),
                PCWSTR::null(),
                WS_CHILD | WS_VISIBLE | WINDOW_STYLE(13),
                0,
                0,
                0,
                0,
                Some(parent),
                Some(control_id(STATUS)),
                Some(instance),
                None,
            )?
        };
        let chrome = Self {
            status,
            add,
            list,
            tools: controls,
            font: Cell::default(),
            dpi: Cell::default(),
        };
        chrome.update_dpi(parent);
        Ok(chrome)
    }

    pub fn update_dpi(&self, hwnd: HWND) {
        let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96);
        if self.dpi.replace(dpi) == dpi {
            return;
        }
        let mut face = LOGFONTW {
            lfHeight: -self.px(13),
            lfQuality: CLEARTYPE_QUALITY,
            ..Default::default()
        };
        for (slot, unit) in face.lfFaceName.iter_mut().zip("Segoe UI".encode_utf16()) {
            *slot = unit;
        }
        let font = unsafe { CreateFontIndirectW(&face) };
        let old = self.font.replace(font);
        if !old.0.is_null() {
            let _ = unsafe { DeleteObject(old.into()) };
        }
    }

    pub fn px(&self, dip: i32) -> i32 {
        (dip * self.dpi.get() as i32 + 48) / 96
    }

    pub fn editor_top(&self) -> i32 {
        self.px(78)
    }

    pub fn editor_bottom(&self, height: i32) -> i32 {
        (height - self.px(30)).max(self.editor_top())
    }

    pub fn first_tool(&self) -> Option<HWND> {
        self.tools.first().map(|&(hwnd, _)| hwnd)
    }

    pub fn is_tool(&self, hwnd: HWND) -> bool {
        self.tools.iter().any(|&(tool, _)| tool == hwnd)
    }

    pub fn enable(&self, command: u16, enabled: bool) {
        if let Some(&(hwnd, _)) = self.tools.iter().find(|(_, tool)| tool.command == command) {
            let _ =
                unsafe { windows::Win32::UI::Input::KeyboardAndMouse::EnableWindow(hwnd, enabled) };
        }
    }

    pub fn layout(
        &self,
        width: i32,
        height: i32,
        tabs: &[TabButtons],
        active: usize,
        first: &Cell<usize>,
    ) {
        let mut x = self.px(10);
        for &(hwnd, tool) in &self.tools {
            if tool.separator {
                x += self.px(12);
            }
            place(hwnd, x, self.px(4), self.px(34), self.px(33), true);
            x += self.px(36);
        }
        let available = (width - self.px(82)).max(self.px(115));
        let tab_width = self.px(167).min(available);
        let fit = ((available + self.px(4)) / (tab_width + self.px(4))).max(1) as usize;
        let first_tab = first
            .get()
            .min(tabs.len().saturating_sub(fit))
            .min(active)
            .max((active + 1).saturating_sub(fit));
        first.set(first_tab);
        let close_width = self.px(28);
        let mut x = self.px(10);
        let y = self.px(46);
        let h = self.px(32);
        for (index, tab) in tabs.iter().enumerate() {
            let visible = index >= first_tab && index < first_tab + fit;
            place(tab.title, x, y, tab_width - close_width, h, visible);
            place(
                tab.close,
                x + tab_width - close_width,
                y,
                close_width,
                h,
                visible,
            );
            if visible {
                x += tab_width + self.px(4);
            }
        }
        place(
            self.add,
            x + self.px(1),
            y + self.px(1),
            self.px(30),
            self.px(29),
            true,
        );
        place(
            self.list,
            width - self.px(39),
            y + self.px(1),
            self.px(29),
            self.px(29),
            tabs.len() > fit,
        );
        place(
            self.status,
            0,
            self.editor_bottom(height),
            width,
            self.px(30),
            true,
        );
    }

    pub fn background(&self, dc: HDC, area: RECT, palette: Palette, panel: HBRUSH) {
        let colors = colors(palette);
        unsafe {
            FillRect(dc, &area, panel);
        }
        fill(
            dc,
            RECT {
                top: self.px(41),
                bottom: self.editor_top(),
                ..area
            },
            colors.strip,
        );
        fill(
            dc,
            RECT {
                top: self.px(40),
                bottom: self.px(41),
                ..area
            },
            colors.line,
        );
        fill(
            dc,
            RECT {
                top: self.editor_top() - 1,
                bottom: self.editor_top(),
                ..area
            },
            colors.line,
        );
        let mut x = self.px(10);
        for (_, tool) in &self.tools {
            if tool.separator {
                fill(
                    dc,
                    RECT {
                        left: x + self.px(5),
                        right: x + self.px(6),
                        top: self.px(12),
                        bottom: self.px(29),
                    },
                    colors.line,
                );
                x += self.px(12);
            }
            x += self.px(36);
        }
    }

    pub fn paint_button(
        &self,
        item: &DRAWITEMSTRUCT,
        palette: Palette,
        tab_selected: bool,
    ) -> bool {
        let dc = item.hDC;
        let bounds = item.rcItem;
        let colors = colors(palette);
        let id = item.CtlID as u16;
        let hot = hovered(item.hwndItem) || item.itemState.0 & ODS_SELECTED.0 != 0;
        let disabled = item.itemState.0 & ODS_DISABLED.0 != 0;
        let main_text = if disabled {
            colors.disabled
        } else {
            palette.panel_text
        };
        let font = self.font.get();
        let font = if font.0.is_null() {
            unsafe { GetStockObject(DEFAULT_GUI_FONT) }
        } else {
            font.into()
        };
        let old = unsafe { SaveDC(dc) };
        unsafe {
            SelectObject(dc, font);
            SetBkMode(dc, TRANSPARENT);
        }
        if id == TAB || id == CLOSE_TAB {
            let tile = if tab_selected {
                palette.editor
            } else if hot && id == TAB {
                palette.selection
            } else {
                colors.strip
            };
            fill(dc, bounds, tile);
            let left_side = id == TAB;
            let edge = if left_side {
                bounds.left
            } else {
                bounds.right - 1
            };
            fill(
                dc,
                RECT {
                    left: edge,
                    right: edge + 1,
                    ..bounds
                },
                colors.line,
            );
            let top_color = if tab_selected {
                colors.accent
            } else {
                colors.line
            };
            fill(
                dc,
                RECT {
                    bottom: bounds.top + if tab_selected { self.px(2) } else { 1 },
                    ..bounds
                },
                top_color,
            );
            if !tab_selected {
                fill(
                    dc,
                    RECT {
                        top: bounds.bottom - 1,
                        ..bounds
                    },
                    colors.line,
                );
            }
            if left_side {
                let label = window_label(item.hwndItem);
                let dirty = label.first() == Some(&42);
                let icon_area = RECT {
                    left: bounds.left + self.px(8),
                    right: bounds.left + self.px(26),
                    ..bounds
                };
                if dirty {
                    let d = self.px(7);
                    let l = (icon_area.left + icon_area.right - d) / 2;
                    let t = (icon_area.top + icon_area.bottom - d) / 2;
                    round(
                        dc,
                        RECT {
                            left: l,
                            top: t,
                            right: l + d,
                            bottom: t + d,
                        },
                        d,
                        colors.accent,
                    );
                } else {
                    glyph(
                        dc,
                        icon_area,
                        self.px(15),
                        Icon::Document,
                        if tab_selected {
                            colors.accent
                        } else {
                            main_text
                        },
                    );
                }
                let mut text_area = RECT {
                    left: bounds.left + self.px(30),
                    right: bounds.right - self.px(3),
                    ..bounds
                };
                draw_text(
                    dc,
                    &label[usize::from(dirty)..],
                    &mut text_area,
                    main_text,
                    DT_LEFT | DT_END_ELLIPSIS,
                );
            } else {
                let target = inset(bounds, self.px(4), self.px(5));
                if hot {
                    round(dc, target, self.px(7), palette.selection);
                }
                glyph(dc, target, self.px(13), Icon::Close, main_text);
            }
        } else if let Some(icon) = match id {
            ADD_TAB => Some(Icon::Plus),
            TAB_LIST => Some(Icon::Down),
            _ => self
                .tools
                .iter()
                .find(|(_, tool)| tool.command == id)
                .map(|(_, tool)| tool.icon),
        } {
            fill(
                dc,
                bounds,
                if id == ADD_TAB || id == TAB_LIST {
                    colors.strip
                } else {
                    palette.panel
                },
            );
            if hot && !disabled {
                round(dc, inset(bounds, 1, 1), self.px(8), palette.selection);
            }
            glyph(dc, bounds, self.px(17), icon, main_text);
        } else {
            let _ = unsafe { RestoreDC(dc, old) };
            return false;
        }
        if item.itemState.0 & ODS_FOCUS.0 != 0 {
            unsafe {
                let _ = DrawFocusRect(dc, &inset(bounds, 3, 3));
            }
        }
        let _ = unsafe { RestoreDC(dc, old) };
        true
    }

    pub fn paint_status(&self, item: &DRAWITEMSTRUCT, palette: Palette, panel: HBRUSH) {
        let dc = item.hDC;
        let r = item.rcItem;
        let colors = colors(palette);
        let old = unsafe { SaveDC(dc) };
        unsafe {
            FillRect(dc, &r, panel);
            if !self.font.get().0.is_null() {
                SelectObject(dc, self.font.get().into());
            }
            SetBkMode(dc, TRANSPARENT);
        }
        fill(
            dc,
            RECT {
                bottom: r.top + 1,
                ..r
            },
            colors.line,
        );
        let text = window_label(item.hwndItem);
        let mut parts = text.split(|&ch| ch == 9);
        if let Some(kind) = parts.next() {
            let icon_area = RECT {
                left: r.left + self.px(10),
                right: r.left + self.px(27),
                ..r
            };
            glyph(dc, icon_area, self.px(13), Icon::Document, colors.accent);
            let mut left = RECT {
                left: r.left + self.px(33),
                right: r.right - self.px(267),
                ..r
            };
            draw_text(
                dc,
                kind,
                &mut left,
                palette.panel_text,
                DT_LEFT | DT_END_ELLIPSIS,
            );
        }
        let mut right = r.right - self.px(12);
        let values: Vec<_> = parts.collect();
        for (index, value) in values.iter().rev().enumerate() {
            let mut size = windows::Win32::Foundation::SIZE::default();
            unsafe {
                let _ = GetTextExtentPoint32W(dc, value, &mut size);
            }
            let mut slot = RECT {
                left: right - size.cx,
                right,
                ..r
            };
            draw_text(dc, value, &mut slot, palette.panel_text, DT_RIGHT);
            right = slot.left - self.px(11);
            if index + 1 < values.len() {
                fill(
                    dc,
                    RECT {
                        left: right,
                        right: right + 1,
                        top: r.top + self.px(8),
                        bottom: r.bottom - self.px(8),
                    },
                    colors.line,
                );
                right -= self.px(11);
            }
        }
        let _ = unsafe { RestoreDC(dc, old) };
    }
}

impl Drop for Chrome {
    fn drop(&mut self) {
        let font = self.font.get();
        if !font.0.is_null() {
            let _ = unsafe { DeleteObject(font.into()) };
        }
    }
}

struct ChromeColors {
    strip: COLORREF,
    line: COLORREF,
    accent: COLORREF,
    disabled: COLORREF,
}

fn colors(palette: Palette) -> ChromeColors {
    if palette.contrast {
        ChromeColors {
            strip: palette.panel,
            line: palette.chrome_line(),
            accent: palette.panel_text,
            disabled: COLORREF(unsafe { GetSysColor(COLOR_GRAYTEXT) }),
        }
    } else if palette.dark {
        ChromeColors {
            strip: rgb(26, 31, 38),
            line: palette.chrome_line(),
            accent: rgb(107, 204, 183),
            disabled: rgb(116, 129, 145),
        }
    } else {
        ChromeColors {
            strip: rgb(232, 237, 242),
            line: palette.chrome_line(),
            accent: rgb(30, 111, 101),
            disabled: rgb(124, 138, 151),
        }
    }
}

fn button(parent: HWND, instance: HINSTANCE, id: u16, caption: PCWSTR) -> Result<HWND> {
    let hwnd = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            w!("BUTTON"),
            caption,
            WS_CHILD | WS_TABSTOP | WINDOW_STYLE(BS_OWNERDRAW as u32),
            0,
            0,
            0,
            0,
            Some(parent),
            Some(control_id(id)),
            Some(instance),
            None,
        )?
    };
    let _ = unsafe { SetWindowSubclass(hwnd, Some(hover_proc), 1, 0) };
    Ok(hwnd)
}

fn control_id(id: u16) -> HMENU {
    HMENU(std::ptr::without_provenance_mut(usize::from(id)))
}

fn place(hwnd: HWND, x: i32, y: i32, width: i32, height: i32, visible: bool) {
    let visibility = if visible {
        SWP_SHOWWINDOW
    } else {
        SWP_HIDEWINDOW
    };
    let _ = unsafe {
        SetWindowPos(
            hwnd,
            None,
            x,
            y,
            width.max(0),
            height.max(0),
            SWP_NOZORDER | SWP_NOACTIVATE | visibility,
        )
    };
}

fn tip(tooltip: Option<HWND>, parent: HWND, hwnd: HWND, caption: PCWSTR) {
    let Some(tooltip) = tooltip else { return };
    let mut data = TTTOOLINFOW {
        cbSize: size_of::<TTTOOLINFOW>() as u32,
        uFlags: TTF_IDISHWND | TTF_SUBCLASS,
        hwnd: parent,
        uId: hwnd.0 as usize,
        lpszText: PWSTR(caption.0.cast_mut()),
        ..Default::default()
    };
    unsafe {
        SendMessageW(
            tooltip,
            TTM_ADDTOOLW,
            None,
            Some(LPARAM(&raw mut data as isize)),
        );
    }
}

fn hovered(hwnd: HWND) -> bool {
    let mut hot = 0;
    unsafe { GetWindowSubclass(hwnd, Some(hover_proc), 1, Some(&mut hot)).as_bool() && hot != 0 }
}

unsafe extern "system" fn hover_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    id: usize,
    hot: usize,
) -> LRESULT {
    if matches!(message, WM_MBUTTONDOWN | WM_MBUTTONUP)
        && matches!(unsafe { GetDlgCtrlID(hwnd) } as u16, TAB | CLOSE_TAB)
    {
        if message == WM_MBUTTONDOWN {
            unsafe { SetCapture(hwnd) };
        } else if unsafe { GetCapture() } == hwnd {
            let _ = unsafe { ReleaseCapture() };
            let point = POINT {
                x: lparam.0 as i16 as i32,
                y: (lparam.0 >> 16) as i16 as i32,
            };
            let mut bounds = RECT::default();
            if unsafe { GetClientRect(hwnd, &mut bounds) }.is_ok()
                && unsafe { PtInRect(&bounds, point) }.as_bool()
                && let Ok(parent) = unsafe { GetParent(hwnd) }
            {
                let _ = unsafe {
                    PostMessageW(
                        Some(parent),
                        WM_COMMAND,
                        WPARAM(usize::from(CLOSE_TAB)),
                        LPARAM(hwnd.0 as isize),
                    )
                };
            }
        }
        return LRESULT(0);
    }
    if message == WM_MOUSEMOVE && hot == 0 {
        let mut tracking = TRACKMOUSEEVENT {
            cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
            dwFlags: TME_LEAVE,
            hwndTrack: hwnd,
            dwHoverTime: 0,
        };
        if unsafe { TrackMouseEvent(&mut tracking) }.is_ok() {
            unsafe {
                let _ = SetWindowSubclass(hwnd, Some(hover_proc), id, 1);
                let _ = InvalidateRect(Some(hwnd), None, false);
            }
        }
    } else if message == WM_MOUSELEAVE {
        unsafe {
            let _ = SetWindowSubclass(hwnd, Some(hover_proc), id, 0);
            let _ = InvalidateRect(Some(hwnd), None, false);
        }
    }
    unsafe { DefSubclassProc(hwnd, message, wparam, lparam) }
}

fn window_label(hwnd: HWND) -> Vec<u16> {
    let length = unsafe { GetWindowTextLengthW(hwnd) }.max(0) as usize;
    let mut buffer = vec![0; length + 1];
    let written = unsafe { GetWindowTextW(hwnd, &mut buffer) };
    buffer.truncate(written.max(0) as usize);
    buffer
}

fn draw_text(dc: HDC, text: &[u16], rect: &mut RECT, color: COLORREF, flags: DRAW_TEXT_FORMAT) {
    unsafe {
        SetTextColor(dc, color);
        DrawTextW(
            dc,
            &mut text.to_vec(),
            rect,
            DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | flags,
        );
    }
}

fn inset(r: RECT, x: i32, y: i32) -> RECT {
    RECT {
        left: r.left + x,
        right: r.right - x,
        top: r.top + y,
        bottom: r.bottom - y,
    }
}

fn fill(dc: HDC, rect: RECT, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        FillRect(dc, &rect, brush);
        let _ = DeleteObject(brush.into());
    }
}

fn round(dc: HDC, r: RECT, diameter: i32, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let old = SelectObject(dc, brush.into());
        let _ = RoundRect(dc, r.left, r.top, r.right, r.bottom, diameter, diameter);
        SelectObject(dc, old);
        SelectObject(dc, pen);
        let _ = DeleteObject(brush.into());
    }
}

fn glyph(dc: HDC, r: RECT, size: i32, icon: Icon, color: COLORREF) {
    let x = (r.left + r.right - size) / 2;
    let y = (r.top + r.bottom - size) / 2;
    let span = |unit| (size * unit + 8) / 16;
    let paths: &[&[(i32, i32)]] = match icon {
        Icon::New => &[
            &[(3, 1), (10, 1), (13, 4), (13, 15), (3, 15), (3, 1)],
            &[(10, 1), (10, 4), (13, 4)],
            &[(5, 9), (11, 9)],
            &[(8, 6), (8, 12)],
        ],
        Icon::Open => &[
            &[(1, 13), (1, 4), (6, 4), (8, 6), (14, 6)],
            &[(1, 13), (4, 7), (15, 7), (12, 13), (1, 13)],
        ],
        Icon::Save => &[
            &[(2, 1), (11, 1), (14, 4), (14, 15), (2, 15), (2, 1)],
            &[(5, 1), (5, 6), (11, 6), (11, 1)],
            &[(5, 15), (5, 10), (11, 10), (11, 15)],
        ],
        Icon::Undo => &[
            &[(6, 2), (2, 6), (6, 10)],
            &[(2, 6), (10, 6), (13, 8), (14, 11), (14, 14)],
        ],
        Icon::Redo => &[
            &[(10, 2), (14, 6), (10, 10)],
            &[(14, 6), (6, 6), (3, 8), (2, 11), (2, 14)],
        ],
        Icon::Cut => &[
            &[(4, 13), (13, 2)],
            &[(4, 3), (13, 14)],
            &[
                (4, 2),
                (2, 2),
                (1, 3),
                (1, 5),
                (3, 6),
                (5, 5),
                (5, 3),
                (4, 2),
            ],
            &[
                (4, 10),
                (2, 10),
                (1, 12),
                (1, 14),
                (3, 15),
                (5, 14),
                (5, 12),
                (4, 10),
            ],
        ],
        Icon::Copy => &[
            &[(5, 5), (14, 5), (14, 15), (5, 15), (5, 5)],
            &[(2, 12), (2, 1), (11, 1), (11, 3)],
        ],
        Icon::Paste => &[
            &[(5, 4), (2, 4), (2, 15), (14, 15), (14, 4), (11, 4)],
            &[(5, 2), (11, 2), (11, 6), (5, 6), (5, 2)],
            &[(5, 9), (11, 9)],
            &[(5, 12), (10, 12)],
        ],
        Icon::Find => &[
            &[(10, 10), (15, 15)],
            &[
                (4, 1),
                (9, 1),
                (12, 4),
                (12, 8),
                (9, 11),
                (4, 11),
                (1, 8),
                (1, 4),
                (4, 1),
            ],
        ],
        Icon::Replace => &[
            &[(2, 5), (4, 2), (11, 2), (14, 5)],
            &[(11, 5), (14, 5), (14, 2)],
            &[(14, 11), (12, 14), (5, 14), (2, 11)],
            &[(5, 11), (2, 11), (2, 14)],
        ],
        Icon::Document => &[
            &[(3, 1), (10, 1), (13, 4), (13, 15), (3, 15), (3, 1)],
            &[(10, 1), (10, 4), (13, 4)],
            &[(5, 8), (11, 8)],
            &[(5, 11), (10, 11)],
        ],
        Icon::Plus => &[&[(3, 8), (14, 8)], &[(8, 3), (8, 14)]],
        Icon::Close => &[&[(4, 4), (13, 13)], &[(13, 4), (4, 13)]],
        Icon::Down => &[&[(3, 6), (8, 11), (13, 6)]],
    };
    unsafe {
        let pen = CreatePen(PS_SOLID, (size / 15).max(1), color);
        let old = SelectObject(dc, pen.into());
        for path in paths {
            for (index, &(gx, gy)) in path.iter().enumerate() {
                if index == 0 {
                    let _ = MoveToEx(dc, x + span(gx), y + span(gy), None);
                } else {
                    let _ = LineTo(dc, x + span(gx), y + span(gy));
                }
            }
        }
        SelectObject(dc, old);
        let _ = DeleteObject(pen.into());
    }
}
