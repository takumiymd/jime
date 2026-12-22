use crate::session::{InputSession, KeyCommand, SessionResponse, SessionState};
use std::ffi::CString;
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::ptr;

pub struct JimeSession {
    inner: InputSession,
    last_resp: SessionResponse,
    committed_c: Option<CString>,
    preedit_c: Vec<CString>,
    cand_surface_c: Vec<CString>,
    cand_label_c: Vec<CString>,
}

const MOD_SHIFT: u32 = 1 << 0;
const MOD_CTRL: u32 = 1 << 2;
const MOD_ALT: u32 = 1 << 3;
const MOD_SUPER: u32 = 1 << 6;

const XKB_KEY_BACKSPACE: u32 = 0xff08;
const XKB_KEY_TAB: u32 = 0xff09;
const XKB_KEY_ISO_LEFT_TAB: u32 = 0xfe20;
const XKB_KEY_RETURN: u32 = 0xff0d;
const XKB_KEY_KP_ENTER: u32 = 0xff8d;
const XKB_KEY_ESCAPE: u32 = 0xff1b;
const XKB_KEY_LEFT: u32 = 0xff51;
const XKB_KEY_UP: u32 = 0xff52;
const XKB_KEY_RIGHT: u32 = 0xff53;
const XKB_KEY_DOWN: u32 = 0xff54;
const XKB_KEY_PAGE_UP: u32 = 0xff55;
const XKB_KEY_PAGE_DOWN: u32 = 0xff56;
const XKB_KEY_F6: u32 = 0xffc3;
const XKB_KEY_F7: u32 = 0xffc4;
const XKB_KEY_F8: u32 = 0xffc5;
const XKB_KEY_F9: u32 = 0xffc6;
const XKB_KEY_F10: u32 = 0xffc7;
const XKB_KEY_HENKAN: u32 = 0xff23;
const XKB_KEY_MUHENKAN: u32 = 0xff22;

impl JimeSession {
    fn sync_cache(&mut self) {
        self.committed_c = self
            .last_resp
            .committed
            .as_ref()
            .and_then(|s| CString::new(s.as_str()).ok());
        self.preedit_c = self
            .last_resp
            .preedit
            .iter()
            .map(|p| CString::new(p.text.as_str()).unwrap_or_default())
            .collect();
        self.cand_surface_c = self
            .last_resp
            .candidates
            .iter()
            .map(|c| CString::new(c.surface.as_str()).unwrap_or_default())
            .collect();
        self.cand_label_c = self
            .last_resp
            .candidates
            .iter()
            .map(|c| CString::new(display_label(&c.label)).unwrap_or_default())
            .collect();
    }
}

fn display_label(label: &str) -> &str {
    match label {
        "カタカナ"
        | "ひらがな"
        | "半角カタカナ"
        | "英数"
        | "全角英数"
        | "全角数字"
        | "漢数字"
        | "日付"
        | "小書き"
        | "小書きカタカナ" => label,
        _ => "",
    }
}

