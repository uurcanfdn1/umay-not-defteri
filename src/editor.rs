use windows::{
    Win32::{
        Foundation::{
            COLORREF, GlobalFree, HANDLE, HINSTANCE, HWND, LPARAM, LRESULT, RECT, WPARAM,
        },
        System::{
            DataExchange::{CloseClipboard, EmptyClipboard, OpenClipboard, SetClipboardData},
            Memory::{GMEM_MOVEABLE, GlobalAlloc, GlobalLock, GlobalUnlock},
        },
        UI::{
            Controls::{
                Dialogs::{FINDREPLACE_FLAGS, FR_DOWN, FR_MATCHCASE, FR_WHOLEWORD},
                EM_EMPTYUNDOBUFFER, EM_GETMODIFY, EM_REPLACESEL, EM_SCROLLCARET, EM_SETMODIFY,
                EM_SETRECT,
                RichEdit::*,
            },
            Shell::{DefSubclassProc, SetWindowSubclass},
            WindowsAndMessaging::*,
        },
    },
    core::{Error, HRESULT, IUnknown, Interface, PCWSTR, PWSTR, Result},
};

use crate::{document::MAX_FILE_BYTES, highlight::Span};

const UNICODE_CLIPBOARD: u32 = 13;

#[derive(Clone, Copy)]
pub struct Editor(pub HWND);

impl Editor {
    pub fn create(parent: HWND, instance: HINSTANCE) -> Result<Self> {
        let control = unsafe {
            CreateWindowExW(
                WINDOW_EX_STYLE::default(),
                MSFTEDIT_CLASS,
                PCWSTR::null(),
                WS_CHILD
                    | WS_VSCROLL
                    | WS_HSCROLL
                    | WINDOW_STYLE(
                        (ES_MULTILINE | ES_AUTOVSCROLL | ES_NOHIDESEL) as u32 | ES_NOOLEDRAGDROP,
                    ),
                0,
                0,
                0,
                0,
                Some(parent),
                None,
                Some(instance),
                None,
            )?
        };
        let editor = Self(control);
        if editor.send(
            EM_SETTEXTMODE,
            (TM_RICHTEXT.0 | TM_MULTILEVELUNDO.0) as usize,
            0,
        ) != 0
        {
            let _ = unsafe { DestroyWindow(control) };
            return Err(Error::new(
                HRESULT(0x80004005_u32 as i32),
                "Düz metin alanı oluşturulamadı.",
            ));
        }
        if !unsafe { SetWindowSubclass(control, Some(editor_proc), 1, 0) }.as_bool() {
            let _ = unsafe { DestroyWindow(control) };
            return Err(Error::new(
                HRESULT(0x80004005_u32 as i32),
                "Metin panosu kurulamadı.",
            ));
        }
        editor.send(EM_EXLIMITTEXT, 0, MAX_FILE_BYTES as isize);
        editor.send(EM_SETEVENTMASK, 0, (ENM_CHANGE | ENM_SELCHANGE) as isize);
        editor.set_wrap(true);
        let mut format = CHARFORMATW {
            cbSize: size_of::<CHARFORMATW>() as u32,
            dwMask: CFM_FACE | CFM_SIZE,
            yHeight: 220,
            ..Default::default()
        };
        for (slot, unit) in format.szFaceName.iter_mut().zip("Consolas".encode_utf16()) {
            *slot = unit;
        }
        editor.send(EM_SETCHARFORMAT, 0, &raw const format as isize);
        Ok(editor)
    }

    pub fn send(self, message: u32, wparam: usize, lparam: isize) -> isize {
        unsafe { SendMessageW(self.0, message, Some(WPARAM(wparam)), Some(LPARAM(lparam))).0 }
    }

    pub fn set_text(self, text: &str) -> Result<()> {
        let data: Vec<_> = text.replace('\n', "\r\n").encode_utf16().collect();
        let mut bytes =
            unsafe { std::slice::from_raw_parts(data.as_ptr().cast::<u8>(), data.len() * 2) };
        let mut stream = EDITSTREAM {
            dwCookie: &raw mut bytes as usize,
            dwError: 0,
            pfnCallback: Some(read_stream),
        };
        self.send(
            EM_STREAMIN,
            (SF_TEXT | SF_UNICODE) as usize,
            &raw mut stream as isize,
        );
        if stream.dwError != 0 {
            return Err(Error::new(
                HRESULT(0x80004005_u32 as i32),
                "Metin düzenleyiciye aktarılamadı.",
            ));
        }
        self.select(CHARRANGE { cpMin: 0, cpMax: 0 });
        self.send(EM_EMPTYUNDOBUFFER, 0, 0);
        self.mark_saved();
        Ok(())
    }

    pub fn is_modified(self) -> bool {
        self.send(EM_GETMODIFY, 0, 0) != 0
    }

    pub fn mark_saved(self) {
        self.send(EM_SETMODIFY, 0, 0);
    }

