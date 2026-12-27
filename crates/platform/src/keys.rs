//! The keys the shell answers instead of Windows. The hook has a thread to itself: whatever the
//! rest of the program does, typing stays immediate.
use crate::Post;
use std::cell::RefCell;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering::Relaxed};
use windows::Win32::Foundation::*;
use windows::Win32::System::SystemInformation::GetTickCount64;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Key {
    /// The Windows key on its own.
    Win,
    /// Win+1…9, counted from 0; with Shift: a new window.
    App(usize, bool),
    Quick,
    Tray,
    Search,
    /// Win+R: the Run dialog of Windows.
    Run,
    /// Win+D: show the desktop / bring the windows back.
    Desktop,
    /// Win+V: what was copied.
    Clips,
    /// Win+M: minimise everything. Explorer owns this and does nothing with
    /// its taskbar hidden, so it is ours, like Win+D.
    MinimiseAll,
    /// Win+Shift+M: bring back what Win+M minimised.
    RestoreAll,
    /// Win+N: notifications and calendar. Explorer's panel is tied to its
    /// hidden taskbar clock, so this opens the home panel instead.
    Notifications,
    /// Alt+Tab pressed; true goes backwards.
    Switch(bool),
    /// Alt released: go to the chosen window.
    SwitchDone,
    /// A key pressed while the switcher is open.
    SwitchKey(u16),
    VolumeUp,
    VolumeDown,
    Mute,
}

pub static WIN: AtomicBool = AtomicBool::new(false);
pub static ALT_TAB: AtomicBool = AtomicBool::new(false);
pub static VOLUME: AtomicBool = AtomicBool::new(false);
pub static CLIPS: AtomicBool = AtomicBool::new(false);
/// Set by the shell while the window switcher is open.
pub static SWITCHING: AtomicBool = AtomicBool::new(false);
/// Ask the hook thread to forget every modifier it thinks is held.
static RESET: AtomicBool = AtomicBool::new(false);
/// Forget held Win/Alt/Shift and any half-finished switch. Called whenever
/// a full-screen game appears or goes, and after switching to one: a
/// release that went to the game must never leave Alt or Win logically
/// stuck, eating every shortcut after.
pub fn reset() {
    SWITCHING.store(false, Relaxed);
    RESET.store(true, Relaxed);
}
static THREAD: AtomicU32 = AtomicU32::new(0);
static STARTING: AtomicBool = AtomicBool::new(false);
/// Is the hook thread alive? The shell watchdog restarts it if not: a
/// stop/start race once left it dead for good, and every Win shortcut
/// silently stopped working until Smooth was restarted.
pub fn running() -> bool {
    THREAD.load(Relaxed) != 0 || STARTING.load(Relaxed)
}
/// When keys for a screenshot were pressed last, in milliseconds since the start of Windows; 0 for never.
static SNIP: AtomicU64 = AtomicU64::new(0);

/// Seconds since keys for a screenshot were pressed: Print Screen or Win+Shift+S.
pub fn since_snip() -> Option<u64> {
    let t = SNIP.load(Relaxed);
    (t != 0).then(|| unsafe { GetTickCount64() }.saturating_sub(t) / 1000)
}

/// What to do with one key event. No system calls, so it can be tested.
#[derive(Debug)]
struct Machine {
    win: bool,
    /// Something else was pressed while Win was down, and Windows saw it.
    used: bool,
    /// Something was pressed and we kept it, so Windows thinks Win was pressed alone.
    kept: bool,
    alt: bool,
    shift: bool,
    alt_kept: bool,
    down: [bool; 256],
    /// Keys whose press never got to Windows.
    eaten: [bool; 256],
}
impl Default for Machine {
    fn default() -> Self {
        Self { win: false, used: false, kept: false, alt: false, shift: false, alt_kept: false, down: [false; 256], eaten: [false; 256] }
    }
}
#[derive(Debug, PartialEq, Default)]
struct Verdict {
    swallow: bool,
    /// Slip a meaningless key in, so that releasing Win or Alt does not count as pressing it alone.
    mask: bool,
    key: Option<Key>,
}
struct On {
    win: bool,
    alt_tab: bool,
    volume: bool,
    clips: bool,
    switching: bool,
}

/// The modifiers as Windows sees them.
struct Held {
    win: bool,
    alt: bool,
    shift: bool,
    ctrl: bool,
}

