use std::{
    cell::{Cell, OnceCell, Ref, RefCell, RefMut, UnsafeCell},
    ffi::{OsString, c_void},
    os::windows::ffi::{OsStrExt, OsStringExt},
    path::{Path, PathBuf},
};

use windows::{
    Foundation::TypedEventHandler,
    UI::ViewManagement::UISettings,
    Win32::{
        Foundation::{HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM},
        Graphics::Gdi::*,
        System::LibraryLoader::{GetModuleHandleW, LOAD_LIBRARY_SEARCH_SYSTEM32, LoadLibraryExW},
        System::WinRT::{RO_INIT_SINGLETHREADED, RoInitialize, RoUninitialize},
        UI::{
            Controls::{
                DRAWITEMSTRUCT,
                Dialogs::*,
                EM_CANUNDO, EM_UNDO, MEASUREITEMSTRUCT, NMHDR,
                RichEdit::{CHARRANGE, EM_CANREDO, EM_REDO, EM_SETBKGNDCOLOR, EN_SELCHANGE},
                SetWindowTheme,
            },
            HiDpi::{DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetProcessDpiAwarenessContext},
            Input::KeyboardAndMouse::{GetFocus, SetFocus, VK_F6, VK_TAB},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, IInspectable, PCWSTR, PWSTR, Result, w},
};

use crate::{
    chrome::{self, Chrome, Icon, TabButtons, Tool},
    document::{Document, Encoding},
    editor::Editor,
    highlight::{self, Highlighter},
    settings::{Settings, Theme},
    theme::{self, Palette},
};

const APP_NAME: PCWSTR = w!("Umay Not Defteri");
const CLASS_NAME: PCWSTR = w!("Umay.Notepad.Window");
const ICON_RESOURCE: PCWSTR = PCWSTR(std::ptr::without_provenance(1));
const STATUS_TIMER: usize = 1;
const STYLE_TIMER: usize = 2;
const STYLE_RESULT_TIMER: usize = 3;
const SYSTEM_THEME_CHANGED: u32 = WM_APP + 1;

const NEW: u16 = 100;
const OPEN: u16 = 101;
const OPEN_1254: u16 = 102;
const SAVE: u16 = 103;
const SAVE_AS: u16 = 104;
const SAVE_UTF8: u16 = 105;
const EXIT: u16 = 106;
const UNDO: u16 = 200;
const REDO: u16 = 201;
const CUT: u16 = 202;
const COPY: u16 = 203;
const PASTE: u16 = 204;
const SELECT_ALL: u16 = 205;
const FIND: u16 = 206;
const REPLACE: u16 = 207;
const WRAP: u16 = 300;
const THEME_SYSTEM: u16 = 400;
const THEME_LIGHT: u16 = 401;
const THEME_DARK: u16 = 402;
const HIGHLIGHT_CODE: u16 = 403;
const NEXT_TAB: u16 = 404;
const PREVIOUS_TAB: u16 = 405;
const FOCUS_CHROME: u16 = 406;
const LANGUAGE_FIRST: u16 = 600;

const TOOLS: &[Tool] = &[
    Tool {
        command: NEW,
        caption: w!("Yeni belge (Ctrl+N)"),
        icon: Icon::New,
        separator: false,
    },
    Tool {
        command: OPEN,
        caption: w!("Aç (Ctrl+O)"),
        icon: Icon::Open,
        separator: false,
    },
    Tool {
        command: SAVE,
        caption: w!("Kaydet (Ctrl+S)"),
        icon: Icon::Save,
        separator: false,
    },
    Tool {
        command: UNDO,
        caption: w!("Geri al (Ctrl+Z)"),
        icon: Icon::Undo,
        separator: true,
    },
    Tool {
        command: REDO,
        caption: w!("Yinele (Ctrl+Y)"),
        icon: Icon::Redo,
        separator: false,
    },
    Tool {
        command: CUT,
        caption: w!("Kes (Ctrl+X)"),
        icon: Icon::Cut,
        separator: true,
    },
    Tool {
        command: COPY,
        caption: w!("Kopyala (Ctrl+C)"),
        icon: Icon::Copy,
        separator: false,
    },
    Tool {
        command: PASTE,
        caption: w!("Yapıştır (Ctrl+V)"),
        icon: Icon::Paste,
        separator: false,
    },
    Tool {
        command: FIND,
        caption: w!("Bul (Ctrl+F)"),
        icon: Icon::Find,
        separator: true,
    },
    Tool {
        command: REPLACE,
        caption: w!("Değiştir (Ctrl+H)"),
        icon: Icon::Replace,
        separator: false,
    },
];

struct Tab {
    editor: Editor,
    buttons: TabButtons,
    document: Document,
    language: usize,
    detected: Option<String>,
}

struct SearchDialog {
    request: FINDREPLACEW,
    query: [u16; 256],
    replacement: [u16; 256],
}

struct App {
    hwnd: Cell<HWND>,
    instance: Cell<HINSTANCE>,
    chrome: OnceCell<Chrome>,
    tabs: RefCell<Vec<Tab>>,
    active: Cell<usize>,
    first_tab: Cell<usize>,
    wrap: Cell<bool>,
    status_pending: Cell<bool>,
    settings: Cell<Settings>,
    system_settings: Option<UISettings>,
    palette: Cell<Option<Palette>>,
    panel_brush: Cell<HBRUSH>,
    popup_brush: Cell<HBRUSH>,
    menu_tracking: RefCell<Option<theme::PopupScope>>,
    style_revision: Cell<u64>,
    pending_style: Cell<Option<u64>>,
    has_syntax_colors: Cell<bool>,
    highlighter: Highlighter,
    search_message: u32,
    search_window: Cell<HWND>,
    search: UnsafeCell<SearchDialog>,
    startup_error: RefCell<Option<Error>>,
}

pub fn run(path: Option<&Path>) -> Result<()> {
    unsafe { RoInitialize(RO_INIT_SINGLETHREADED)? };
    let result = run_window(path);
    unsafe { RoUninitialize() };
    result
}

fn run_window(path: Option<&Path>) -> Result<()> {
    let _ = unsafe { SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2) };
    // Only load the Windows copy of the Rich Edit library.
    let _rich_edit =
        unsafe { LoadLibraryExW(w!("Msftedit.dll"), None, LOAD_LIBRARY_SEARCH_SYSTEM32)? };
    let instance = HINSTANCE(unsafe { GetModuleHandleW(None)? }.0);
    let search_message = unsafe { RegisterWindowMessageW(FINDMSGSTRINGW) };
    if search_message == 0 {
        return Err(Error::from_thread());
    }
    let app = Box::new(App {
        hwnd: Cell::default(),
        instance: Cell::new(instance),
        chrome: OnceCell::new(),
        tabs: RefCell::default(),
        active: Cell::default(),
        first_tab: Cell::default(),
        wrap: Cell::new(true),
        status_pending: Cell::default(),
        settings: Cell::new(Settings::load()),
        system_settings: UISettings::new().ok(),
        palette: Cell::default(),
        panel_brush: Cell::default(),
        popup_brush: Cell::default(),
        menu_tracking: RefCell::default(),
        style_revision: Cell::default(),
        pending_style: Cell::default(),
        has_syntax_colors: Cell::default(),
        highlighter: Highlighter::start().map_err(|error| {
            Error::new(
                windows::core::HRESULT(0x80004005u32 as i32),
                error.to_string(),
            )
        })?,
        search_message,
        search_window: Cell::default(),
        search: UnsafeCell::new(SearchDialog {
            request: FINDREPLACEW::default(),
            query: [0; 256],
            replacement: [0; 256],
        }),
        startup_error: RefCell::default(),
    });

    let icon = unsafe { LoadIconW(Some(instance), ICON_RESOURCE) }
        .or_else(|_| unsafe { LoadIconW(None, IDI_APPLICATION) })?;
    let small_icon = unsafe {
        LoadImageW(
            Some(instance),
            ICON_RESOURCE,
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_SHARED,
        )
    }
    .map(|image| HICON(image.0))
    .unwrap_or(icon);
    let class = WNDCLASSEXW {
        cbSize: size_of::<WNDCLASSEXW>() as u32,
        lpfnWndProc: Some(window_proc),
        hInstance: instance,
        lpszClassName: CLASS_NAME,
        hCursor: unsafe { LoadCursorW(None, IDC_ARROW)? },
        hIcon: icon,
        hIconSm: small_icon,
        hbrBackground: unsafe { GetSysColorBrush(COLOR_BTNFACE) },
        ..Default::default()
    };
    if unsafe { RegisterClassExW(&class) } == 0 {
        return Err(Error::from_thread());
    }

    let accelerators = unsafe {
        CreateAcceleratorTableW(&[
            shortcut(b'N', NEW, false),
            shortcut(b'O', OPEN, false),
            shortcut(b'S', SAVE, false),
            shortcut(b'S', SAVE_AS, true),
            shortcut(b'Z', UNDO, false),
            shortcut(b'Y', REDO, false),
            shortcut(b'A', SELECT_ALL, false),
            shortcut(b'F', FIND, false),
            shortcut(b'H', REPLACE, false),
            shortcut(b'X', CUT, false),
            shortcut(b'C', COPY, false),
            shortcut(b'V', PASTE, false),
            shortcut(b'T', NEW, false),
            shortcut(b'W', chrome::CLOSE_TAB, false),
            shortcut(VK_TAB.0 as u8, NEXT_TAB, false),
            shortcut(VK_TAB.0 as u8, PREVIOUS_TAB, true),
            ACCEL {
                fVirt: FVIRTKEY,
                key: VK_F6.0,
                cmd: FOCUS_CHROME,
            },
            ACCEL {
                fVirt: FVIRTKEY | FSHIFT,
                key: 0x2d,
                cmd: PASTE,
            },
            ACCEL {
                fVirt: FVIRTKEY | FSHIFT,
                key: 0x2e,
                cmd: CUT,
            },
            ACCEL {
                fVirt: FVIRTKEY | FCONTROL,
                key: 0x2d,
                cmd: COPY,
            },
        ])?
    };

    // The Box remains alive until message dispatch and child-window destruction finish.
    let result = unsafe {
        CreateWindowExW(
            WINDOW_EX_STYLE::default(),
            CLASS_NAME,
            APP_NAME,
            WS_OVERLAPPEDWINDOW | WS_CLIPCHILDREN,
            CW_USEDEFAULT,
            CW_USEDEFAULT,
            900,
            640,
            None,
            None,
            Some(instance),
            Some(std::ptr::from_ref(app.as_ref()).cast::<c_void>()),
        )
    };
    let hwnd = match result {
        Ok(hwnd) => hwnd,
        Err(error) => {
            let _ = unsafe { DestroyAcceleratorTable(accelerators) };
            return Err(app.startup_error.take().unwrap_or(error));
        }
    };

    let hwnd_address = hwnd.0 as usize;
    let subscription = app.system_settings.as_ref().and_then(|ui| {
        ui.ColorValuesChanged(&TypedEventHandler::<UISettings, IInspectable>::new(
            move |_, _| {
                let hwnd = HWND(hwnd_address as *mut c_void);
                let _ =
                    unsafe { PostMessageW(Some(hwnd), SYSTEM_THEME_CHANGED, WPARAM(0), LPARAM(0)) };
                Ok(())
            },
        ))
        .ok()
    });
    let _ = unsafe { ShowWindow(hwnd, SW_SHOW) };
    if let Some(editor) = app.editor() {
        let _ = unsafe { SetFocus(Some(editor.0)) };
        if let Some(path) = path {
            app.open_path(path, false);
        }
    }
    app.refresh_status();

    let mut message = MSG::default();
    let result = loop {
        match unsafe { GetMessageW(&mut message, None, 0, 0) }.0 {
            -1 => break Err(Error::from_thread()),
            0 => break Ok(()),
            _ => {}
        }
        let search = app.search_window.get();
        if !search.0.is_null() && unsafe { IsDialogMessageW(search, &message) }.as_bool() {
            continue;
        }
        if unsafe { TranslateAcceleratorW(hwnd, accelerators, &message) } == 0 {
            if app.editor().is_some_and(|editor| editor.0 != message.hwnd)
                && message.message == WM_KEYDOWN
                && message.wParam.0 == usize::from(VK_TAB.0)
                && unsafe { IsDialogMessageW(hwnd, &message) }.as_bool()
            {
                continue;
            }
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    };
    let _ = unsafe { DestroyAcceleratorTable(accelerators) };
    if let Some((ui, token)) = app.system_settings.as_ref().zip(subscription) {
        let _ = ui.RemoveColorValuesChanged(token);
    }
    if unsafe { IsWindow(Some(hwnd)) }.as_bool() {
        let _ = unsafe { DestroyWindow(hwnd) };
    }
    result
}

impl Drop for App {
    fn drop(&mut self) {
        for brush in [self.panel_brush.get(), self.popup_brush.get()] {
            if !brush.0.is_null() {
                let _ = unsafe { DeleteObject(brush.into()) };
            }
        }
    }
}

fn shortcut(key: u8, command: u16, shift: bool) -> ACCEL {
    let mut modifiers = FVIRTKEY | FCONTROL;
    if shift {
        modifiers |= FSHIFT;
    }
    ACCEL {
        fVirt: modifiers,
        key: key.into(),
        cmd: command,
    }
}

impl App {
    fn initialize(&self, instance: HINSTANCE) -> Result<()> {
        let hwnd = self.hwnd.get();
        let _ = self.chrome.set(Chrome::create(hwnd, instance, TOOLS)?);
        create_menu(hwnd)?;
        self.apply_theme();
        self.sync_settings_menu();
        self.add_tab(Document::default())?;
        Ok(())
    }

    fn editor(&self) -> Option<Editor> {
        self.tabs
            .borrow()
            .get(self.active.get())
            .map(|tab| tab.editor)
    }

    fn document(&self) -> Ref<'_, Document> {
        Ref::map(self.tabs.borrow(), |tabs| &tabs[self.active.get()].document)
    }

    fn document_mut(&self) -> RefMut<'_, Document> {
        RefMut::map(self.tabs.borrow_mut(), |tabs| {
            &mut tabs[self.active.get()].document
        })
    }

    fn layout(&self) {
        let hwnd = self.hwnd.get();
        let Some((editor, chrome)) = self.editor().zip(self.chrome.get()) else {
            return;
        };
        let mut area = RECT::default();
        if unsafe { GetClientRect(hwnd, &mut area) }.is_err() {
            return;
        }
        let y = chrome.editor_top();
        let bottom = chrome.editor_bottom(area.bottom);
        let tabs: Vec<_> = self.tabs.borrow().iter().map(|tab| tab.buttons).collect();
        chrome.layout(
            area.right,
            area.bottom,
            &tabs,
            self.active.get(),
            &self.first_tab,
        );
        unsafe {
            let _ = MoveWindow(editor.0, 0, y, area.right, bottom - y, true);
        }
        editor.set_padding(chrome.px(14), chrome.px(9));
    }

    fn add_tab(&self, document: Document) -> Result<()> {
        let hwnd = self.hwnd.get();
        let instance = self.instance.get();
        let buttons = TabButtons::create(hwnd, instance)?;
        let editor = match Editor::create(hwnd, instance) {
            Ok(editor) => editor,
            Err(error) => {
                buttons.destroy();
                return Err(error);
            }
        };
        if let Err(error) = editor.set_text(document.text()) {
            buttons.destroy();
            let _ = unsafe { DestroyWindow(editor.0) };
            return Err(error);
        }
        let index = {
            let mut tabs = self.tabs.borrow_mut();
            let index = tabs.len();
            tabs.push(Tab {
                editor,
                buttons,
                document,
                language: 0,
                detected: None,
            });
            index
        };
        self.activate_tab(index);
        Ok(())
    }

    fn activate_tab(&self, index: usize) {
        let Some(editor) = self.tabs.borrow().get(index).map(|tab| tab.editor) else {
            return;
        };
        let previous = self.editor();
        self.active.set(index);
        if let Some(previous) = previous.filter(|other| other.0 != editor.0) {
            let _ = unsafe { ShowWindow(previous.0, SW_HIDE) };
        }
        if let Some(palette) = self.palette.get() {
            style_editor(editor, palette);
        }
        editor.set_wrap(self.wrap.get());
        self.layout();
        unsafe {
            let _ = ShowWindow(editor.0, SW_SHOW);
            let _ = SetFocus(Some(editor.0));
        }
        self.queue_style(true);
        self.sync_language_menu();
        self.refresh_status();
        if let Some(chrome) = self.chrome.get() {
            let tabs = RECT {
                top: chrome.px(41),
                bottom: chrome.editor_top(),
                left: 0,
                right: i32::MAX,
            };
            let _ = unsafe {
                RedrawWindow(
                    Some(self.hwnd.get()),
                    Some(&tabs),
                    None,
                    RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
                )
            };
        }
    }

    fn close_tab(&self, index: usize) {
        let Some(editor) = self.tabs.borrow().get(index).map(|tab| tab.editor) else {
            return;
        };
        if editor.is_modified() {
            if index != self.active.get() {
                self.activate_tab(index);
            }
            if !self.confirm_discard(editor) {
                return;
            }
        }
        if self.tabs.borrow().len() == 1 {
            self.set_document(editor, Document::default());
            return;
        }
        let tab = self.tabs.borrow_mut().remove(index);
        let active = self.active.get();
        let next = if index < active {
            active - 1
        } else {
            active.min(self.tabs.borrow().len() - 1)
        };
        self.active.set(next);
        tab.buttons.destroy();
        let _ = unsafe { DestroyWindow(tab.editor.0) };
        self.activate_tab(next);
    }

    fn confirm_close_all(&self) -> bool {
        let editors: Vec<_> = self.tabs.borrow().iter().map(|tab| tab.editor).collect();
        for (index, editor) in editors.into_iter().enumerate() {
            if editor.is_modified() {
                if self.active.get() != index {
                    self.activate_tab(index);
                }
                if !self.confirm_discard(editor) {
                    return false;
                }
            }
        }
        true
    }

    fn show_tab_list(&self) {
        let Some(chrome) = self.chrome.get() else {
            return;
        };
        let labels: Vec<_> = self
            .tabs
            .borrow()
            .iter()
            .map(|tab| wide(&document_name(&tab.document).replace('&', "&&")))
            .collect();
        let Ok(menu) = (unsafe { CreatePopupMenu() }) else {
            return;
        };
        let mut bounds = RECT::default();
        if unsafe { GetWindowRect(chrome.list, &mut bounds) }.is_err() {
            let _ = unsafe { DestroyMenu(menu) };
            return;
        }
        theme::paint_popup_background(menu, self.popup_brush.get());
        for (index, label) in labels.iter().enumerate() {
            let text = PCWSTR(label.as_ptr());
            let checked = if index == self.active.get() {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            // All label buffers remain live until DestroyMenu below.
            if unsafe { AppendMenuW(menu, MF_STRING | checked, index + 1, text) }.is_ok() {
                let _ = unsafe { theme::style_menu_item(menu, index as u32, text, false) };
            }
        }
        let popup_scope = self
            .palette
            .get()
            .and_then(|palette| theme::PopupScope::start(self.hwnd.get(), palette));
        let clicked = unsafe {
            TrackPopupMenu(
                menu,
                TPM_RIGHTALIGN | TPM_RETURNCMD | TPM_NONOTIFY,
                bounds.right,
                bounds.bottom,
                None,
                self.hwnd.get(),
                None,
            )
        }
        .0;
        drop(popup_scope);
        let _ = unsafe { DestroyMenu(menu) };
        if clicked > 0 {
            self.activate_tab(clicked as usize - 1);
        }
    }

    fn focus_chrome(&self, editor: Editor) {
        let Some(chrome) = self.chrome.get() else {
            return;
        };
        let current = unsafe { GetFocus() };
        let next = if current == editor.0 {
            chrome.first_tool().unwrap_or(editor.0)
        } else if chrome.is_tool(current) {
            self.tabs.borrow()[self.active.get()].buttons.title
        } else {
            editor.0
        };
        let _ = unsafe { SetFocus(Some(next)) };
    }

    fn tab_button(&self, button: HWND, close: bool) {
        let index = self
            .tabs
            .borrow()
            .iter()
            .position(|tab| button == tab.buttons.title || button == tab.buttons.close);
        if let Some(index) = index {
            if close {
                self.close_tab(index);
            } else {
                self.activate_tab(index);
            }
        }
    }

    fn open_tab_for_path(&self, path: &Path) -> Option<usize> {
        let canonical = std::fs::canonicalize(path).ok();
        self.tabs.borrow().iter().position(|tab| {
            tab.document.path.as_deref().is_some_and(|open| {
                open == path
                    || canonical.as_ref().is_some_and(|target| {
                        std::fs::canonicalize(open).is_ok_and(|open| &open == target)
                    })
            })
        })
    }

    fn sync_language_menu(&self) {
        let selected = self
            .tabs
            .borrow()
            .get(self.active.get())
            .map_or(0, |tab| tab.language);
        let menu = unsafe { GetMenu(self.hwnd.get()) };
        for index in 0..highlight::LANGUAGES.len() {
            let flags = if index == selected {
                MF_CHECKED
            } else {
                MF_UNCHECKED
            };
            unsafe {
                CheckMenuItem(
                    menu,
                    u32::from(LANGUAGE_FIRST) + index as u32,
                    (MF_BYCOMMAND | flags).0,
                );
            }
        }
    }

    fn sync_settings_menu(&self) {
        let settings = self.settings.get();
        let menu = unsafe { GetMenu(self.hwnd.get()) };
        for (id, checked) in [
            (THEME_SYSTEM, settings.theme == Theme::System),
            (THEME_LIGHT, settings.theme == Theme::Light),
            (THEME_DARK, settings.theme == Theme::Dark),
            (HIGHLIGHT_CODE, settings.highlight_code),
        ] {
            let mark = if checked { MF_CHECKED } else { MF_UNCHECKED };
            unsafe { CheckMenuItem(menu, id.into(), (MF_BYCOMMAND | mark).0) };
        }
    }

    fn change_setting(&self, command: u16) {
        let mut settings = self.settings.get();
        match command {
            THEME_SYSTEM => settings.theme = Theme::System,
            THEME_LIGHT => settings.theme = Theme::Light,
            THEME_DARK => settings.theme = Theme::Dark,
            HIGHLIGHT_CODE => settings.highlight_code = !settings.highlight_code,
            _ => return,
        }
        self.settings.set(settings);
        self.sync_settings_menu();
        if !self.apply_theme() && command == HIGHLIGHT_CODE {
            self.queue_style(true);
        }
        if let Err(error) = settings.save() {
            show_error(
                Some(self.hwnd.get()),
                &format!("Ayarlar kaydedilemedi.\n\n{error}"),
            );
        }
    }

    fn apply_theme(&self) -> bool {
        let palette = Palette::resolve(self.settings.get().theme, self.system_settings.as_ref());
        if self.palette.get() == Some(palette) {
            return false;
        }
        self.palette.set(Some(palette));
        let hwnd = self.hwnd.get();
        let mut old_brushes = [HBRUSH::default(); 2];
        for (old, (slot, color)) in old_brushes.iter_mut().zip([
            (&self.panel_brush, palette.panel),
            (&self.popup_brush, palette.popup_surface()),
        ]) {
            let brush = unsafe { CreateSolidBrush(color) };
            if !brush.0.is_null() {
                *old = slot.replace(brush);
            }
        }
        theme::paint_menu_background(hwnd, self.panel_brush.get(), self.popup_brush.get());
        for brush in old_brushes {
            if !brush.0.is_null() {
                let _ = unsafe { DeleteObject(brush.into()) };
            }
        }
        palette.apply_frame(hwnd);
        if let Some(editor) = self.editor() {
            style_editor(editor, palette);
        }
        unsafe {
            let _ = RedrawWindow(
                Some(hwnd),
                None,
                None,
                RDW_INVALIDATE | RDW_ERASE | RDW_ALLCHILDREN,
            );
            let _ = DrawMenuBar(hwnd);
        }
        if palette.dark && !palette.contrast {
            theme::paint_window_edge(hwnd, None, palette.chrome_line(), false);
        }
        self.queue_style(true);
        true
    }

    fn queue_style(&self, reset: bool) {
        let hwnd = self.hwnd.get();
        self.style_revision
            .set(self.style_revision.get().wrapping_add(1));
        let _ = unsafe { KillTimer(Some(hwnd), STYLE_TIMER) };
        let Some((editor, palette)) = self.editor().zip(self.palette.get()) else {
            return;
        };
        let enabled = self.settings.get().highlight_code
            && !palette.contrast
            && self.tabs.borrow()[self.active.get()].language != 1
            && editor.len() as usize <= highlight::MAX_HIGHLIGHT_BYTES;
        if reset || (!enabled && self.has_syntax_colors.get()) {
            let _ = editor.color_text(palette.text, &[]);
            self.has_syntax_colors.set(false);
        }
        if enabled {
            let delay = if reset { 20 } else { 200 };
            unsafe { SetTimer(Some(hwnd), STYLE_TIMER, delay, None) };
        }
    }

    fn submit_style(&self) {
        let hwnd = self.hwnd.get();
        let _ = unsafe { KillTimer(Some(hwnd), STYLE_TIMER) };
        let Some((editor, palette)) = self.editor().zip(self.palette.get()) else {
            return;
        };
        let (path, language) = {
            let tabs = self.tabs.borrow();
            let tab = &tabs[self.active.get()];
            (tab.document.path.clone().unwrap_or_default(), tab.language)
        };
        let Ok(text) = editor.text() else { return };
        if text.len() > highlight::MAX_HIGHLIGHT_BYTES {
            if self.has_syntax_colors.replace(false) {
                let _ = editor.color_text(palette.text, &[]);
            }
            return;
        }
        let revision = self.style_revision.get();
        if self
            .highlighter
            .requests
            .send(highlight::Request {
                revision,
                path,
                text,
                dark: palette.dark,
                language,
            })
            .is_ok()
        {
            self.pending_style.set(Some(revision));
            unsafe { SetTimer(Some(hwnd), STYLE_RESULT_TIMER, 35, None) };
        }
    }

    fn receive_style(&self) {
        while let Ok(reply) = self.highlighter.replies.try_recv() {
            if self.pending_style.get() == Some(reply.revision) {
                self.pending_style.set(None);
                let _ = unsafe { KillTimer(Some(self.hwnd.get()), STYLE_RESULT_TIMER) };
            }
            if reply.revision == self.style_revision.get() {
                if (self.has_syntax_colors.get() || !reply.spans.is_empty())
                    && let Some((editor, palette)) = self.editor().zip(self.palette.get())
                    && editor.color_text(palette.text, &reply.spans).is_ok()
                {
                    self.has_syntax_colors.set(!reply.spans.is_empty());
                }
                self.tabs.borrow_mut()[self.active.get()].detected = reply.syntax;
                self.queue_status();
            }
        }
    }

    fn queue_status(&self) {
        if !self.status_pending.replace(true) {
            let timer = unsafe { SetTimer(Some(self.hwnd.get()), STATUS_TIMER, 40, None) };
            if timer == 0 {
                self.refresh_status();
            }
        }
    }

    fn refresh_status(&self) {
        let _ = unsafe { KillTimer(Some(self.hwnd.get()), STATUS_TIMER) };
        self.status_pending.set(false);
        let Some((editor, chrome)) = self.editor().zip(self.chrome.get()) else {
            return;
        };
        let (line, column) = editor.position();
        let modified = if editor.is_modified() { "*" } else { "" };
        let (status, title, tab_label, buttons) = {
            let tabs = self.tabs.borrow();
            let active = &tabs[self.active.get()];
            let document = &active.document;
            let file_name = document_name(document);
            let language = if active.language == 0 {
                active
                    .detected
                    .as_deref()
                    .filter(|&name| name != "Plain Text")
                    .unwrap_or("Düz metin")
                    .to_owned()
            } else {
                unsafe { highlight::LANGUAGES[active.language].label.to_string() }
                    .unwrap_or_else(|_| "Düz metin".to_owned())
            };
            (
                format!(
                    "{language}\t{}\t{}\tSatır {line}, Sütun {column}",
                    document.encoding.label(),
                    document.ending_label()
                ),
                format!("{modified}{file_name} — Umay Not Defteri"),
                format!("{modified}{file_name}"),
                active.buttons,
            )
        };
        set_label(chrome.status, &status);
        set_label(buttons.title, &tab_label);
        set_label(self.hwnd.get(), &title);
        chrome.enable(UNDO, editor.send(EM_CANUNDO, 0, 0) != 0);
        chrome.enable(REDO, editor.send(EM_CANREDO, 0, 0) != 0);
        let selection = editor.selection();
        let selected = selection.cpMax > selection.cpMin;
        chrome.enable(CUT, selected);
        chrome.enable(COPY, selected);
    }

    fn command(&self, command: u16) {
        let Some(editor) = self.editor() else {
            return;
        };
        let hwnd = self.hwnd.get();
        match command {
            NEW | chrome::ADD_TAB => {
                if let Err(error) = self.add_tab(Document::default()) {
                    show_error(Some(hwnd), &error.to_string());
                }
            }
            chrome::CLOSE_TAB => self.close_tab(self.active.get()),
            chrome::TAB_LIST => self.show_tab_list(),
            NEXT_TAB | PREVIOUS_TAB => {
                let count = self.tabs.borrow().len();
                let step = if command == NEXT_TAB { 1 } else { count - 1 };
                self.activate_tab((self.active.get() + step) % count);
            }
            FOCUS_CHROME => self.focus_chrome(editor),
            OPEN | OPEN_1254 => {
                let picked = file_dialog(hwnd, false, None);
                match picked {
                    Ok(Some(path)) => self.open_path(&path, command == OPEN_1254),
                    Ok(None) => {}
                    Err(error) => show_error(Some(hwnd), &error),
                }
            }
            SAVE | SAVE_AS | SAVE_UTF8 => {
                self.save(editor, command != SAVE, command == SAVE_UTF8);
            }
            EXIT => {
                if self.confirm_close_all() {
                    let _ = unsafe { DestroyWindow(hwnd) };
                }
            }
            UNDO => {
                editor.send(EM_UNDO, 0, 0);
            }
            REDO => {
                editor.send(EM_REDO, 0, 0);
            }
            CUT => {
                editor.send(WM_CUT, 0, 0);
            }
            COPY => {
                editor.send(WM_COPY, 0, 0);
            }
            PASTE => {
                editor.send(WM_PASTE, 0, 0);
            }
            SELECT_ALL => editor.select(CHARRANGE {
                cpMin: 0,
                cpMax: -1,
            }),
            FIND | REPLACE => self.show_search(command == REPLACE),
            THEME_SYSTEM | THEME_LIGHT | THEME_DARK | HIGHLIGHT_CODE => {
                self.change_setting(command)
            }
            WRAP => {
                let wrap = !self.wrap.get();
                self.wrap.set(wrap);
                editor.set_wrap(wrap);
                let check = if wrap { MF_CHECKED } else { MF_UNCHECKED };
                unsafe { CheckMenuItem(GetMenu(hwnd), WRAP.into(), (MF_BYCOMMAND | check).0) };
            }
            id if id >= LANGUAGE_FIRST
                && usize::from(id - LANGUAGE_FIRST) < highlight::LANGUAGES.len() =>
            {
                let mut tabs = self.tabs.borrow_mut();
                let tab = &mut tabs[self.active.get()];
                tab.language = usize::from(id - LANGUAGE_FIRST);
                tab.detected = None;
                drop(tabs);
                self.sync_language_menu();
                self.queue_style(true);
                self.refresh_status();
            }
            _ => {}
        }
    }

    fn confirm_discard(&self, editor: Editor) -> bool {
        if !editor.is_modified() {
            return true;
        }
        let label = wide(&format!(
            "{} belgesindeki değişiklikleri kaydetmek ister misiniz?",
            document_name(&self.document())
        ));
        let result = unsafe {
            MessageBoxW(
                Some(self.hwnd.get()),
                PCWSTR(label.as_ptr()),
                APP_NAME,
                MB_YESNOCANCEL | MB_ICONWARNING | MB_DEFBUTTON3,
            )
        };
        match result {
            IDYES => self.save(editor, false, false),
            IDNO => true,
            _ => false,
        }
    }

    fn open_path(&self, path: &Path, use_windows_1254: bool) {
        if let Some(index) = self.open_tab_for_path(path) {
            self.activate_tab(index);
            return;
        }
        match Document::open(path, use_windows_1254) {
            Ok(document) => {
                let untitled = self.document().path.is_none();
                if let Some(editor) = self.editor()
                    && untitled
                    && !editor.is_modified()
                    && editor.len() == 0
                {
                    self.set_document(editor, document);
                } else if let Err(error) = self.add_tab(document) {
                    show_error(Some(self.hwnd.get()), &error.to_string());
                }
            }
            Err(error) => show_error(
                Some(self.hwnd.get()),
                &format!("Dosya açılamadı.\n\n{}\n{error}", path.display()),
            ),
        }
    }

    fn set_document(&self, editor: Editor, document: Document) {
        match editor.set_text(document.text()) {
            Ok(()) => {
                let mut tabs = self.tabs.borrow_mut();
                let tab = &mut tabs[self.active.get()];
                tab.document = document;
                tab.language = 0;
                tab.detected = None;
                drop(tabs);
                self.sync_language_menu();
                self.queue_style(true);
                self.refresh_status();
            }
            Err(error) => show_error(Some(self.hwnd.get()), &error.to_string()),
        }
    }

    fn save(&self, editor: Editor, save_as: bool, force_utf8: bool) -> bool {
        let hwnd = self.hwnd.get();
        let (previous_path, encoding) = {
            let document = self.document();
            (
                document.path.clone(),
                if force_utf8 {
                    Encoding::Utf8
                } else {
                    document.encoding
                },
            )
        };
        let path = if !save_as && previous_path.is_some() {
            previous_path.clone()
        } else {
            match file_dialog(
                hwnd,
                true,
                previous_path.as_deref().and_then(Path::file_name),
            ) {
                Ok(path) => path,
                Err(error) => {
                    show_error(Some(hwnd), &error);
                    return false;
                }
            }
        };
        let Some(path) = path else { return false };
        if self
            .open_tab_for_path(&path)
            .is_some_and(|index| index != self.active.get())
        {
            show_error(Some(hwnd), "Bu dosya başka bir sekmede açık.");
            return false;
        }
        let text = match editor.text() {
            Ok(text) => text,
            Err(_) => {
                show_error(
                    Some(hwnd),
                    "Metinde kaydedilemeyen geçersiz Unicode karakteri var.",
                );
                return false;
            }
        };
        let result = self.document_mut().save(&path, text, encoding);
        match result {
            Ok(()) => {
                editor.mark_saved();
                if previous_path.as_deref() != Some(&path) {
                    self.tabs.borrow_mut()[self.active.get()].detected = None;
                    self.queue_style(true);
                }
                self.refresh_status();
                true
            }
            Err(error) => {
                show_error(
                    Some(hwnd),
                    &format!("Dosya kaydedilemedi.\n\n{}\n{error}", path.display()),
                );
                false
            }
        }
    }

    fn show_search(&self, replace: bool) {
        let hwnd = self.hwnd.get();
        let old = self.search_window.get();
        if !old.0.is_null() {
            let _ = unsafe { DestroyWindow(old) };
            self.search_window.set(HWND::default());
        }
        // Common dialogs keep these pointers until FR_DIALOGTERM. The data is
        // shared solely with the Win32 UI thread and never borrowed across calls.
        let search = self.search.get();
        let new = unsafe {
            let request = &raw mut (*search).request;
            *request = FINDREPLACEW {
                lStructSize: size_of::<FINDREPLACEW>() as u32,
                hwndOwner: hwnd,
                Flags: FR_DOWN,
                lpstrFindWhat: PWSTR((&raw mut (*search).query).cast()),
                lpstrReplaceWith: PWSTR((&raw mut (*search).replacement).cast()),
                wFindWhatLen: 256,
                wReplaceWithLen: 256,
                ..Default::default()
            };
            if replace {
                ReplaceTextW(request)
            } else {
                FindTextW(request)
            }
        };
        if new.0.is_null() {
            show_error(Some(hwnd), "Arama penceresi açılamadı.");
        } else {
            self.search_window.set(new);
        }
    }

    fn search_event(&self, request: FINDREPLACEW) {
        let flags = request.Flags;
        if flags.contains(FR_DIALOGTERM) {
            self.search_window.set(HWND::default());
            return;
        }
        let Some(editor) = self.editor() else {
            return;
        };
        let dialog = Some(self.search_window.get());
        let query = unsafe { (*self.search.get()).query };
        if query[0] == 0 {
            return;
        }
        let replacement = unsafe { (*self.search.get()).replacement };
        if flags.contains(FR_REPLACEALL) {
            match editor.replace_all(&query, &replacement, flags) {
                Some(0) => show_info(dialog, "Aranan metin bulunamadı."),
                Some(count) => show_info(dialog, &format!("{count} eşleşme değiştirildi.")),
                None => show_error(dialog, "Değişiklik düzenleyicinin boyut sınırını aşıyor."),
            }
            return;
        }

        let mut current = editor.selection();
        if flags.contains(FR_REPLACE) {
            let matched = editor.find(&query, current.cpMin, current.cpMax, flags | FR_DOWN);
            if matched.is_some_and(|range| range == current) {
                let added = replacement
                    .iter()
                    .position(|&unit| unit == 0)
                    .unwrap_or(replacement.len());
                if editor.len() - (current.cpMax - current.cpMin) + added as i32
                    > crate::document::MAX_FILE_BYTES as i32
                {
                    show_error(dialog, "Değişiklik düzenleyicinin boyut sınırını aşıyor.");
                    return;
                }
                editor.replace(&replacement);
                current = editor.selection();
            }
        }
        let end = editor.len();
        let found = if flags.contains(FR_DOWN) || flags.contains(FR_REPLACE) {
            let flags = flags | FR_DOWN;
            editor
                .find(&query, current.cpMax, end, flags)
                .or_else(|| editor.find(&query, 0, end, flags))
        } else {
            editor
                .find(&query, current.cpMin, 0, flags)
                .or_else(|| editor.find(&query, end, 0, flags))
        };
        if let Some(range) = found {
            editor.reveal(range);
        } else {
            show_info(dialog, "Aranan metin bulunamadı.");
        }
    }
}