/// Returns null if the session could not be created.
#[no_mangle]
pub extern "C" fn jime_session_new() -> *mut JimeSession {
    catch_unwind(|| {
        static WARM_UP: std::sync::Once = std::sync::Once::new();
        WARM_UP.call_once(|| {
            let _ = std::thread::Builder::new()
                .name("jime-warm-up".into())
                .spawn(|| {
                    crate::lexicon::Lexicon::global();
                    // Loading the model takes a moment; do it before the first Space.
                    crate::kanaformer::Kanaformer::global();
                });
        });
        let inner = InputSession::new();
        let last_resp = inner.snapshot(false);
        let mut sess = Box::new(JimeSession {
            inner,
            last_resp,
            committed_c: None,
            preedit_c: Vec::new(),
            cand_surface_c: Vec::new(),
            cand_label_c: Vec::new(),
        });
        sess.sync_cache();
        Box::into_raw(sess)
    })
    .unwrap_or(ptr::null_mut())
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_free(ptr: *mut JimeSession) {
    if !ptr.is_null() {
        drop(Box::from_raw(ptr));
    }
}

/// Sets the text before the cursor, as the app reports it (UTF-8). Null or empty clears it.
/// Only the last [`crate::session::MAX_CONTEXT`] characters are kept, in memory.
#[no_mangle]
pub unsafe extern "C" fn jime_session_set_context(ptr: *mut JimeSession, text: *const c_char) {
    let Some(sess) = ptr.as_mut() else {
        return;
    };
    let text = if text.is_null() {
        ""
    } else {
        std::ffi::CStr::from_ptr(text).to_str().unwrap_or("")
    };
    let _ = catch_unwind(AssertUnwindSafe(|| sess.inner.set_context(text)));
}

/// The field changed or its cursor moved: forgets the composition and the text before it.
#[no_mangle]
pub unsafe extern "C" fn jime_session_reset(ptr: *mut JimeSession) {
    if let Some(sess) = ptr.as_mut() {
        let _ = catch_unwind(AssertUnwindSafe(|| {
            sess.inner.reset();
            sess.inner.forget_context();
            sess.last_resp = sess.inner.snapshot(false);
            sess.sync_cache();
        }));
    }
}

/// Handles a key. When JIME leaves the key to the app, the text before the cursor is kept
/// in step with what the app does with it, for apps that don't report that text.
#[no_mangle]
pub unsafe extern "C" fn jime_session_process_key(
    ptr: *mut JimeSession,
    keysym: u32,
    mods: u32,
) -> bool {
    let handled = process_key(ptr, keysym, mods);
    if !handled {
        if let Some(sess) = ptr.as_mut() {
            let _ = catch_unwind(AssertUnwindSafe(|| {
                note_app_key(&mut sess.inner, keysym, mods)
            }));
        }
    }
    handled
}

fn note_app_key(s: &mut InputSession, keysym: u32, mods: u32) {
    const MODIFIERS: std::ops::RangeInclusive<u32> = 0xffe1..=0xffee;
    const XKB_KEY_ISO_LEVEL3_SHIFT: u32 = 0xfe03;
    if MODIFIERS.contains(&keysym) || keysym == XKB_KEY_ISO_LEVEL3_SHIFT {
        return;
    }
    if (mods & (MOD_CTRL | MOD_ALT | MOD_SUPER)) != 0 {
        s.forget_context();
        return;
    }
    match keysym {
        XKB_KEY_BACKSPACE => s.context_backspace(),
        XKB_KEY_RETURN | XKB_KEY_KP_ENTER => s.push_context("\n"),
        0x20..=0x7e => s.push_context(&(keysym as u8 as char).to_string()),
        _ => s.forget_context(),
    }
}

unsafe fn process_key(ptr: *mut JimeSession, keysym: u32, mods: u32) -> bool {
    let Some(sess) = ptr.as_mut() else {
        return false;
    };

    if (mods & (MOD_ALT | MOD_SUPER)) != 0 {
        return false;
    }

    let shift = (mods & MOD_SHIFT) != 0;
    let ctrl = (mods & MOD_CTRL) != 0;
    let active = sess.inner.state() != SessionState::Idle;

    let cmd = if ctrl {
        if !active {
            return false;
        }
        match keysym {
            k if k == b'j' as u32 || k == b'J' as u32 => Some(KeyCommand::CtrlJ),
            k if k == b'k' as u32 || k == b'K' as u32 => Some(KeyCommand::CtrlK),
            k if k == b'l' as u32 || k == b'L' as u32 => Some(KeyCommand::CtrlL),
            _ => None,
        }
    } else {
        match keysym {
            0x20 => {
                if !active {
                    return false;
                }
                if shift {
                    Some(KeyCommand::ShiftSpace)
                } else {
                    Some(KeyCommand::Space)
                }
            }
            XKB_KEY_HENKAN => {
                if active {
                    Some(KeyCommand::Space)
                } else {
                    None
                }
            }
            XKB_KEY_MUHENKAN => {
                if active {
                    Some(KeyCommand::CtrlK)
                } else {
                    None
                }
            }
            XKB_KEY_TAB => {
                if !active {
                    return false;
                }
                if shift {
                    Some(KeyCommand::ShiftTab)
                } else {
                    Some(KeyCommand::Tab)
                }
            }
            XKB_KEY_ISO_LEFT_TAB => {
                if active {
                    Some(KeyCommand::ShiftTab)
                } else {
                    None
                }
            }
            XKB_KEY_RETURN | XKB_KEY_KP_ENTER => {
                if active {
                    Some(KeyCommand::Enter)
                } else {
                    None
                }
            }
            XKB_KEY_BACKSPACE => {
                if active {
                    Some(KeyCommand::Backspace)
                } else {
                    None
                }
            }
            XKB_KEY_ESCAPE => {
                if active {
                    Some(KeyCommand::Escape)
                } else {
                    None
                }
            }
            XKB_KEY_LEFT => {
                if !active {
                    return false;
                }
                if shift {
                    Some(KeyCommand::ShiftLeft)
                } else {
                    Some(KeyCommand::Left)
                }
            }
            XKB_KEY_RIGHT => {
                if !active {
                    return false;
                }
                if shift {
                    Some(KeyCommand::ShiftRight)
                } else {
                    Some(KeyCommand::Right)
                }
            }
            XKB_KEY_UP => {
                if active {
                    Some(KeyCommand::Up)
                } else {
                    None
                }
            }
            XKB_KEY_DOWN => {
                if active {
                    Some(KeyCommand::Down)
                } else {
                    None
                }
            }
            XKB_KEY_PAGE_UP => {
                if active {
                    Some(KeyCommand::PageUp)
                } else {
                    None
                }
            }
            XKB_KEY_PAGE_DOWN => {
                if active {
                    Some(KeyCommand::PageDown)
                } else {
                    None
                }
            }
            XKB_KEY_F6 => {
                if active {
                    Some(KeyCommand::F6)
                } else {
                    None
                }
            }
            XKB_KEY_F7 => {
                if active {
                    Some(KeyCommand::F7)
                } else {
                    None
                }
            }
            XKB_KEY_F8 => {
                if active {
                    Some(KeyCommand::F8)
                } else {
                    None
                }
            }
            XKB_KEY_F9 => {
                if active {
                    Some(KeyCommand::F9)
                } else {
                    None
                }
            }
            XKB_KEY_F10 => {
                if active {
                    Some(KeyCommand::F10)
                } else {
                    None
                }
            }
            0x31..=0x39 if sess.inner.state() == SessionState::Converting => {
                let page_offset = (sess.last_resp.selected_candidate / 9) * 9;
                Some(KeyCommand::SelectCandidate(
                    page_offset + (keysym - 0x31) as usize,
                ))
            }
            0x21..=0x7e => {
                let ch = keysym as u8 as char;
                if active
                    || ch.is_ascii_alphanumeric()
                    || matches!(ch, '-' | ',' | '.' | '[' | ']' | '/' | '\'' | '?' | '!')
                {
                    Some(KeyCommand::Char(ch))
                } else {
                    None
                }
            }
            _ => None,
        }
    };

    let Some(command) = cmd else {
        return false;
    };

    let res = catch_unwind(AssertUnwindSafe(|| {
        sess.last_resp = sess.inner.handle_key(command);
        sess.sync_cache();
        sess.last_resp.handled
    }));
    res.unwrap_or(false)
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_flush(ptr: *mut JimeSession) -> *const c_char {
    let Some(sess) = ptr.as_mut() else {
        return ptr::null();
    };
    if sess.inner.state() == SessionState::Idle {
        return ptr::null();
    }
    let flushed = catch_unwind(AssertUnwindSafe(|| {
        sess.last_resp = sess.inner.handle_key(KeyCommand::Enter);
        sess.sync_cache();
    }));
    if flushed.is_err() {
        return ptr::null();
    }
    sess.committed_c
        .as_ref()
        .map(|c| c.as_ptr())
        .unwrap_or(ptr::null())
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_select_candidate(ptr: *mut JimeSession, idx: usize) -> bool {
    let Some(sess) = ptr.as_mut() else {
        return false;
    };
    catch_unwind(AssertUnwindSafe(|| {
        sess.last_resp = sess.inner.handle_key(KeyCommand::SelectCandidate(idx));
        sess.sync_cache();
        sess.last_resp.handled
    }))
    .unwrap_or(false)
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_committed(ptr: *const JimeSession) -> *const c_char {
    let Some(sess) = ptr.as_ref() else {
        return ptr::null();
    };
    sess.committed_c
        .as_ref()
        .map(|c| c.as_ptr())
        .unwrap_or(ptr::null())
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_preedit_count(ptr: *const JimeSession) -> usize {
    ptr.as_ref().map(|s| s.preedit_c.len()).unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_preedit_text(
    ptr: *const JimeSession,
    idx: usize,
) -> *const c_char {
    let Some(sess) = ptr.as_ref() else {
        return ptr::null();
    };
    sess.preedit_c
        .get(idx)
        .map(|c| c.as_ptr())
        .unwrap_or(ptr::null())
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_preedit_highlighted(
    ptr: *const JimeSession,
    idx: usize,
) -> bool {
    let Some(sess) = ptr.as_ref() else {
        return false;
    };
    sess.last_resp
        .preedit
        .get(idx)
        .map(|p| p.highlighted)
        .unwrap_or(false)
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_candidate_count(ptr: *const JimeSession) -> usize {
    ptr.as_ref().map(|s| s.cand_surface_c.len()).unwrap_or(0)
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_candidate_surface(
    ptr: *const JimeSession,
    idx: usize,
) -> *const c_char {
    let Some(sess) = ptr.as_ref() else {
        return ptr::null();
    };
    sess.cand_surface_c
        .get(idx)
        .map(|c| c.as_ptr())
        .unwrap_or(ptr::null())
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_candidate_label(
    ptr: *const JimeSession,
    idx: usize,
) -> *const c_char {
    let Some(sess) = ptr.as_ref() else {
        return ptr::null();
    };
    sess.cand_label_c
        .get(idx)
        .map(|c| c.as_ptr())
        .unwrap_or(ptr::null())
}

#[no_mangle]
pub unsafe extern "C" fn jime_session_selected_candidate(ptr: *const JimeSession) -> usize {
    ptr.as_ref()
        .map(|s| s.last_resp.selected_candidate)
        .unwrap_or(0)
}

#[cfg(test)]
mod context_tests {
    use super::*;
    use std::ffi::CString;

    fn context(sess: *mut JimeSession) -> String {
        unsafe { (*sess).inner.context().to_string() }
    }

    #[test]
    fn the_text_before_the_cursor_follows_the_app_and_the_commits() {
        unsafe {
            jime_session_set_context(ptr::null_mut(), ptr::null());
            let sess = jime_session_new();

            let before = CString::new("傘を持って").unwrap();
            jime_session_set_context(sess, before.as_ptr());
            assert_eq!(context(sess), "傘を持って");

            for k in *b"ka" {
                assert!(jime_session_process_key(sess, k as u32, 0));
            }
            assert!(jime_session_process_key(sess, XKB_KEY_RETURN, 0));
            assert_eq!(context(sess), "傘を持ってか");

            assert!(!jime_session_process_key(sess, XKB_KEY_BACKSPACE, 0));
            assert!(!jime_session_process_key(sess, XKB_KEY_RETURN, 0));
            assert!(!jime_session_process_key(sess, 0xffe1, MOD_SHIFT));
            assert_eq!(context(sess), "傘を持って\n");

            assert!(!jime_session_process_key(sess, XKB_KEY_LEFT, 0));
            assert_eq!(context(sess), "");
            jime_session_set_context(sess, before.as_ptr());
            assert!(!jime_session_process_key(sess, b'v' as u32, MOD_CTRL));
            assert_eq!(context(sess), "");

            let long = CString::new("あ".repeat(100) + "終わり").unwrap();
            jime_session_set_context(sess, long.as_ptr());
            assert_eq!(context(sess).chars().count(), crate::session::MAX_CONTEXT);
            assert!(context(sess).ends_with("終わり"));
            jime_session_reset(sess);
            assert_eq!(context(sess), "");
            jime_session_set_context(sess, before.as_ptr());
            jime_session_set_context(sess, ptr::null());
            assert_eq!(context(sess), "");

            jime_session_free(sess);
        }
    }
}