impl Machine {
    fn reset(&mut self) {
        *self = Machine::default();
    }
    /// Some releases never arrive: after Win+L they go to the lock screen, and a program
    /// running as administrator keeps its keys to itself. Without this the letters typed next
    /// would be taken for shortcuts.
    fn agree(&mut self, vk: u16, h: Held) {
        if matches!(VIRTUAL_KEY(vk), VK_LWIN | VK_RWIN | VK_LMENU | VK_RMENU | VK_MENU | VK_LSHIFT | VK_RSHIFT | VK_SHIFT | VK_LCONTROL | VK_RCONTROL) {
            // These change with this very event.
            return;
        }
        self.win &= h.win;
        self.alt &= h.alt;
        self.shift &= h.shift;
        if !h.ctrl {
            self.down[VK_LCONTROL.0 as usize] = false;
            self.down[VK_RCONTROL.0 as usize] = false;
        }
        if !h.win {
            self.down[VK_LWIN.0 as usize] = false;
            self.down[VK_RWIN.0 as usize] = false;
        }
    }
    /// A release has to go where the press went. If Windows saw one and not the other, the key
    /// would stay down for every program.
    fn step(&mut self, vk: u16, down: bool, on: &On) -> Verdict {
        let i = vk as usize & 255;
        let was = std::mem::replace(&mut self.down[i], down);
        let mut out = self.decide(vk, down, was, on);
        if !down {
            out.swallow = std::mem::take(&mut self.eaten[i]);
        } else if !out.swallow {
            self.eaten[i] = false;
        } else if !was {
            self.eaten[i] = true;
        }
        out
    }
    fn decide(&mut self, vk: u16, down: bool, was: bool, on: &On) -> Verdict {
        let v = VIRTUAL_KEY(vk);
        let mut out = Verdict::default();
        match v {
            VK_LWIN | VK_RWIN => {
                if down {
                    if !was {
                        (self.win, self.used, self.kept) = (true, false, false);
                    }
                } else {
                    self.win = false;
                    if !self.used && (on.win || self.kept) {
                        out.mask = true;
                        if !self.kept {
                            out.key = Some(Key::Win);
                        }
                    }
                }
                return out;
            }
            VK_LMENU | VK_RMENU | VK_MENU => {
                if !down {
                    if on.switching {
                        out.key = Some(Key::SwitchDone);
                    }
                    out.mask = std::mem::take(&mut self.alt_kept);
                }
                self.alt = down;
                if self.win {
                    self.used = true;
                }
                return out;
            }
            VK_LSHIFT | VK_RSHIFT | VK_SHIFT => {
                self.shift = down;
                return out;
            }
            VK_LCONTROL | VK_RCONTROL | VK_CONTROL => {
                self.used |= self.win && down;
                return out;
            }
            _ => {}
        }
        if on.volume && !self.win {
            let k = match v {
                VK_VOLUME_UP => Some(Key::VolumeUp),
                VK_VOLUME_DOWN => Some(Key::VolumeDown),
                VK_VOLUME_MUTE => Some(Key::Mute),
                _ => None,
            };
            if let Some(k) = k {
                return Verdict { swallow: true, mask: false, key: (down && !(was && k == Key::Mute)).then_some(k) };
            }
        }
        if v == VK_TAB && self.alt && !self.win && on.alt_tab {
            self.alt_kept = true;
            return Verdict { swallow: true, mask: false, key: down.then_some(Key::Switch(self.shift)) };
        }
        if on.switching && self.alt {
            self.alt_kept = true;
            return Verdict { swallow: true, mask: false, key: down.then_some(Key::SwitchKey(vk)) };
        }
        if self.win {
            if !self.alt && !self.down[VK_LCONTROL.0 as usize] && !self.down[VK_RCONTROL.0 as usize] {
                let k = match vk {
                    0x56 if on.clips && !self.shift => Some(Key::Clips),
                    _ if !on.win => None,
                    0x31..=0x39 => Some(Key::App(vk as usize - 0x31, self.shift)),
                    0x41 if !self.shift => Some(Key::Quick),
                    0x42 if !self.shift => Some(Key::Tray),
                    // Win+Shift+S is a screenshot and stays with Windows.
                    0x53 | 0x51 if !self.shift => Some(Key::Search),
                    // Explorer answers Win+R itself, but with its taskbar hidden the dialog never
                    // appears, so this one is ours to answer. Win+Shift+R stays with Windows.
                    0x52 if !self.shift => Some(Key::Run),
                    // Explorer answers Win+D itself, but with its taskbar hidden it does
                    // nothing, so this one is ours too. Win+Shift+D stays with Windows.
                    0x44 if !self.shift => Some(Key::Desktop),
                    0x4D if !self.shift => Some(Key::MinimiseAll),
                    0x4D if self.shift => Some(Key::RestoreAll),
                    0x4E if !self.shift => Some(Key::Notifications),
                    _ => None,
                };
                if let Some(k) = k {
                    self.kept = true;
                    return Verdict { swallow: true, mask: false, key: (down && !was).then_some(k) };
                }
            }
            if down {
                self.used = true;
            }
        }
        out
    }
}

