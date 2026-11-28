use std::cell::Cell;

use windows::{
    UI::ViewManagement::{UIColorType, UISettings},
    Win32::{
        Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM},
        Graphics::{Dwm::*, Gdi::*},
        UI::{
            Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW},
            Controls::{
                DRAWITEMSTRUCT, MEASUREITEMSTRUCT, ODS_CHECKED, ODS_DISABLED, ODS_GRAYED,
                ODS_HOTLIGHT, ODS_NOACCEL, ODS_SELECTED, ODT_MENU,
            },
            HiDpi::GetDpiForWindow,
            Shell::{DefSubclassProc, GetWindowSubclass, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{BOOL, PCWSTR, PWSTR, Result, w},
};

use crate::settings::Theme;

const SEPARATOR: usize = 2;

#[derive(Clone, Copy)]
struct PopupAppearance {
    rounding: i32,
    frame: Option<COLORREF>,
}

impl PopupAppearance {
    fn new(owner: HWND, palette: Palette) -> Self {
        Self {
            rounding: menu_scale(owner)(if palette.dark { 24 } else { 12 }),
            frame: palette.dark.then(|| palette.chrome_line()),
        }
    }
}

thread_local! {
    static POPUP_APPEARANCE: Cell<Option<PopupAppearance>> = const { Cell::new(None) };
    static PREPARING_POPUP: Cell<bool> = const { Cell::new(false) };
}

pub struct PopupScope(HHOOK);

impl PopupScope {
    pub fn start(owner: HWND, palette: Palette) -> Option<Self> {
        if palette.contrast {
            return None;
        }
        let thread = unsafe { GetWindowThreadProcessId(owner, None) };
        if thread == 0 {
            return None;
        }
        let hook =
            unsafe { SetWindowsHookExW(WH_CALLWNDPROC, Some(prepare_popup_message), None, thread) }
                .ok()?;
        POPUP_APPEARANCE.set(Some(PopupAppearance::new(owner, palette)));
        Some(Self(hook))
    }
}

impl Drop for PopupScope {
    fn drop(&mut self) {
        POPUP_APPEARANCE.set(None);
        let _ = unsafe { UnhookWindowsHookEx(self.0) };
    }
}

unsafe extern "system" fn prepare_popup_message(
    code: i32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if code == HC_ACTION as i32
        && lparam.0 != 0
        && let Some(appearance) = POPUP_APPEARANCE.get()
    {
        let message = unsafe { &*(lparam.0 as *const CWPSTRUCT) };
        if matches!(
            message.message,
            WM_WINDOWPOSCHANGING | WM_WINDOWPOSCHANGED | WM_NCPAINT | WM_PRINT | WM_PAINT
        ) && !PREPARING_POPUP.get()
            && is_menu_window(message.hwnd)
        {
            prepare_popup(message.hwnd, appearance, false);
        }
    }
    unsafe { CallNextHookEx(None, code, wparam, lparam) }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub struct Palette {
    pub dark: bool,
    pub contrast: bool,
    pub editor: COLORREF,
    pub text: COLORREF,
    pub panel: COLORREF,
    pub panel_text: COLORREF,
    pub selection: COLORREF,
    pub selection_text: COLORREF,
}

/// The label must stay valid until the item is removed or the menu is destroyed.
pub unsafe fn style_menu_item(menu: HMENU, position: u32, label: PCWSTR, bar: bool) -> Result<()> {
    // The low bit distinguishes menu-bar items.
    let data = label.0 as usize | usize::from(bar);
    let info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_DATA | MIIM_STRING,
        fType: MFT_OWNERDRAW,
        dwItemData: data,
        dwTypeData: PWSTR(label.0.cast_mut()),
        ..Default::default()
    };
    unsafe { SetMenuItemInfoW(menu, position, true, &info) }
}

pub fn style_menu_separator(menu: HMENU, position: u32) -> Result<()> {
    let info = MENUITEMINFOW {
        cbSize: size_of::<MENUITEMINFOW>() as u32,
        fMask: MIIM_FTYPE | MIIM_DATA,
        fType: MFT_OWNERDRAW | MFT_SEPARATOR,
        dwItemData: SEPARATOR,
        ..Default::default()
    };
    unsafe { SetMenuItemInfoW(menu, position, true, &info) }
}

pub fn paint_menu_background(hwnd: HWND, bar: HBRUSH, popup: HBRUSH) {
    let menu = unsafe { GetMenu(hwnd) };
    paint_popup_background(menu, bar);
    for position in 0..unsafe { GetMenuItemCount(Some(menu)) } {
        let submenu = unsafe { GetSubMenu(menu, position) };
        paint_popup_background(submenu, popup);
    }
}

pub fn paint_popup_background(menu: HMENU, brush: HBRUSH) {
    if !menu.0.is_null() && !brush.0.is_null() {
        let info = MENUINFO {
            cbSize: size_of::<MENUINFO>() as u32,
            fMask: MIM_BACKGROUND,
            hbrBack: brush,
            ..Default::default()
        };
        let _ = unsafe { SetMenuInfo(menu, &info) };
    }
}

pub fn measure_menu(hwnd: HWND, item: &mut MEASUREITEMSTRUCT) -> bool {
    if item.CtlType != ODT_MENU || item.itemData == 0 {
        return false;
    }
    let px = menu_scale(hwnd);
    if item.itemData == SEPARATOR {
        item.itemWidth = 0;
        item.itemHeight = px(9) as u32;
        return true;
    }
    let bar = item.itemData & 1 != 0;
    let label = unsafe { menu_label(item.itemData) };
    let visible: Vec<_> = label
        .iter()
        .copied()
        .filter(|&unit| unit != 38 && unit != 9)
        .collect();
    let mut size = SIZE::default();
    unsafe {
        let dc = GetDC(Some(hwnd));
        let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
        let _ = GetTextExtentPoint32W(dc, &visible, &mut size);
        SelectObject(dc, old);
        ReleaseDC(Some(hwnd), dc);
    }
    let padding = if bar { px(18) } else { px(74) };
    item.itemWidth = (size.cx + padding).max(px(if bar { 32 } else { 155 })) as u32;
    item.itemHeight =
        (size.cy + px(if bar { 6 } else { 14 })).max(px(if bar { 23 } else { 30 })) as u32;
    true
}

pub fn draw_menu(
    hwnd: HWND,
    item: &DRAWITEMSTRUCT,
    palette: Palette,
    bar_brush: HBRUSH,
    popup_brush: HBRUSH,
) -> bool {
    if item.CtlType != ODT_MENU || item.itemData == 0 {
        return false;
    }
    let dc = item.hDC;
    let px = menu_scale(hwnd);
    let bar = item.itemData & 1 != 0;
    let is_disabled = item.itemState.0 & (ODS_DISABLED.0 | ODS_GRAYED.0) != 0;
    let active = !is_disabled && item.itemState.0 & (ODS_SELECTED.0 | ODS_HOTLIGHT.0) != 0;
    unsafe { FillRect(dc, &item.rcItem, if bar { bar_brush } else { popup_brush }) };
    if !bar && !palette.contrast {
        let popup = unsafe { WindowFromDC(dc) };
        if is_menu_window(popup) {
            prepare_popup(popup, PopupAppearance::new(hwnd, palette), true);
        }
    }
    if item.itemData == SEPARATOR {
        let center = (item.rcItem.top + item.rcItem.bottom) / 2;
        let line = RECT {
            left: item.rcItem.left + px(13),
            right: item.rcItem.right - px(13),
            top: center,
            bottom: center + px(1),
        };
        let color = palette.chrome_line();
        unsafe {
            let divider = CreateSolidBrush(color);
            FillRect(dc, &line, divider);
            let _ = DeleteObject(divider.into());
        }
        return true;
    }
    let label = unsafe { menu_label(item.itemData) };
    let mut parts = label.splitn(2, |&unit| unit == 9);
    let mut text = parts.next().unwrap_or_default().to_vec();
    let mut bounds = item.rcItem;
    bounds.left += px(if bar { 8 } else { 29 });
    bounds.right -= px(if bar { 6 } else { 16 });
    let mut flags = DT_SINGLELINE | DT_VCENTER;
    if item.itemState.0 & ODS_NOACCEL.0 != 0 {
        flags |= DT_HIDEPREFIX;
    }
    unsafe {
        if active {
            if palette.contrast {
                let selected = CreateSolidBrush(palette.selection);
                FillRect(dc, &item.rcItem, selected);
                let _ = DeleteObject(selected.into());
            } else {
                let inset_x = px(if bar { 2 } else { 5 });
                let area = RECT {
                    left: item.rcItem.left + inset_x,
                    right: item.rcItem.right - inset_x,
                    top: item.rcItem.top + px(2),
                    bottom: item.rcItem.bottom - px(2),
                };
                fill_round(dc, area, px(8), palette.selection);
            }
        }
        let old = SelectObject(dc, GetStockObject(DEFAULT_GUI_FONT));
        let muted = if palette.contrast {
            palette.panel_text
        } else if palette.dark {
            rgb(166, 181, 197)
        } else {
            rgb(77, 96, 113)
        };
        let old_color = SetTextColor(
            dc,
            if is_disabled {
                COLORREF(GetSysColor(COLOR_GRAYTEXT))
            } else if active {
                palette.selection_text
            } else {
                palette.panel_text
            },
        );
        let old_mode = SetBkMode(dc, TRANSPARENT);
        DrawTextW(dc, &mut text, &mut bounds, flags | DT_LEFT);
        if let Some(accelerator) = parts.next() {
            if !active && !is_disabled {
                SetTextColor(dc, muted);
            }
            DrawTextW(dc, &mut accelerator.to_vec(), &mut bounds, flags | DT_RIGHT);
        }
        if !bar && item.itemState.0 & ODS_CHECKED.0 != 0 {
            let mut mark = [0x2713];
            let mut mark_area = RECT {
                left: item.rcItem.left + px(6),
                right: item.rcItem.left + px(24),
                ..item.rcItem
            };
            let mark_color = if active || palette.contrast {
                palette.selection_text
            } else if palette.dark {
                rgb(116, 211, 191)
            } else {
                rgb(28, 112, 99)
            };
            SetTextColor(
                dc,
                if palette.contrast && !active {
                    palette.panel_text
                } else {
                    mark_color
                },
            );
            DrawTextW(dc, &mut mark, &mut mark_area, flags | DT_CENTER);
        }
        SetBkMode(dc, BACKGROUND_MODE(old_mode as u32));
        SetTextColor(dc, old_color);
        SelectObject(dc, old);
    }
    true
}

fn menu_scale(hwnd: HWND) -> impl Fn(i32) -> i32 {
    let dpi = unsafe { GetDpiForWindow(hwnd) }.max(96) as i32;
    move |dip| (dip * dpi + 48) / 96
}

fn fill_round(dc: HDC, bounds: RECT, diameter: i32, color: COLORREF) {
    unsafe {
        let brush = CreateSolidBrush(color);
        let previous_brush = SelectObject(dc, brush.into());
        let previous_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let _ = RoundRect(
            dc,
            bounds.left,
            bounds.top,
            bounds.right,
            bounds.bottom,
            diameter,
            diameter,
        );
        SelectObject(dc, previous_pen);
        SelectObject(dc, previous_brush);
        let _ = DeleteObject(brush.into());
    }
}

fn is_menu_window(hwnd: HWND) -> bool {
    let mut class = [0; 16];
    let menu_class = w!("#32768");
    let expected = unsafe { menu_class.as_wide() };
    !hwnd.0.is_null()
        && unsafe { GetClassNameW(hwnd, &mut class) } as usize == expected.len()
        && &class[..expected.len()] == expected
}

fn prepare_popup(popup: HWND, appearance: PopupAppearance, repaint: bool) {
    // Changing the window region can itself send window-position messages.
    if PREPARING_POPUP.replace(true) {
        return;
    }
    if let Some(color) = appearance.frame
        && !unsafe { GetWindowSubclass(popup, Some(popup_proc), 1, None) }.as_bool()
        && unsafe { SetWindowSubclass(popup, Some(popup_proc), 1, color.0 as usize) }.as_bool()
        && repaint
    {
        paint_window_edge(popup, None, color, true);
    }
    round_popup(popup, appearance.rounding);
    PREPARING_POPUP.set(false);
}

fn round_popup(popup: HWND, diameter: i32) {
    let mut bounds = RECT::default();
    if unsafe { GetWindowRect(popup, &mut bounds) }.is_err() {
        return;
    }
    let width = bounds.right - bounds.left;
    let height = bounds.bottom - bounds.top;
    if width < diameter || height < diameter {
        return;
    }
    let mut clip = RECT::default();
    if unsafe { GetWindowRgnBox(popup, &mut clip) } == COMPLEXREGION
        && clip.left == 0
        && clip.top == 0
        && clip.right == width
        && clip.bottom == height
    {
        return;
    }
    let region = unsafe { CreateRoundRectRgn(0, 0, width + 1, height + 1, diameter, diameter) };
    if !region.0.is_null() && unsafe { SetWindowRgn(popup, Some(region), false) } == 0 {
        let _ = unsafe { DeleteObject(region.into()) };
    }
}

unsafe extern "system" fn popup_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    color: usize,
) -> LRESULT {
    let result = unsafe { DefSubclassProc(hwnd, message, wparam, lparam) };
    if message == WM_NCPAINT || message == WM_PRINT && lparam.0 & PRF_NONCLIENT as isize != 0 {
        let dc = (message == WM_PRINT).then_some(HDC(wparam.0 as *mut std::ffi::c_void));
        paint_window_edge(hwnd, dc, COLORREF(color as u32), true);
    }
    result
}