fn document_name(document: &Document) -> String {
    document
        .path
        .as_deref()
        .and_then(Path::file_name)
        .map(|name| name.to_string_lossy().into_owned())
        .unwrap_or_else(|| "Adsız".to_owned())
}

fn style_editor(editor: Editor, palette: Palette) {
    editor.send(EM_SETBKGNDCOLOR, 0, palette.editor.0 as isize);
    let style = if palette.dark {
        w!("DarkMode_Explorer")
    } else {
        PCWSTR::null()
    };
    let _ = unsafe { SetWindowTheme(editor.0, style, PCWSTR::null()) };
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_NCCREATE {
        let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
        let app = unsafe { &*create.lpCreateParams.cast::<App>() };
        app.hwnd.set(hwnd);
        unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, std::ptr::from_ref(app) as isize) };
    }
    let pointer = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) } as *const App;
    let Some(app) = (unsafe { pointer.as_ref() }) else {
        return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
    };
    match message {
        WM_CREATE => {
            let create = unsafe { &*(lparam.0 as *const CREATESTRUCTW) };
            if let Err(error) = app.initialize(create.hInstance) {
                app.startup_error.replace(Some(error));
                return LRESULT(-1);
            }
        }
        WM_SIZE => app.layout(),
        WM_GETMINMAXINFO if lparam.0 != 0 => {
            let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            let px = |dip| app.chrome.get().map_or(dip, |chrome| chrome.px(dip));
            info.ptMinTrackSize.x = px(450);
            info.ptMinTrackSize.y = px(295);
        }
        WM_DPICHANGED if lparam.0 != 0 => {
            if let Some(chrome) = app.chrome.get() {
                chrome.update_dpi(hwnd);
            }
            let rect = unsafe { &*(lparam.0 as *const RECT) };
            unsafe {
                let _ = SetWindowPos(
                    hwnd,
                    None,
                    rect.left,
                    rect.top,
                    rect.right - rect.left,
                    rect.bottom - rect.top,
                    SWP_NOZORDER | SWP_NOACTIVATE,
                );
            }
            app.layout();
        }
        WM_SETFOCUS => {
            if let Some(editor) = app.editor() {
                let _ = unsafe { SetFocus(Some(editor.0)) };
            }
        }
        WM_COMMAND if lparam.0 == 0 => app.command(wparam.0 as u16),
        WM_COMMAND if (wparam.0 >> 16) as u32 == BN_CLICKED => {
            let command = wparam.0 as u16;
            let control = HWND(lparam.0 as *mut c_void);
            if command == chrome::TAB || command == chrome::CLOSE_TAB {
                app.tab_button(control, command == chrome::CLOSE_TAB);
            } else {
                app.command(command);
                if let Some(chrome) = app.chrome.get()
                    && chrome.is_tool(control)
                    && command != FIND
                    && command != REPLACE
                    && let Some(editor) = app.editor()
                {
                    let _ = unsafe { SetFocus(Some(editor.0)) };
                }
            }
        }
        WM_COMMAND
            if (wparam.0 >> 16) as u32 == EN_CHANGE
                && app
                    .editor()
                    .is_some_and(|editor| editor.0.0 as isize == lparam.0) =>
        {
            app.queue_status();
            app.queue_style(false);
        }
        WM_NOTIFY if lparam.0 != 0 => {
            let notification = unsafe { &*(lparam.0 as *const NMHDR) };
            if notification.code == EN_SELCHANGE
                && app
                    .editor()
                    .is_some_and(|editor| editor.0 == notification.hwndFrom)
            {
                app.queue_status();
            }
        }
        WM_TIMER if wparam.0 == STATUS_TIMER => app.refresh_status(),
        WM_TIMER if wparam.0 == STYLE_TIMER => app.submit_style(),
        WM_TIMER if wparam.0 == STYLE_RESULT_TIMER => app.receive_style(),
        WM_SYSCOLORCHANGE | WM_SETTINGCHANGE | WM_THEMECHANGED | SYSTEM_THEME_CHANGED => {
            app.apply_theme();
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        WM_NCPAINT | WM_NCACTIVATE | WM_PRINT
            if let Some(palette) = app
                .palette
                .get()
                .filter(|palette| palette.dark && !palette.contrast) =>
        {
            let result = unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
            if message != WM_PRINT || lparam.0 & PRF_NONCLIENT as isize != 0 {
                let dc = (message == WM_PRINT).then_some(HDC(wparam.0 as *mut c_void));
                theme::paint_window_edge(hwnd, dc, palette.chrome_line(), false);
            }
            return result;
        }
        WM_ERASEBKGND if !app.panel_brush.get().0.is_null() => {
            let mut area = RECT::default();
            if let Some((chrome, palette)) = app.chrome.get().zip(app.palette.get()) {
                let _ = unsafe { GetClientRect(hwnd, &mut area) };
                chrome.background(
                    HDC(wparam.0 as *mut c_void),
                    area,
                    palette,
                    app.panel_brush.get(),
                );
                return LRESULT(1);
            }
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        WM_MEASUREITEM if wparam.0 == 0 && lparam.0 != 0 => {
            let item = unsafe { &mut *(lparam.0 as *mut MEASUREITEMSTRUCT) };
            if theme::measure_menu(hwnd, item) {
                return LRESULT(1);
            }
        }
        WM_INITMENUPOPUP if (lparam.0 >> 16) & 0xffff == 0 => {
            let root = unsafe { GetMenu(hwnd) };
            let submenu = HMENU(wparam.0 as *mut c_void);
            if (0..unsafe { GetMenuItemCount(Some(root)) })
                .any(|position| unsafe { GetSubMenu(root, position) } == submenu)
            {
                drop(app.menu_tracking.take());
                app.menu_tracking.replace(
                    app.palette
                        .get()
                        .and_then(|palette| theme::PopupScope::start(hwnd, palette)),
                );
            }
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        WM_UNINITMENUPOPUP | WM_EXITMENULOOP => {
            drop(app.menu_tracking.take());
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        WM_DRAWITEM if wparam.0 == 0 && lparam.0 != 0 => {
            let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
            if let Some(palette) = app.palette.get()
                && theme::draw_menu(
                    hwnd,
                    item,
                    palette,
                    app.panel_brush.get(),
                    app.popup_brush.get(),
                )
            {
                return LRESULT(1);
            }
        }
        WM_DRAWITEM if lparam.0 != 0 => {
            let item = unsafe { &*(lparam.0 as *const DRAWITEMSTRUCT) };
            if let Some((chrome, palette)) = app.chrome.get().zip(app.palette.get()) {
                if item.hwndItem == chrome.status {
                    chrome.paint_status(item, palette, app.panel_brush.get());
                    return LRESULT(1);
                }
                let selected = app.tabs.borrow().get(app.active.get()).is_some_and(|tab| {
                    item.hwndItem == tab.buttons.title || item.hwndItem == tab.buttons.close
                });
                if chrome.paint_button(item, palette, selected) {
                    return LRESULT(1);
                }
            }
        }
        WM_MENUCHAR => {
            if let Some(result) =
                theme::menu_mnemonic(HMENU(lparam.0 as *mut c_void), wparam.0 as u16)
            {
                return result;
            }
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        WM_CLOSE => app.command(EXIT),
        WM_QUERYENDSESSION => {
            return LRESULT(app.confirm_close_all() as isize);
        }
        WM_DESTROY => unsafe { PostQuitMessage(0) },
        WM_NCDESTROY => {
            unsafe { SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0) };
            return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) };
        }
        _ if message == app.search_message && lparam.0 != 0 => {
            let request = unsafe { *(lparam.0 as *const FINDREPLACEW) };
            app.search_event(request);
        }
        _ => return unsafe { DefWindowProcW(hwnd, message, wparam, lparam) },
    }
    LRESULT(0)
}

fn create_menu(hwnd: HWND) -> Result<()> {
    let menu = unsafe { CreateMenu()? };
    let result = (|| {
        add_menu(
            menu,
            w!("&Dosya"),
            &[
                (NEW, w!("&Yeni\tCtrl+N")),
                (OPEN, w!("&Aç…\tCtrl+O")),
                (OPEN_1254, w!("Windows-1254 ile Aç…")),
                (SAVE, w!("&Kaydet\tCtrl+S")),
                (SAVE_AS, w!("&Farklı Kaydet…\tCtrl+Shift+S")),
                (SAVE_UTF8, w!("UTF-8 Olarak Farklı Kaydet…")),
                (chrome::CLOSE_TAB, w!("Sekmeyi Kapat\tCtrl+W")),
                (0, PCWSTR::null()),
                (EXIT, w!("Çı&kış")),
            ],
        )?;
        add_menu(
            menu,
            w!("Dü&zen"),
            &[
                (UNDO, w!("&Geri Al\tCtrl+Z")),
                (REDO, w!("&Yinele\tCtrl+Y")),
                (0, PCWSTR::null()),
                (CUT, w!("Ke&s\tCtrl+X")),
                (COPY, w!("&Kopyala\tCtrl+C")),
                (PASTE, w!("Ya&pıştır\tCtrl+V")),
                (SELECT_ALL, w!("&Tümünü Seç\tCtrl+A")),
                (0, PCWSTR::null()),
                (FIND, w!("&Bul…\tCtrl+F")),
                (REPLACE, w!("&Değiştir…\tCtrl+H")),
            ],
        )?;
        add_menu(
            menu,
            w!("&Görünüm"),
            &[
                (WRAP, w!("&Satır Kaydır")),
                (NEXT_TAB, w!("Sonraki Sekme\tCtrl+Tab")),
                (PREVIOUS_TAB, w!("Önceki Sekme\tCtrl+Shift+Tab")),
            ],
        )?;
        add_menu(
            menu,
            w!("A&yarlar"),
            &[
                (THEME_SYSTEM, w!("Tema: &Sistem")),
                (THEME_LIGHT, w!("Tema: &Aydınlık")),
                (THEME_DARK, w!("Tema: &Koyu")),
                (0, PCWSTR::null()),
                (HIGHLIGHT_CODE, w!("Kod &Renklendirmesi")),
            ],
        )?;
        let languages: Vec<_> = highlight::LANGUAGES
            .iter()
            .enumerate()
            .map(|(index, option)| (LANGUAGE_FIRST + index as u16, option.label))
            .collect();
        add_menu(menu, w!("Sö&zdizimi"), &languages)?;
        unsafe {
            CheckMenuItem(menu, WRAP.into(), (MF_BYCOMMAND | MF_CHECKED).0);
            SetMenu(hwnd, Some(menu))
        }
    })();
    if result.is_err() {
        let _ = unsafe { DestroyMenu(menu) };
    }
    result
}

fn add_menu(menu: HMENU, title: PCWSTR, entries: &[(u16, PCWSTR)]) -> Result<()> {
    let popup = unsafe { CreatePopupMenu()? };
    let result = (|| {
        for (index, &(command, text)) in entries.iter().enumerate() {
            let style = if command == 0 {
                MF_SEPARATOR
            } else {
                MF_STRING
            };
            unsafe { AppendMenuW(popup, style, command.into(), text)? };
            if command == 0 {
                theme::style_menu_separator(popup, index as u32)?;
            }
            // Menu strings supplied by create_menu have static storage.
            else {
                unsafe {
                    theme::style_menu_item(popup, index as u32, text, false)?;
                }
            }
        }
        let index = unsafe { GetMenuItemCount(Some(menu)) } as u32;
        unsafe { AppendMenuW(menu, MF_POPUP, popup.0 as usize, title)? };
        if let Err(error) = unsafe { theme::style_menu_item(menu, index, title, true) } {
            let _ = unsafe { RemoveMenu(menu, index, MF_BYPOSITION) };
            return Err(error);
        }
        Ok(())
    })();
    if result.is_err() {
        let _ = unsafe { DestroyMenu(popup) };
    }
    result
}

fn file_dialog(
    hwnd: HWND,
    save: bool,
    initial_name: Option<&std::ffi::OsStr>,
) -> std::result::Result<Option<PathBuf>, String> {
    let mut name = vec![0u16; 32768];
    if let Some(initial) = initial_name {
        for (slot, unit) in name[..32767].iter_mut().zip(initial.encode_wide()) {
            *slot = unit;
        }
    }
    let mut request = OPENFILENAMEW {
        lStructSize: size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: hwnd,
        lpstrFilter: w!("Metin Belgeleri (*.txt)\0*.txt\0Tüm Dosyalar (*.*)\0*.*\0"),
        nFilterIndex: 1,
        lpstrFile: PWSTR(name.as_mut_ptr()),
        nMaxFile: name.len() as u32,
        lpstrDefExt: w!("txt"),
        lpstrTitle: if save {
            w!("Farklı Kaydet")
        } else {
            w!("Dosya Aç")
        },
        Flags: OFN_EXPLORER
            | OFN_NOCHANGEDIR
            | OFN_PATHMUSTEXIST
            | OFN_HIDEREADONLY
            | if save {
                OFN_OVERWRITEPROMPT
            } else {
                OFN_FILEMUSTEXIST
            },
        ..Default::default()
    };
    let success = unsafe {
        if save {
            GetSaveFileNameW(&mut request)
        } else {
            GetOpenFileNameW(&mut request)
        }
    };
    if success.as_bool() {
        let end = name
            .iter()
            .position(|&unit| unit == 0)
            .unwrap_or(name.len());
        return Ok(Some(PathBuf::from(OsString::from_wide(&name[..end]))));
    }
    let error = unsafe { CommDlgExtendedError() }.0;
    if error == 0 {
        Ok(None)
    } else {
        Err(format!("Dosya penceresi açılamadı (0x{error:04X})."))
    }
}

fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain([0]).collect()
}

fn set_label(hwnd: HWND, label: &str) {
    let label = wide(label);
    let _ = unsafe { SetWindowTextW(hwnd, PCWSTR(label.as_ptr())) };
}

pub fn show_error(hwnd: Option<HWND>, message: &str) {
    let message = wide(message);
    unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(message.as_ptr()),
            APP_NAME,
            MB_OK | MB_ICONERROR,
        )
    };
}

fn show_info(hwnd: Option<HWND>, message: &str) {
    let message = wide(message);
    unsafe {
        MessageBoxW(
            hwnd,
            PCWSTR(message.as_ptr()),
            APP_NAME,
            MB_OK | MB_ICONINFORMATION,
        )
    };
}