thread_local! {
    static STATE: RefCell<(Machine, Option<Post<Key>>)> = RefCell::new((Machine::default(), None));
}

const OURS: usize = 0x534d_4f4f;

fn mask_key() {
    const NOTHING: VIRTUAL_KEY = VIRTUAL_KEY(0xE8);
    unsafe {
        SendInput(&[press(NOTHING, false), press(NOTHING, true)], size_of::<INPUT>() as i32);
    }
}

fn press(v: VIRTUAL_KEY, up: bool) -> INPUT {
    INPUT { r#type: INPUT_KEYBOARD, Anonymous: INPUT_0 { ki: KEYBDINPUT { wVk: v, dwFlags: if up { KEYEVENTF_KEYUP } else { Default::default() }, dwExtraInfo: OURS, ..Default::default() } } }
}
/// Press Ctrl+V for the user.
pub fn paste() {
    unsafe {
        SendInput(&[press(VK_CONTROL, false), press(VK_V, false), press(VK_V, true), press(VK_CONTROL, true)], size_of::<INPUT>() as i32);
    }
}
/// Is something held down that would turn Ctrl+V into something else, or Enter, which would repeat?
pub fn busy() -> bool {
    [VK_LWIN, VK_RWIN, VK_SHIFT, VK_CONTROL, VK_MENU, VK_RETURN, VK_V].iter().any(|k| unsafe { GetAsyncKeyState(k.0 as i32) } < 0)
}

unsafe extern "system" fn hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    unsafe {
        if code == HC_ACTION as i32 {
            let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
            if k.dwExtraInfo != OURS {
                let down = matches!(w.0 as u32, WM_KEYDOWN | WM_SYSKEYDOWN);
                let alt_tab = ALT_TAB.load(Relaxed);
                // A switcher left open from before a game appeared must never
                // swallow Alt+Tab once our switcher is off: native switching
                // is the whole point of turning it off.
                if !alt_tab {
                    SWITCHING.store(false, Relaxed);
                }
                let on = On { win: WIN.load(Relaxed), alt_tab, volume: VOLUME.load(Relaxed), clips: CLIPS.load(Relaxed), switching: alt_tab && SWITCHING.load(Relaxed) };
                let v = STATE.with_borrow_mut(|(m, post)| {
                    let held = |v: VIRTUAL_KEY| GetAsyncKeyState(v.0 as i32) < 0;
                    let v = VIRTUAL_KEY(k.vkCode as u16);
                    if v == VK_SNAPSHOT || down && v == VK_S && held(VK_SHIFT) && (held(VK_LWIN) || held(VK_RWIN)) {
                        SNIP.store(GetTickCount64(), Relaxed);
                    }
                    if RESET.swap(false, Relaxed) {
                        m.reset();
                    }
                    m.agree(k.vkCode as u16, Held { win: held(VK_LWIN) || held(VK_RWIN), alt: held(VK_MENU), shift: held(VK_SHIFT), ctrl: held(VK_CONTROL) });
                    if on.switching && !m.alt && !held(VK_MENU) {
                        // Alt was released where we could not see it.
                        SWITCHING.store(false, Relaxed);
                        if let Some(p) = post.as_ref() {
                            p(Key::SwitchDone);
                        }
                    }
                    let v = m.step(k.vkCode as u16, down, &on);
                    if let (Some(key), Some(p)) = (v.key, post.as_ref()) {
                        // Before the shell gets to it, so the next key already goes to the switcher.
                        if matches!(key, Key::Switch(_)) {
                            SWITCHING.store(true, Relaxed);
                        }
                        p(key);
                    }
                    v
                });
                if v.mask {
                    mask_key();
                }
                if v.swallow {
                    return LRESULT(1);
                }
            }
        }
        CallNextHookEx(None, code, w, l)
    }
}