pub fn paint_window_edge(hwnd: HWND, output: Option<HDC>, color: COLORREF, popup: bool) {
    let mut bounds = RECT::default();
    let mut client = RECT::default();
    let mut origin = POINT::default();
    unsafe {
        if GetWindowRect(hwnd, &mut bounds).is_err()
            || GetClientRect(hwnd, &mut client).is_err()
            || !ClientToScreen(hwnd, &mut origin).as_bool()
        {
            return;
        }
        let left = origin.x - bounds.left;
        let top = origin.y - bounds.top;
        let width = bounds.right - bounds.left;
        let height = bounds.bottom - bounds.top;
        if top <= 0 || client.right <= 0 || width <= 0 || height <= 0 {
            return;
        }
        let dc = output.unwrap_or_else(|| GetWindowDC(Some(hwnd)));
        if dc.0.is_null() {
            return;
        }
        let brush = CreateSolidBrush(color);
        let right = left + client.right;
        let bottom = top + client.bottom;
        if popup {
            for strip in [
                RECT {
                    left: 0,
                    top: 0,
                    right: width,
                    bottom: top,
                },
                RECT {
                    left: 0,
                    top,
                    right: left,
                    bottom,
                },
                RECT {
                    left: right,
                    top,
                    right: width,
                    bottom,
                },
                RECT {
                    left: 0,
                    top: bottom,
                    right: width,
                    bottom: height,
                },
            ] {
                FillRect(dc, &strip, brush);
            }
        } else {
            FillRect(
                dc,
                &RECT {
                    left,
                    right,
                    top: top - 1,
                    bottom: top,
                },
                brush,
            );
        }
        let _ = DeleteObject(brush.into());
        if output.is_none() {
            ReleaseDC(Some(hwnd), dc);
        }
    }
}

