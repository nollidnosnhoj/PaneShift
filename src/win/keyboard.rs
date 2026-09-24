//! Registered shortcuts intercepted before foreground applications consume them.
//! The hook only posts commands; window operations run on the application thread.
use super::error;
use crate::settings::Hotkey;
use std::{
    cell::RefCell,
    mem::zeroed,
    ptr::{null, null_mut},
    sync::{
        Arc,
        atomic::{AtomicU8, Ordering},
        mpsc,
    },
    thread::{self, JoinHandle},
};
use windows_sys::Win32::{
    Foundation::*,
    System::{LibraryLoader::GetModuleHandleW, Threading::GetCurrentThreadId},
    UI::{Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

pub(super) const COMMAND: u32 = WM_APP + 3;
type Bindings = [AtomicU8; 16 * 256];

struct Presses {
    down: [bool; 256],
    consumed: [bool; 256],
}
impl Default for Presses {
    fn default() -> Self {
        Self {
            down: [false; 256],
            consumed: [false; 256],
        }
    }
}

impl Presses {
    // Returns (consume event, command to post). A chord fires once per key press.
    fn event(&mut self, key: usize, up: bool, command: u8) -> (bool, u8) {
        if key >= self.down.len() {
            return (false, 0);
        }
        if up {
            self.down[key] = false;
            return (std::mem::take(&mut self.consumed[key]), 0);
        }
        let repeated = std::mem::replace(&mut self.down[key], true);
        if repeated {
            return (self.consumed[key], 0);
        }
        self.consumed[key] = command != 0;
        (self.consumed[key], command)
    }
}

struct State {
    target: HWND,
    bindings: Arc<Bindings>,
    presses: Presses,
}
thread_local! { static STATE: RefCell<Option<State>> = const { RefCell::new(None) }; }

unsafe extern "system" fn procedure(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        let event = &*(l as *const KBDLLHOOKSTRUCT);
        let key = event.vkCode as usize;
        if key < 256 {
            // The current key's async state is not updated yet. These are the
            // already-pressed modifiers, never the shortcut's current key.
            let held = |key: u16| GetAsyncKeyState(key as i32) < 0;
            let modifiers = (u32::from(held(VK_MENU)) * MOD_ALT)
                | (u32::from(held(VK_CONTROL)) * MOD_CONTROL)
                | (u32::from(held(VK_SHIFT)) * MOD_SHIFT)
                | (u32::from(held(VK_LWIN) || held(VK_RWIN)) * MOD_WIN);
            let consumed = STATE.with(|cell| {
                let mut state = cell.borrow_mut();
                let Some(state) = state.as_mut() else {
                    return false;
                };
                let command =
                    state.bindings[modifiers as usize * 256 + key].load(Ordering::Relaxed);
                let (consume, command) =
                    state
                        .presses
                        .event(key, event.flags & LLKHF_UP != 0, command);
                if command != 0
                    && PostMessageW(
                        state.target,
                        COMMAND,
                        command as usize,
                        GetForegroundWindow() as isize,
                    ) == 0
                {
                    state.presses.consumed[key] = false;
                    return false;
                }
                consume
            });
            if consumed {
                // Suppress WM_HOTKEY for this key too, so one press cannot run twice.
                return 1;
            }
        }
    }
    CallNextHookEx(null_mut(), code, w, l)
}

pub(super) struct KeyboardHook {
    bindings: Arc<Bindings>,
    thread_id: u32,
    thread: Option<JoinHandle<()>>,
}
impl KeyboardHook {
    pub fn start(target: HWND) -> Result<Self, String> {
        let bindings = Arc::new(std::array::from_fn(|_| AtomicU8::new(0)));
        let shared = Arc::clone(&bindings);
        let target = target as usize;
        let (ready_tx, ready_rx) = mpsc::sync_channel(1);
        let thread = thread::spawn(move || unsafe {
            let mut message: MSG = zeroed();
            PeekMessageW(&mut message, null_mut(), 0, 0, PM_NOREMOVE);
            STATE.with(|cell| {
                *cell.borrow_mut() = Some(State {
                    target: target as HWND,
                    bindings: shared,
                    presses: Presses::default(),
                })
            });
            let hook =
                SetWindowsHookExW(WH_KEYBOARD_LL, Some(procedure), GetModuleHandleW(null()), 0);
            if hook.is_null() {
                let _ = ready_tx.send(Err(error("Enable game shortcuts")));
                STATE.with(|cell| cell.borrow_mut().take());
                return;
            }
            if ready_tx.send(Ok(GetCurrentThreadId())).is_ok() {
                while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
                    TranslateMessage(&message);
                    DispatchMessageW(&message);
                }
            }
            UnhookWindowsHookEx(hook);
            STATE.with(|cell| cell.borrow_mut().take());
        });
        match ready_rx.recv().map_err(|e| e.to_string()).and_then(|r| r) {
            Ok(thread_id) => Ok(Self {
                bindings,
                thread_id,
                thread: Some(thread),
            }),
            Err(e) => {
                let _ = thread.join();
                Err(e)
            }
        }
    }
    pub fn clear(&self) {
        for entry in self.bindings.iter() {
            entry.store(0, Ordering::Relaxed);
        }
    }
    pub fn bind(&self, id: u8, shortcut: Hotkey) {
        self.bindings[shortcut.modifiers as usize * 256 + shortcut.key as usize]
            .store(id, Ordering::Relaxed);
    }
}
impl Drop for KeyboardHook {
    fn drop(&mut self) {
        self.clear();
        unsafe {
            PostThreadMessageW(self.thread_id, WM_QUIT, 0, 0);
        }
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consumes_only_bound_chords_once_until_release() {
        let mut presses = Presses::default();
        assert_eq!(presses.event(67, false, 14), (true, 14));
        assert_eq!(presses.event(67, false, 14), (true, 0));
        // Releasing modifiers or clearing a binding while held must not leak repeats.
        assert_eq!(presses.event(67, false, 0), (true, 0));
        assert_eq!(presses.event(67, true, 0), (true, 0));
        assert_eq!(presses.event(67, false, 0), (false, 0));
        assert_eq!(presses.event(67, false, 14), (false, 0));
        assert_eq!(presses.event(67, true, 14), (false, 0));
        assert_eq!(presses.event(67, false, 14), (true, 14));
        assert_eq!(presses.event(67, true, 14), (true, 0));
    }
}