/// Install the hook. Does nothing if it is already there.
pub fn start(post: Post<Key>) {
    if THREAD.load(Relaxed) != 0 || STARTING.swap(true, Relaxed) {
        return;
    }
    let (tx, rx) = std::sync::mpsc::channel();
    crate::util::thread("keys", move || unsafe {
        let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
        STATE.set((Machine::default(), Some(post)));
        let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), None, 0);
        THREAD.store(GetCurrentThreadId(), Relaxed);
        let _ = tx.send(());
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {}
        if let Ok(h) = h {
            let _ = UnhookWindowsHookEx(h);
        }
        THREAD.store(0, Relaxed);
        STARTING.store(false, Relaxed);
    });
    let _ = rx.recv_timeout(std::time::Duration::from_secs(2));
}
/// Remove the hook entirely, for example while a game runs.
pub fn stop() {
    let t = THREAD.load(Relaxed);
    if t != 0 {
        unsafe {
            let _ = PostThreadMessageW(t, WM_QUIT, WPARAM(0), LPARAM(0));
        }
        // Wait properly: returning while the old thread is still dying made
        // the next start() a no-op, after which the thread exited and the
        // hook was gone for good.
        for _ in 0..1000 {
            if THREAD.load(Relaxed) == 0 && !STARTING.load(Relaxed) {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        SWITCHING.store(false, Relaxed);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    const ALL: On = On { win: true, alt_tab: true, volume: true, clips: true, switching: false };
    fn run(m: &mut Machine, on: &On, keys: &[(u16, bool)]) -> Vec<Verdict> {
        keys.iter().map(|k| m.step(k.0, k.1, on)).collect()
    }
    const LWIN: u16 = VK_LWIN.0;
    const ALT: u16 = VK_LMENU.0;
    const TAB: u16 = VK_TAB.0;

    #[test]
    fn win_alone_opens_start_and_hides_it_from_windows() {
        let v = run(&mut Machine::default(), &ALL, &[(LWIN, true), (LWIN, true), (LWIN, false)]);
        assert_eq!(v[2], Verdict { swallow: false, mask: true, key: Some(Key::Win) });
        assert!(v.iter().all(|v| !v.swallow));
    }
    #[test]
    fn windows_shortcuts_stay_with_windows() {
        // Win+E, Win+Shift+S
        for keys in [&[(LWIN, true), (0x45, true), (0x45, false), (LWIN, false)][..], &[(LWIN, true), (VK_LSHIFT.0, true), (0x53, true), (0x53, false), (VK_LSHIFT.0, false), (LWIN, false)]] {
            assert!(run(&mut Machine::default(), &ALL, keys).iter().all(|v| *v == Verdict::default()));
        }
    }
    #[test]
    fn numbered_apps() {
        let v = run(&mut Machine::default(), &ALL, &[(LWIN, true), (0x33, true), (0x33, true), (0x33, false), (LWIN, false)]);
        assert_eq!(v[1], Verdict { swallow: true, mask: false, key: Some(Key::App(2, false)) });
        assert_eq!(v[2], Verdict { swallow: true, ..Default::default() }, "holding the key does not repeat");
        assert_eq!(v[4], Verdict { swallow: false, mask: true, key: None }, "start must not open afterwards");
    }
    #[test]
    fn what_was_copied() {
        const V: u16 = 0x56;
        let press = [(LWIN, true), (V, true), (V, true), (V, false), (LWIN, false)];
        // With and without the Windows key itself; neither opens the Start menu of Windows afterwards.
        for on in [ALL, On { win: false, ..ALL }] {
            let v = run(&mut Machine::default(), &on, &press);
            assert_eq!(v[1], Verdict { swallow: true, mask: false, key: Some(Key::Clips) });
            assert_eq!((v[2].key, v[2].swallow, v[3].swallow), (None, true, true));
            assert_eq!(v[4], Verdict { swallow: false, mask: true, key: None });
        }
        // Otherwise the list of Windows opens, and Win+Shift+V is somebody else's.
        for (on, keys) in [(On { clips: false, ..ALL }, &press[..]), (ALL, &[(LWIN, true), (VK_LSHIFT.0, true), (V, true), (V, false)])] {
            assert!(run(&mut Machine::default(), &on, keys).iter().all(|v| *v == Verdict::default()));
        }
        // Nothing else is touched when only this is on.
        let v = run(&mut Machine::default(), &On { win: false, ..ALL }, &[(LWIN, true), (0x33, true), (0x33, false), (LWIN, false)]);
        assert!(v.iter().all(|v| *v == Verdict::default()));
    }

    #[test]
    fn run_dialog() {
        const R: u16 = 0x52;
        // Win+R is ours: Explorer's own dialog never appears while its taskbar is hidden.
        // Holding R does not repeat, and releasing Win afterwards must not open Start.
        let v = run(&mut Machine::default(), &ALL, &[(LWIN, true), (R, true), (R, true), (R, false), (LWIN, false)]);
        assert_eq!(v[1], Verdict { swallow: true, mask: false, key: Some(Key::Run) });
        assert_eq!((v[2].key, v[2].swallow, v[3].swallow), (None, true, true));
        assert_eq!(v[4], Verdict { swallow: false, mask: true, key: None });
        // Win+Shift+R and Win+Ctrl+R stay with Windows, as does Win+R with the Win key off.
        for (on, keys) in [
            (ALL, &[(LWIN, true), (VK_LSHIFT.0, true), (R, true), (R, false), (VK_LSHIFT.0, false), (LWIN, false)][..]),
            (ALL, &[(LWIN, true), (VK_LCONTROL.0, true), (R, true), (R, false), (VK_LCONTROL.0, false), (LWIN, false)][..]),
            (On { win: false, ..ALL }, &[(LWIN, true), (R, true), (R, false), (LWIN, false)][..]),
        ] {
            assert!(run(&mut Machine::default(), &on, keys).iter().all(|v| *v == Verdict::default()));
        }
    }

    #[test]
    fn show_desktop() {
        const D: u16 = 0x44;
        let v = run(&mut Machine::default(), &ALL, &[(LWIN, true), (D, true), (D, true), (D, false), (LWIN, false)]);
        assert_eq!(v[1], Verdict { swallow: true, mask: false, key: Some(Key::Desktop) });
        assert_eq!((v[2].key, v[2].swallow, v[3].swallow), (None, true, true));
        assert_eq!(v[4], Verdict { swallow: false, mask: true, key: None });
        // Win+Shift+D stays with Windows.
        let keys = [(LWIN, true), (VK_LSHIFT.0, true), (D, true), (D, false), (VK_LSHIFT.0, false), (LWIN, false)];
        assert!(run(&mut Machine::default(), &ALL, &keys).iter().all(|v| *v == Verdict::default()));
    }

    #[test]
    fn alt_tab() {
        let mut m = Machine::default();
        let v = run(&mut m, &ALL, &[(ALT, true), (TAB, true)]);
        assert_eq!(v[1].key, Some(Key::Switch(false)));
        let on = On { switching: true, ..ALL };
        let v = run(&mut m, &on, &[(TAB, false), (0x31, true), (ALT, false)]);
        assert_eq!(v[1], Verdict { swallow: true, mask: false, key: Some(Key::SwitchKey(0x31)) });
        assert_eq!(v[2], Verdict { swallow: false, mask: true, key: Some(Key::SwitchDone) });
    }
    #[test]
    fn releases_follow_their_presses() {
        const CTRL: u16 = VK_LCONTROL.0;
        const W: u16 = 0x57;
        let mut m = Machine::default();
        // AltGr is Ctrl and Alt together; W was held before.
        run(&mut m, &ALL, &[(W, true), (CTRL, true), (VK_RMENU.0, true), (TAB, true)]);
        let on = On { switching: true, ..ALL };
        let v = run(&mut m, &on, &[(W, true), (W, false), (CTRL, false), (TAB, false), (0x31, true), (VK_RMENU.0, false)]);
        assert!(v[0].swallow, "repeats belong to the switcher");
        assert!(!v[1].swallow && !v[2].swallow, "Windows saw these go down");
        assert!(v[3].swallow, "and this one it did not");
        assert!(run(&mut m, &ALL, &[(0x31, false)])[0].swallow, "even when the switcher is gone");
        // Win+3, and Win is let go first: what repeats now is typed.
        let v = run(&mut m, &ALL, &[(LWIN, true), (0x33, true), (LWIN, false), (0x33, true), (0x33, false)]);
        assert!(v[1].swallow && !v[3].swallow && !v[4].swallow);
    }
    #[test]
    fn a_release_that_never_came() {
        let mut m = Machine::default();
        // Win+L; Win is let go on the lock screen.
        run(&mut m, &ALL, &[(LWIN, true), (0x4C, true)]);
        m.agree(0x41, Held { win: false, alt: false, shift: false, ctrl: false });
        assert_eq!(m.step(0x41, true, &ALL), Verdict::default(), "just the letter a");
    }
    #[test]
    fn every_windows_shortcut_is_ours_or_windows() {
        // Ours: the ones Explorer answers from its hidden taskbar, plus our panels.
        for (vk, shift, key) in [
            (0x56, false, Key::Clips),
            (0x41, false, Key::Quick),
            (0x42, false, Key::Tray),
            (0x53, false, Key::Search),
            (0x51, false, Key::Search),
            (0x52, false, Key::Run),
            (0x44, false, Key::Desktop),
            (0x4D, false, Key::MinimiseAll),
            (0x4D, true, Key::RestoreAll),
            (0x4E, false, Key::Notifications),
        ] {
            let mut keys = vec![(LWIN, true)];
            if shift {
                keys.push((VK_LSHIFT.0, true));
            }
            keys.push((vk, true));
            let v = run(&mut Machine::default(), &ALL, &keys);
            assert_eq!(v.last().unwrap().key, Some(key), "vk {vk:#x} shift {shift}");
            assert!(v.last().unwrap().swallow);
        }
        // Windows': shell-service shortcuts keep working with the taskbar hidden
        // (Explorer window, Settings, lock, screenshot, task view, snap, emoji,
        // voice, game bar, Win+X menu, accessibility, cast, widgets, snap
        // layouts, feedback, display, input switch, HDR) and must pass through
        // untouched, with no Start afterwards.
        for (vk, shift) in [
            (0x45, false),
            (0x49, false),
            (0x4C, false),
            (0x53, true),
            (TAB, false),
            (VK_LEFT.0, false),
            (VK_RIGHT.0, false),
            (VK_UP.0, false),
            (VK_DOWN.0, false),
            (VK_SPACE.0, false),
            (0xBE, false),
            (0x48, false),
            (0x47, false),
            (0x58, false),
            (0x55, false),
            (0x4B, false),
            (0x57, false),
            (0x5A, false),
            (0x46, false),
            (0x50, false),
            (0x54, false),
            (0x43, false),
            (VK_HOME.0, false),
        ] {
            let mut keys = vec![(LWIN, true)];
            if shift {
                keys.push((VK_LSHIFT.0, true));
            }
            keys.extend([(vk, true), (vk, false)]);
            if shift {
                keys.push((VK_LSHIFT.0, false));
            }
            keys.push((LWIN, false));
            assert!(run(&mut Machine::default(), &ALL, &keys).iter().all(|v| *v == Verdict::default()), "vk {vk:#x} shift {shift} stays with Windows");
        }
    }
    #[test]
    fn reset_forgets_stuck_modifiers() {
        let mut m = Machine::default();
        // Alt and Win held, Tab eaten by the switcher, then the game took
        // the releases: without a reset every key after is a shortcut.
        run(&mut m, &ALL, &[(ALT, true), (TAB, true), (LWIN, true)]);
        m.reset();
        assert_eq!(m.step(TAB, true, &ALL), Verdict::default(), "plain Tab again");
        assert_eq!(m.step(0x56, true, &ALL), Verdict::default(), "plain V, not Win+V");
        assert_eq!(m.step(0x44, true, &ALL), Verdict::default(), "plain D, not Win+D");
    }
    #[test]
    fn alt_tab_off_is_native() {
        // While a full-screen game exists the shell turns its switcher off:
        // Alt+Tab must reach Windows exactly as pressed.
        let off = On { alt_tab: false, ..ALL };
        let v = run(&mut Machine::default(), &off, &[(ALT, true), (TAB, true), (TAB, false), (ALT, false)]);
        assert!(v.iter().all(|v| *v == Verdict::default()));
    }
    #[test]
    fn everything_off_changes_nothing() {
        let off = On { win: false, alt_tab: false, volume: false, clips: false, switching: false };
        let v = run(&mut Machine::default(), &off, &[(LWIN, true), (0x31, true), (0x56, true), (LWIN, false), (ALT, true), (TAB, true), (ALT, false), (VK_VOLUME_UP.0, true)]);
        assert!(v.iter().all(|v| *v == Verdict::default()));
    }
}