pub fn menu_mnemonic(menu: HMENU, unit: u16) -> Option<LRESULT> {
    let key = char::from_u32(u32::from(unit))?.to_lowercase().next()?;
    let mut hits = Vec::new();
    for index in 0..unsafe { GetMenuItemCount(Some(menu)) } {
        let mut info = MENUITEMINFOW {
            cbSize: size_of::<MENUITEMINFOW>() as u32,
            fMask: MIIM_DATA | MIIM_SUBMENU | MIIM_FTYPE,
            ..Default::default()
        };
        if unsafe { GetMenuItemInfoW(menu, index as u32, true, &mut info) }.is_err()
            || !info.fType.contains(MFT_OWNERDRAW)
            || info.dwItemData == 0
            || info.dwItemData == SEPARATOR
        {
            continue;
        }
        let mnemonic = unsafe { menu_label(info.dwItemData) }
            .splitn(2, |&unit| unit == 38)
            .nth(1)
            .and_then(|suffix| suffix.first())
            .and_then(|&unit| char::from_u32(u32::from(unit)))
            .and_then(|character| character.to_lowercase().next());
        if mnemonic == Some(key) {
            hits.push((index, !info.hSubMenu.0.is_null()));
        }
    }
    let &(index, submenu) = hits.first()?;
    let action = if hits.len() == 1 && !submenu {
        MNC_EXECUTE
    } else {
        MNC_SELECT
    };
    Some(LRESULT(((action << 16) | index as u32) as isize))
}