    pub fn color_text(self, base: COLORREF, spans: &[Span]) -> Result<()> {
        let mut raw = std::ptr::null_mut::<std::ffi::c_void>();
        self.send(EM_GETOLEINTERFACE, 0, &raw mut raw as isize);
        if raw.is_null() {
            return Err(Error::new(
                HRESULT(0x80004005_u32 as i32),
                "Metin biçimi alınamadı.",
            ));
        }
        let ole = unsafe { IUnknown::from_raw(raw) };
        let document = ole.cast::<ITextDocument>()?;
        let modified = self.is_modified();
        unsafe { document.Freeze()? };
        if let Err(error) = unsafe { document.Undo(tomSuspend.0) } {
            let _ = unsafe { document.Unfreeze() };
            return Err(error);
        }
        let mask = self.send(EM_SETEVENTMASK, 0, 0);
        let result = (|| {
            let format = CHARFORMATW {
                cbSize: size_of::<CHARFORMATW>() as u32,
                dwMask: CFM_COLOR,
                crTextColor: base,
                ..Default::default()
            };
            self.send(
                EM_SETCHARFORMAT,
                SCF_DEFAULT as usize,
                &raw const format as isize,
            );
            let length = self.len();
            // Include the final paragraph marker so newly typed text inherits the base color.
            let range = unsafe { document.Range(0, length + 1)? };
            unsafe { range.GetFont()?.SetForeColor(base.0 as i32)? };
            for span in spans {
                if span.end <= length {
                    unsafe {
                        range.SetRange(span.start, span.end)?;
                        range.GetFont()?.SetForeColor(span.color.0 as i32)?;
                    }
                }
            }
            Ok(())
        })();
        self.send(EM_SETMODIFY, usize::from(modified), 0);
        self.send(EM_SETEVENTMASK, 0, mask);
        unsafe {
            let resume = document.Undo(tomResume.0);
            let unfreeze = document.Unfreeze();
            result.and(resume.map(|_| ())).and(unfreeze.map(|_| ()))
        }
    }

    pub fn text(self) -> std::result::Result<String, std::string::FromUtf16Error> {
        String::from_utf16(&self.units()).map(|text| text.replace('\r', "\n"))
    }

    pub fn len(self) -> i32 {
        let request = GETTEXTLENGTHEX {
            flags: GTL_NUMCHARS | GTL_PRECISE,
            codepage: 1200,
        };
        self.send(EM_GETTEXTLENGTHEX, &raw const request as usize, 0)
            .max(0) as i32
    }

    fn units(self) -> Vec<u16> {
        let mut units = vec![0; self.len() as usize + 1];
        let request = GETTEXTEX {
            cb: (units.len() * 2) as u32,
            flags: GT_DEFAULT,
            codepage: 1200,
            ..Default::default()
        };
        let written = self.send(
            EM_GETTEXTEX,
            &raw const request as usize,
            units.as_mut_ptr() as isize,
        );
        units.truncate(written.max(0) as usize);
        units
    }

    pub fn selection(self) -> CHARRANGE {
        let mut range = CHARRANGE::default();
        self.send(EM_EXGETSEL, 0, &raw mut range as isize);
        range
    }

    pub fn select(self, range: CHARRANGE) {
        self.send(EM_EXSETSEL, 0, &raw const range as isize);
    }

    pub fn reveal(self, range: CHARRANGE) {
        self.select(range);
        self.send(EM_SCROLLCARET, 0, 0);
    }

    pub fn position(self) -> (usize, usize) {
        let end = self.selection().cpMin;
        if end <= 0 {
            return (1, 1);
        }
        let mut line = 1;
        let mut column = 1;
        for unit in self.range_units(CHARRANGE {
            cpMin: 0,
            cpMax: end,
        }) {
            match unit {
                13 => {
                    line += 1;
                    column = 1;
                }
                0xdc00..=0xdfff => {}
                _ => column += 1,
            }
        }
        (line, column)
    }

    fn range_units(self, selection: CHARRANGE) -> Vec<u16> {
        let mut units = vec![0u16; (selection.cpMax - selection.cpMin) as usize + 1];
        let mut range = TEXTRANGEW {
            chrg: selection,
            lpstrText: PWSTR(units.as_mut_ptr()),
        };
        let written = self.send(EM_GETTEXTRANGE, 0, &raw mut range as isize);
        units.truncate(written.max(0) as usize);
        units
    }