unsafe fn menu_label<'a>(data: usize) -> &'a [u16] {
    // Windows retrieves the label while its owning menu and buffer are still live.
    let text = PCWSTR((data & !1) as *const u16);
    unsafe { std::slice::from_raw_parts(text.0, text.len()) }
}

pub const fn rgb(r: u8, g: u8, b: u8) -> COLORREF {
    COLORREF(r as u32 | (g as u32) << 8 | (b as u32) << 16)
}

impl Palette {
    pub fn chrome_line(self) -> COLORREF {
        if self.contrast {
            self.panel_text
        } else if self.dark {
            rgb(58, 67, 78)
        } else {
            rgb(203, 213, 223)
        }
    }

    pub fn popup_surface(self) -> COLORREF {
        if self.dark && !self.contrast {
            self.editor
        } else {
            self.panel
        }
    }

    pub fn resolve(theme: Theme, ui: Option<&UISettings>) -> Self {
        let mut contrast = HIGHCONTRASTW {
            cbSize: size_of::<HIGHCONTRASTW>() as u32,
            ..Default::default()
        };
        let enabled = unsafe {
            SystemParametersInfoW(
                SPI_GETHIGHCONTRAST,
                contrast.cbSize,
                Some((&raw mut contrast).cast()),
                SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
            )
        }
        .is_ok()
            && contrast.dwFlags.contains(HCF_HIGHCONTRASTON);
        if enabled {
            return unsafe {
                Self {
                    dark: false,
                    contrast: true,
                    editor: COLORREF(GetSysColor(COLOR_WINDOW)),
                    text: COLORREF(GetSysColor(COLOR_WINDOWTEXT)),
                    panel: COLORREF(GetSysColor(COLOR_BTNFACE)),
                    panel_text: COLORREF(GetSysColor(COLOR_BTNTEXT)),
                    selection: COLORREF(GetSysColor(COLOR_HIGHLIGHT)),
                    selection_text: COLORREF(GetSysColor(COLOR_HIGHLIGHTTEXT)),
                }
            };
        }
        let dark = match theme {
            Theme::Dark => true,
            Theme::Light => false,
            Theme::System => ui
                .and_then(|ui| ui.GetColorValue(UIColorType::Foreground).ok())
                .is_some_and(|color| {
                    5 * u32::from(color.G) + 2 * u32::from(color.R) + u32::from(color.B) > 8 * 128
                }),
        };
        if dark {
            Self {
                dark,
                contrast: false,
                editor: rgb(34, 39, 48),
                text: rgb(226, 232, 239),
                panel: rgb(28, 32, 39),
                panel_text: rgb(214, 222, 232),
                selection: rgb(62, 74, 90),
                selection_text: rgb(255, 255, 255),
            }
        } else {
            Self {
                dark,
                contrast: false,
                editor: rgb(255, 255, 255),
                text: rgb(35, 40, 48),
                panel: rgb(243, 245, 248),
                panel_text: rgb(45, 54, 65),
                selection: rgb(218, 231, 244),
                selection_text: rgb(24, 41, 61),
            }
        }
    }

    pub fn apply_frame(self, hwnd: HWND) {
        let immersive = BOOL::from(self.dark && !self.contrast);
        let default = COLORREF(0xffff_ffff);
        let caption = if self.contrast { default } else { self.panel };
        let text = if self.contrast {
            default
        } else {
            self.panel_text
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_USE_IMMERSIVE_DARK_MODE,
                (&raw const immersive).cast(),
                size_of_val(&immersive) as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_CAPTION_COLOR,
                (&raw const caption).cast(),
                size_of_val(&caption) as u32,
            );
            let _ = DwmSetWindowAttribute(
                hwnd,
                DWMWA_TEXT_COLOR,
                (&raw const text).cast(),
                size_of_val(&text) as u32,
            );
        }
    }
}