    fn copy(self) -> Result<bool> {
        let selection = self.selection();
        if selection.cpMax <= selection.cpMin {
            return Ok(false);
        }
        let mut text = Vec::new();
        for unit in self.range_units(selection) {
            text.push(unit);
            if unit == 13 {
                text.push(10);
            }
        }
        text.push(0);
        unsafe {
            OpenClipboard(Some(self.0))?;
            let result = (|| {
                let memory = GlobalAlloc(GMEM_MOVEABLE, text.len() * 2)?;
                let result = (|| {
                    let buffer = GlobalLock(memory).cast::<u16>();
                    if buffer.is_null() {
                        return Err(Error::from_thread());
                    }
                    std::ptr::copy_nonoverlapping(text.as_ptr(), buffer, text.len());
                    let _ = GlobalUnlock(memory);
                    EmptyClipboard()?;
                    SetClipboardData(UNICODE_CLIPBOARD, Some(HANDLE(memory.0)))?;
                    Ok(true)
                })();
                if result.is_err() {
                    let _ = GlobalFree(Some(memory));
                }
                result
            })();
            let _ = CloseClipboard();
            result
        }
    }

    pub fn set_wrap(self, wrap: bool) {
        self.send(EM_SETTARGETDEVICE, 0, isize::from(!wrap));
    }

    pub fn set_padding(self, horizontal: i32, vertical: i32) {
        let mut area = RECT::default();
        if unsafe { GetClientRect(self.0, &mut area) }.is_ok()
            && area.right > horizontal * 2
            && area.bottom > vertical * 2
        {
            area.left += horizontal;
            area.top += vertical;
            area.right -= horizontal;
            area.bottom -= vertical;
            self.send(EM_SETRECT, 0, &raw const area as isize);
        }
    }

    pub fn find(
        self,
        query: &[u16],
        start: i32,
        end: i32,
        flags: FINDREPLACE_FLAGS,
    ) -> Option<CHARRANGE> {
        if query.first().copied().unwrap_or_default() == 0 || start == end {
            return None;
        }
        let mut search = FINDTEXTEXW {
            chrg: CHARRANGE {
                cpMin: start,
                cpMax: end,
            },
            lpstrText: PCWSTR(query.as_ptr()),
            chrgText: CHARRANGE::default(),
        };
        let flags = flags & (FR_DOWN | FR_MATCHCASE | FR_WHOLEWORD);
        let result = self.send(EM_FINDTEXTEXW, flags.0 as usize, &raw mut search as isize);
        (result >= 0).then_some(search.chrgText)
    }

    pub fn replace(self, replacement: &[u16]) {
        self.send(EM_STOPGROUPTYPING, 0, 0);
        self.send(EM_REPLACESEL, 1, replacement.as_ptr() as isize);
        self.send(EM_STOPGROUPTYPING, 0, 0);
    }

    pub fn replace_all(
        self,
        query: &[u16],
        replacement: &[u16],
        flags: FINDREPLACE_FLAGS,
    ) -> Option<usize> {
        let original = self.units();
        let replacement = replacement
            .split(|&unit| unit == 0)
            .next()
            .unwrap_or_default();
        let end = original.len() as i32;
        let mut output = Vec::new();
        let mut cursor = 0;
        let mut count = 0;
        while let Some(found) = self.find(query, cursor, end, flags | FR_DOWN) {
            let next_size = output.len() + (found.cpMin - cursor) as usize + replacement.len();
            if next_size > MAX_FILE_BYTES {
                return None;
            }
            output.extend_from_slice(&original[cursor as usize..found.cpMin as usize]);
            output.extend_from_slice(replacement);
            cursor = found.cpMax;
            count += 1;
        }
        if count > 0 {
            if output.len() + original.len() - cursor as usize > MAX_FILE_BYTES {
                return None;
            }
            output.extend_from_slice(&original[cursor as usize..]);
            output.push(0);
            self.select(CHARRANGE {
                cpMin: 0,
                cpMax: end,
            });
            self.replace(&output);
            self.reveal(CHARRANGE { cpMin: 0, cpMax: 0 });
        }
        Some(count)
    }
}

unsafe extern "system" fn editor_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
    _: usize,
    _: usize,
) -> LRESULT {
    let editor = Editor(hwnd);
    match message {
        WM_COPY | WM_CUT => {
            if editor.copy().unwrap_or_default() && message == WM_CUT {
                editor.replace(&[0]);
            }
            LRESULT(0)
        }
        WM_PASTE => {
            if editor.send(EM_CANPASTE, UNICODE_CLIPBOARD as usize, 0) != 0 {
                editor.send(EM_PASTESPECIAL, UNICODE_CLIPBOARD as usize, 0);
            }
            LRESULT(0)
        }
        _ => unsafe { DefSubclassProc(hwnd, message, wparam, lparam) },
    }
}

unsafe extern "system" fn read_stream(
    cookie: usize,
    buffer: *mut u8,
    capacity: i32,
    written: *mut i32,
) -> u32 {
    // Rich Edit calls synchronously with the slice and buffers alive.
    unsafe {
        let remaining = &mut *(cookie as *mut &[u8]);
        let count = remaining.len().min(capacity.max(0) as usize);
        std::ptr::copy_nonoverlapping(remaining.as_ptr(), buffer, count);
        *remaining = &remaining[count..];
        *written = count as i32;
    }
    0
}
