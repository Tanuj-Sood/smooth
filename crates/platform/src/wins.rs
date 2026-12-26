//! Open windows: which there are, whose they are, and what can be done with them.
use crate::util::{file_stem, hwnd, id, process_path, text};
use crate::Post;
use smooth_core::layout::land;
use smooth_core::{rect, Rect};
use std::cell::{Cell, RefCell};
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::time::{Duration, Instant};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::Packaging::Appx::GetApplicationUserModelId;
use windows::Win32::System::Threading::*;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

#[derive(Clone, Debug, PartialEq)]
pub struct Win {
    pub hwnd: isize,
    pub title: String,
    /// The app's own id if it has one.
    pub aumid: String,
    pub exe: String,
    pub pid: u32,
    pub minimized: bool,
    pub monitor: isize,
}

#[derive(Clone)]
struct Owner {
    aumid: String,
    exe: String,
    pid: u32,
}

/// Remembers who owns which window, so listing them is cheap.
#[derive(Default)]
pub struct Lister {
    owners: RefCell<HashMap<isize, Owner>>,
}

fn class(h: HWND) -> String {
    let mut b = [0u16; 128];
    let n = unsafe { GetClassNameW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}
fn cloaked(h: HWND) -> bool {
    let mut v = 0u32;
    unsafe {
        let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut v as *mut _ as _, 4);
    }
    v != 0
}
pub fn title(h: isize) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(hwnd(h), &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

/// A transparent window that lets clicks through.
fn click_through(ex: WINDOW_EX_STYLE) -> bool {
    ex.contains(WS_EX_TRANSPARENT | WS_EX_LAYERED)
}
/// Overlays that never take focus or clicks do not count as full-screen apps.
fn overlay_style(ex: WINDOW_EX_STYLE) -> bool {
    click_through(ex) || ex.contains(WS_EX_NOACTIVATE)
}

/// Would the taskbar show it?
fn on_taskbar(h: HWND) -> bool {
    unsafe {
        if !IsWindowVisible(h).as_bool() {
            return false;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(h, GWL_EXSTYLE) as u32);
        if click_through(ex) {
            return false;
        }
        let forced = ex.contains(WS_EX_APPWINDOW);
        if !forced && (ex.contains(WS_EX_TOOLWINDOW) || ex.contains(WS_EX_NOACTIVATE) || GetWindow(h, GW_OWNER).is_ok_and(|o| !o.is_invalid())) {
            return false;
        }
        // Apps may ask the taskbar to leave a window out.
        if !GetPropW(h, w!("ITaskList_Deleted")).is_invalid() || cloaked(h) {
            return false;
        }
        !matches!(class(h).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}

fn window_aumid(h: HWND) -> Option<String> {
    unsafe {
        let s: IPropertyStore = SHGetPropertyStoreForWindow(h).ok()?;
        let v = s.GetValue(&PKEY_AppUserModel_ID).ok()?;
        let t = v.to_string();
        (!t.is_empty()).then_some(t)
    }
}
fn process_aumid(pid: u32) -> Option<String> {
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid).ok()?;
        let (mut b, mut n) = ([0u16; 256], 256u32);
        let r = GetApplicationUserModelId(p, &mut n, Some(PWSTR(b.as_mut_ptr())));
        let _ = CloseHandle(p);
        r.is_ok().then(|| text(&b))
    }
}
fn owner_of(h: HWND) -> Owner {
    unsafe {
        let mut pid = 0;
        GetWindowThreadProcessId(h, Some(&mut pid));
        // Store apps live inside a frame that belongs to someone else.
        if class(h) == "ApplicationFrameWindow" {
            if let Ok(c) = FindWindowExW(Some(h), None, w!("Windows.UI.Core.CoreWindow"), None) {
                GetWindowThreadProcessId(c, Some(&mut pid));
            }
        }
        Owner { aumid: window_aumid(h).or_else(|| process_aumid(pid)).unwrap_or_default(), exe: process_path(pid).unwrap_or_default(), pid }
    }
}

impl Lister {
    /// Front to back.
    pub fn list(&self) -> Vec<Win> {
        unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
            unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
            true.into()
        }
        let mut all: Vec<HWND> = Vec::with_capacity(256);
        unsafe {
            let _ = EnumWindows(Some(add), LPARAM(&mut all as *mut _ as isize));
        }
        let mut owners = self.owners.borrow_mut();
        let out: Vec<Win> = all
            .into_iter()
            .filter(|h| on_taskbar(*h))
            .filter_map(|h| {
                let t = title(id(h));
                if t.is_empty() {
                    return None;
                }
                let o = owners.entry(id(h)).or_insert_with(|| owner_of(h)).clone();
                let monitor = unsafe { MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST).0 as isize };
                Some(Win { hwnd: id(h), title: t, aumid: o.aumid, exe: o.exe, pid: o.pid, minimized: unsafe { IsIconic(h).as_bool() }, monitor })
            })
            .collect();
        let live: std::collections::HashSet<isize> = out.iter().map(|w| w.hwnd).collect();
        owners.retain(|h, _| live.contains(h));
        out
    }
}

/// A visible taskbar window belonging to this app id, if one exists.
/// Used to verify a launch actually showed something: a packaged or
/// single-instance app can accept activation, return success, and still
/// never put a window on screen.
pub fn window_for_aumid(aumid: &str) -> Option<isize> {
    let family = aumid.split('!').next().unwrap_or(aumid);
    Lister::default().list().into_iter().find(|w| w.aumid.eq_ignore_ascii_case(aumid) || w.aumid.split('!').next().is_some_and(|f| f.eq_ignore_ascii_case(family))).map(|w| w.hwnd)
}
/// Every visible window's app id, for diagnosing a launch that showed
/// nothing (debug log only).
pub fn visible_aumids() -> Vec<String> {
    Lister::default().list().into_iter().map(|w| format!("{}:{}", w.hwnd, w.aumid)).collect()
}
/// Every top-level window belonging to this app id, hidden or cloaked
/// included, described for the debug log. A tray-hidden single instance
/// keeps a real window that the taskbar list never shows; surfacing it
/// directly is the one signal such an app cannot ignore.
pub fn all_windows_for_aumid(aumid: &str) -> Vec<(isize, String)> {
    unsafe extern "system" fn add(h: HWND, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        true.into()
    }
    let family = aumid.split('!').next().unwrap_or(aumid);
    let mut all: Vec<HWND> = Vec::with_capacity(256);
    unsafe {
        let _ = EnumWindows(Some(add), LPARAM(&mut all as *mut _ as isize));
    }
    all.into_iter()
        .filter_map(|h| {
            let o = owner_of(h);
            let mine = o.aumid.eq_ignore_ascii_case(aumid)
                || o.aumid.split('!').next().is_some_and(|f| f.eq_ignore_ascii_case(family))
                || o.exe.to_lowercase().contains(&format!("\\{}_", family.split('_').next().unwrap_or(family).to_lowercase()));
            mine.then(|| {
                let (vis, iconic, cloak) = unsafe { (IsWindowVisible(h).as_bool(), IsIconic(h).as_bool(), cloaked(h)) };
                (id(h), format!("hwnd={} pid={} class={} title={:?} aumid={} exe={} visible={vis} iconic={iconic} cloaked={cloak}", id(h), o.pid, class(h), title(id(h)), o.aumid, o.exe))
            })
        })
        .collect()
}
/// Show a hidden window and bring it forward.
pub fn surface(h: isize) {
    unsafe {
        let w = hwnd(h);
        let _ = ShowWindowAsync(w, SW_RESTORE);
        let _ = ShowWindowAsync(w, SW_SHOW);
        crate::util::earn_foreground();
        let _ = SetForegroundWindow(w);
        let _ = BringWindowToTop(w);
    }
}
pub fn foreground() -> isize {
    unsafe { id(GetForegroundWindow()) }
}
/// The window itself, or the main one if it is a dialog of it.
pub fn root_owner(h: isize) -> isize {
    unsafe { id(GetAncestor(hwnd(h), GA_ROOTOWNER)) }
}
pub fn pid(h: HWND) -> u32 {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut p)) };
    p
}
pub fn exists(h: isize) -> bool {
    unsafe { IsWindow(Some(hwnd(h))).as_bool() }
}
/// A window a click can actually bring back. One hidden to the tray is not:
/// activating it does nothing, and the app must be started instead so its
/// single-instance signal shows it again.
pub fn usable(h: isize) -> bool {
    unsafe { exists(h) && (IsWindowVisible(hwnd(h)).as_bool() || IsIconic(hwnd(h)).as_bool()) }
}
/// Restore a minimised window. Windows refuses `ShowWindowAsync` for programs
/// that run as administrator (Task Manager among them): they get the keyboard
/// but stay minimised. Switching to them is allowed and brings them back.
fn restore(h: isize) {
    unsafe {
        let w = hwnd(h);
        if IsIconic(w).as_bool() && !ShowWindowAsync(w, SW_RESTORE).as_bool() {
            crate::util::earn_foreground();
            SwitchToThisWindow(w, true);
        }
    }
}
/// Whether bringing a window forward is worth another try. The window that
/// was in front when the user chose the target may still be in front simply
/// because the first request was dropped (a minimised full-screen game at
/// another resolution, mid display-mode change) — that is the failure being
/// retried, not a new choice. Only a *different* third window coming to the
/// front means the user chose something else instead.
fn retry_forward(target_alive: bool, target_front: bool, front: isize, front_at_start: isize, front_is_ours_or_desktop: bool, tries: u32) -> bool {
    target_alive && !target_front && tries < 10 && (front_is_ours_or_desktop || front == front_at_start)
}
fn front_is_ours_or_desktop() -> bool {
    unsafe {
        let f = GetForegroundWindow();
        f.0.is_null() || pid(f) == GetCurrentProcessId() || matches!(class(f).as_str(), "Progman" | "WorkerW" | "Shell_TrayWnd" | "Shell_SecondaryTrayWnd")
    }
}
/// Newer activations cancel older retry loops, so two Alt+Tabs in a row never fight.
static ACTIVATION: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);
pub fn activate(h: isize) {
    use std::sync::atomic::Ordering::Relaxed;
    let gen = ACTIVATION.fetch_add(1, Relaxed) + 1;
    let front_at_start = root_owner(foreground());
    let was_iconic = unsafe { IsIconic(hwnd(h)).as_bool() };
    crate::util::debug_log(&format!("activate h={h} iconic={was_iconic} front_at_start={front_at_start}"));
    if fullscreen_game(h) || fullscreen(h).is_some() {
        // A full-screen game changing the display mode (2560x1600 desktop,
        // 2560x1440 game) is the shell's own business. Windows' taskbar and
        // Alt+Tab switch to it once and leave it alone; our retry loop
        // switching again every few hundred milliseconds fought the mode
        // change and left the game unreachable and the keyboard state
        // poisoned. One native switch, nothing else.
        crate::util::debug_log(&format!("activate native switch h={h}"));
        crate::util::earn_foreground();
        unsafe { SwitchToThisWindow(hwnd(h), true) };
        return;
    }
    if was_iconic {
        restore(h);
    }
    front(h);
    // A fullscreen game at another resolution takes a moment to come back: the
    // display mode changes, the window is restored, and the first SetForegroundWindow is
    // quietly dropped. That is true whether it was minimised or merely restored-but-not-
    // in-front by an earlier click — gating the retry on `was_iconic` meant one bar-icon
    // click could leave the game restored, unfocused and single-shot for every later
    // Alt+Tab. So always verify the target actually came to the front, and keep asking
    // for about two seconds until it is, the user picks something else, or a newer
    // activation supersedes this one. Ordinary windows are in front at the first check
    // and the thread ends there; nothing runs while idle.
    crate::util::thread("activate", move || {
        let began = Instant::now();
        for tries in 0..10u32 {
            std::thread::sleep(Duration::from_millis(100 + u64::from(tries) * 60));
            if ACTIVATION.load(Relaxed) != gen {
                return;
            }
            let front_now = foreground();
            let target_front = front_now != 0 && root_owner(front_now) == root_owner(h);
            crate::util::debug_log(&format!(
                "activate retry {tries} at={}ms h={h} front={front_now} target_front={target_front} iconic={} fullscreen={}",
                began.elapsed().as_millis(),
                unsafe { IsIconic(hwnd(h)).as_bool() },
                fullscreen(h).is_some() || fullscreen_when_restored(h)
            ));
            if !retry_forward(exists(h), target_front, root_owner(front_now), front_at_start, front_is_ours_or_desktop(), tries) {
                return;
            }
            unsafe {
                let w = hwnd(h);
                if IsIconic(w).as_bool() {
                    // Still minimised after the first ask: an administrator
                    // window refusing us, whatever the first call reported.
                    // Switching is the way Windows lets us bring it back.
                    restore(h);
                    crate::util::earn_foreground();
                    SwitchToThisWindow(w, true);
                } else {
                    let _ = BringWindowToTop(w);
                }
            }
            front(h);
        }
    });
}
/// Minimise a window (Win+D). Async, so a busy program cannot stall the shell.
pub fn minimise(h: isize) {
    unsafe {
        let _ = ShowWindowAsync(hwnd(h), SW_MINIMIZE);
    }
}
/// Give it the keyboard, whatever state it is in. Plain and native: the
/// AttachThreadInput/SetActiveWindow/SetFocus version merged our input
/// queue with the target's during display-mode changes and left Alt/Win
/// state poisoned for every key after. Never again.
pub fn front(h: isize) {
    crate::util::earn_foreground();
    unsafe {
        // Bring its open dialog, if there is one.
        let _ = SetForegroundWindow(GetLastActivePopup(hwnd(h)));
    }
}

/// Let whoever wants to come to the front, as far as this is ours to give.
pub fn let_forward() {
    unsafe {
        let _ = AllowSetForegroundWindow(ASFW_ANY);
    }
}

/// Where a window ends up when it is dropped somewhere.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Landing {
    pub monitor: isize,
    /// What will be seen of it, on the desktop.
    pub seen: Rect,
    /// Its real place, which includes the invisible edges that are there to be grabbed.
    place: Rect,
    maximized: bool,
}
fn from(r: RECT) -> Rect {
    rect(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32)
}
/// Where window `h` goes when it is dropped at that point of the desktop. A maximised one stays
/// maximised and a full-screen one full-screen, so on the screen they are on they go nowhere.
/// Others keep their size.
pub fn landing(h: isize, x: i32, y: i32) -> Option<Landing> {
    unsafe {
        let w = hwnd(h);
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        GetWindowPlacement(w, &mut p).ok()?;
        let info = |m: HMONITOR| {
            let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
            GetMonitorInfoW(m, &mut i).as_bool().then_some(i)
        };
        let dpi = |m: HMONITOR| {
            let (mut x, mut y) = (96, 96);
            let _ = GetDpiForMonitor(m, MDT_EFFECTIVE_DPI, &mut x, &mut y);
            x as f32
        };
        let (was, to) = (MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST), MonitorFromPoint(POINT { x, y }, MONITOR_DEFAULTTONEAREST));
        let (old, new) = (info(was)?, info(to)?);
        let hidden = IsIconic(w).as_bool();
        let maximized = IsZoomed(w).as_bool() || hidden && p.flags.contains(WPF_RESTORETOMAXIMIZED);
        if maximized && !hidden && was == to {
            return None;
        }
        let mut place = from(p.rcNormalPosition);
        let mut edges = [0.0; 4];
        if !hidden && !maximized {
            let mut r = RECT::default();
            GetWindowRect(w, &mut r).ok()?;
            place = from(r);
            if r == old.rcMonitor {
                let all = from(new.rcMonitor);
                return (was != to).then_some(Landing { monitor: id_of(to), seen: all, place: all, maximized });
            }
            let mut q = RECT::default();
            if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_ok() {
                edges = [q.left - r.left, q.top - r.top, r.right - q.right, r.bottom - q.bottom].map(|e| e.max(0) as f32);
            }
        }
        let k = dpi(to) / dpi(was);
        let [l, t, r, b] = edges;
        let seen = land(((place.w - l - r) * k, (place.h - t - b) * k), (x as f32, y as f32), from(new.rcWork));
        let place = rect(seen.x - l * k, seen.y - t * k, seen.w + (l + r) * k, seen.h + (t + b) * k);
        Some(Landing { monitor: id_of(to), seen: if maximized { from(new.rcWork) } else { seen }, place, maximized })
    }
}
/// Move it there. `false` when Windows does not allow it, because the program
/// runs as administrator. A program that hangs moves when it is back.
pub fn move_to(h: isize, l: &Landing) -> bool {
    unsafe {
        let (w, r) = (hwnd(h), l.place);
        if IsIconic(w).as_bool() || IsZoomed(w).as_bool() {
            let p = WINDOWPLACEMENT {
                length: size_of::<WINDOWPLACEMENT>() as u32,
                flags: WPF_ASYNCWINDOWPLACEMENT,
                showCmd: SW_SHOWNOACTIVATE.0 as u32,
                rcNormalPosition: RECT { left: r.x as i32, top: r.y as i32, right: r.right() as i32, bottom: r.bottom() as i32 },
                ..Default::default()
            };
            if SetWindowPlacement(w, &p).is_err() {
                return false;
            }
        }
        // On a screen with another scale it changes its size by itself, so it is told twice.
        for _ in 0..2 {
            if SetWindowPos(w, None, r.x as i32, r.y as i32, r.w as i32, r.h as i32, SWP_NOZORDER | SWP_NOACTIVATE | SWP_ASYNCWINDOWPOS).is_err() {
                return false;
            }
        }
        if l.maximized {
            let _ = ShowWindowAsync(w, SW_MAXIMIZE);
        }
        true
    }
}
fn id_of(m: HMONITOR) -> isize {
    m.0 as isize
}
pub fn minimize(h: isize) {
    unsafe {
        // A program that runs as administrator does not take this from us, but it does take the command of its own menu.
        if !ShowWindowAsync(hwnd(h), SW_MINIMIZE).as_bool() {
            let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_MINIMIZE as usize), LPARAM(0));
        }
    }
}
pub fn close(h: isize) {
    unsafe {
        let _ = PostMessageW(Some(hwnd(h)), WM_SYSCOMMAND, WPARAM(SC_CLOSE as usize), LPARAM(0));
    }
}
pub fn hung(h: isize) -> bool {
    unsafe { IsHungAppWindow(hwnd(h)).as_bool() }
}
/// The process that draws the desktop.
pub fn is_shell(pid: u32) -> bool {
    let mut p = 0;
    unsafe { GetWindowThreadProcessId(GetShellWindow(), Some(&mut p)) };
    pid == 0 || pid == p
}
/// End a program, but never the desktop.
pub fn end_task(pid: u32) -> bool {
    !is_shell(pid) && end(pid)
}
pub fn end(pid: u32) -> bool {
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_TERMINATE, false, pid) else { return false };
        let r = TerminateProcess(p, 1).is_ok();
        let _ = CloseHandle(p);
        r
    }
}
pub fn elevated(pid: u32) -> bool {
    use windows::Win32::Security::*;
    unsafe {
        let Ok(p) = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) else { return true };
        let mut t = HANDLE::default();
        let mut e = TOKEN_ELEVATION::default();
        let mut n = 0;
        let ok = OpenProcessToken(p, TOKEN_QUERY, &mut t).is_ok() && GetTokenInformation(t, TokenElevation, Some(&mut e as *mut _ as _), size_of::<TOKEN_ELEVATION>() as u32, &mut n).is_ok();
        let _ = CloseHandle(t);
        let _ = CloseHandle(p);
        !ok || e.TokenIsElevated != 0
    }
}

fn is_fullscreen_window(class: &str, style: WINDOW_STYLE, zoomed: bool, r: RECT, q: RECT) -> bool {
    if matches!(class, "Progman" | "WorkerW" | "Shell_TrayWnd" | "XamlExplorerHostIslandWindow" | "IslandWindow" | "Windows.UI.Core.CoreWindow" | "ForegroundStaging" | "MultitaskingViewFrame") {
        return false;
    }
    // Programs that draw their own title bar clear `WS_CAPTION`, or resize to `rcWork` without
    // `WS_MAXIMIZE`, and while the taskbar is hidden `rcWork` is the whole screen.
    // Being maximised alone says nothing: a browser that was maximised still is while it plays a video in full
    // screen, but it has taken its frame off.
    let resizable = style.contains(WS_THICKFRAME);
    let maximised = zoomed || style.contains(WS_MAXIMIZE);
    if maximised && (resizable || style.contains(WS_CAPTION)) || resizable && !style.contains(WS_POPUP) {
        return false;
    }
    r.left <= q.left && r.top <= q.top && r.right >= q.right && r.bottom >= q.bottom
}

/// The monitor a window covers completely, taskbar area included.
pub fn fullscreen(h: isize) -> Option<isize> {
    unsafe {
        let w = hwnd(h);
        if h == 0 || !IsWindowVisible(w).as_bool() || cloaked(w) {
            return None;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return None;
        }
        let ex = WINDOW_EX_STYLE(GetWindowLongW(w, GWL_EXSTYLE) as u32);
        if overlay_style(ex) {
            return None;
        }
        let mut r = RECT::default();
        GetWindowRect(w, &mut r).ok()?;
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONULL);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut i).as_bool() {
            return None;
        }
        let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
        is_fullscreen_window(&class(w), style, IsZoomed(w).as_bool(), r, i.rcMonitor).then_some(m.0 as isize)
    }
}
/// Does what is visible of a window reach into this part of a monitor (`left, top, right, bottom`)?
pub fn reaches(h: isize, monitor: isize, (l, t, r, b): (i32, i32, i32, i32)) -> bool {
    unsafe {
        let w = hwnd(h);
        // A maximised window hangs a little over the edges, into the next monitor.
        if IsZoomed(w).as_bool() && MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST).0 as isize != monitor {
            return false;
        }
        let mut q = RECT::default();
        // Without the invisible edges that are there to be grabbed.
        if DwmGetWindowAttribute(w, DWMWA_EXTENDED_FRAME_BOUNDS, &mut q as *mut _ as _, size_of::<RECT>() as u32).is_err() && GetWindowRect(w, &mut q).is_err() {
            return false;
        }
        q.left < r && q.right > l && q.top < b && q.bottom > t
    }
}
fn covers(r: RECT, screen: RECT) -> bool {
    r.left <= screen.left && r.top <= screen.top && r.right >= screen.right && r.bottom >= screen.bottom
}
/// Whether a window's restored place covers its whole monitor. A minimised
/// full-screen game reports its iconic position as its current rectangle, so
/// `fullscreen` cannot see it; its placement still remembers covering the
/// screen. Such windows must not be given a minimise/restore flight path:
/// the display-mode change is delicate enough without an animation target.
pub fn fullscreen_when_restored(h: isize) -> bool {
    unsafe {
        let w = hwnd(h);
        if h == 0 || !IsWindow(Some(w)).as_bool() {
            return false;
        }
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if GetWindowPlacement(w, &mut p).is_err() {
            return false;
        }
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if GetMonitorInfoW(m, &mut i).as_bool() && covers(p.rcNormalPosition, i.rcMonitor) {
            return true;
        }
        // A game at a smaller resolution than the desktop does not cover the
        // monitor on paper, but its window still has no frame: a popup with
        // neither caption nor sizing border is a full-screen surface, not an
        // ordinary window to fly to an icon.
        let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
        style.contains(WS_POPUP) && !style.contains(WS_CAPTION) && !style.contains(WS_THICKFRAME)
    }
}
/// A full-screen game window, running or minimised: frameless, and its
/// restored place spans (nearly) the whole monitor. A game at 2560x1440 on
/// a 2560x1600 screen counts; an ordinary frameless popup does not. While
/// one exists the shell must not offer its own Alt+Tab at all: switching
/// to and from an exclusive-full-screen game is native Windows work.
fn game_place(r: RECT, screen: RECT, style: WINDOW_STYLE, zoomed: bool) -> bool {
    let (w, h) = (r.right - r.left, r.bottom - r.top);
    let (sw, sh) = (screen.right - screen.left, screen.bottom - screen.top);
    if !(sw > 0 && sh > 0 && w * 100 >= sw * 95 && h * 100 >= sh * 80) {
        return false;
    }
    // Frameless is the usual full-screen surface. But engines differ: some
    // keep caption/thick-frame bits on a window that still spans the screen
    // and changes the display mode, and missing those left our own Alt+Tab
    // intercepting the return. A screen-spanning restored place that is not
    // a maximised ordinary window counts either way; a maximised app's
    // restored place is its smaller pre-maximise rectangle, so it does not
    // trip this.
    let frameless = style.contains(WS_POPUP) && !style.contains(WS_CAPTION) && !style.contains(WS_THICKFRAME);
    frameless || !zoomed
}
pub fn fullscreen_game(h: isize) -> bool {
    unsafe {
        let w = hwnd(h);
        if h == 0 || !IsWindow(Some(w)).as_bool() || !(IsWindowVisible(w).as_bool() || IsIconic(w).as_bool()) {
            return false;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(w, Some(&mut pid));
        if pid == GetCurrentProcessId() {
            return false;
        }
        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
        if GetWindowPlacement(w, &mut p).is_err() {
            return false;
        }
        let m = MonitorFromWindow(w, MONITOR_DEFAULTTONEAREST);
        let mut i = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        if !GetMonitorInfoW(m, &mut i).as_bool() {
            return false;
        }
        let style = WINDOW_STYLE(GetWindowLongW(w, GWL_STYLE) as u32);
        game_place(p.rcNormalPosition, i.rcMonitor, style, IsZoomed(w).as_bool() || p.flags.contains(WPF_RESTORETOMAXIMIZED))
    }
}
pub fn any_fullscreen_game(hs: &[isize]) -> bool {
    hs.iter().any(|h| fullscreen_game(*h))
}
/// Which window makes a full-screen game "present", for the debug log:
/// a maximised ordinary app tripping this would silently disable our
/// Alt+Tab and overlay raising, so the culprit must be nameable.
pub fn fullscreen_game_window(hs: &[isize]) -> Option<isize> {
    hs.iter().copied().find(|h| fullscreen_game(*h))
}
/// Windows itself says a full-screen game is running.
pub fn game_running() -> bool {
    unsafe { SHQueryUserNotificationState().is_ok_and(|s| s == QUNS_RUNNING_D3D_FULL_SCREEN) }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Change {
    /// Something appeared, disappeared, moved between desktops or was minimised.
    List,
    /// The window in front moved or changed size; only with `FOLLOW`.
    Moved,
    /// A taskbar window of Explorer was shown.
    Taskbar,
}

/// Report `Change::Moved` as well.
pub static FOLLOW: AtomicBool = AtomicBool::new(false);
/// While a window is dragged it moves with every step of the mouse; this often is enough.
const MOVES: Duration = Duration::from_millis(50);

thread_local! {
    static POST: RefCell<Option<Post<Change>>> = const { RefCell::new(None) };
    static FOLLOWED: Cell<Option<HWINEVENTHOOK>> = const { Cell::new(None) };
    static MOVED: Cell<Option<Instant>> = const { Cell::new(None) };
    static SHOWN: Cell<Option<Instant>> = const { Cell::new(None) };
}

/// Watch for what the shell hook does not report. Runs on its own thread; costs nothing while nothing happens.
pub fn watch(post: Post<Change>) {
    unsafe extern "system" fn hook(_: HWINEVENTHOOK, ev: u32, h: HWND, obj: i32, child: i32, _: u32, _: u32) {
        if obj != OBJID_WINDOW.0 || child != 0 || h.is_invalid() {
            return;
        }
        let what = match ev {
            EVENT_SYSTEM_FOREGROUND => return follow(h),
            EVENT_SYSTEM_MOVESIZEEND if !FOLLOW.load(Relaxed) => return,
            EVENT_SYSTEM_MOVESIZEEND => Change::Moved,
            EVENT_OBJECT_LOCATIONCHANGE => {
                let now = Instant::now();
                if unsafe { GetAncestor(h, GA_ROOT) } != h || MOVED.get().is_some_and(|t| now - t < MOVES) {
                    return;
                }
                MOVED.set(Some(now));
                Change::Moved
            }
            EVENT_OBJECT_SHOW => {
                if !matches!(class(h).as_str(), "Shell_TrayWnd" | "Shell_SecondaryTrayWnd") {
                    return;
                }
                // Explorer may show it as often as we hide it. Whoever hears of it looks again a little later.
                let now = Instant::now();
                if SHOWN.get().is_some_and(|t| now - t < MOVES) {
                    return;
                }
                SHOWN.set(Some(now));
                Change::Taskbar
            }
            _ => Change::List,
        };
        POST.with_borrow(|p| {
            if let Some(p) = p {
                p(what)
            }
        });
    }
    /// Places are reported for everything that moves, the pointer included, so listen to one thread only.
    fn follow(h: HWND) {
        unsafe {
            if let Some(old) = FOLLOWED.take() {
                let _ = UnhookWinEvent(old);
            }
            if FOLLOW.load(Relaxed) {
                let thread = GetWindowThreadProcessId(h, None);
                if thread != 0 {
                    let e = EVENT_OBJECT_LOCATIONCHANGE;
                    FOLLOWED.set(Some(SetWinEventHook(e, e, None, Some(hook), 0, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS)));
                }
            }
        }
    }
    crate::util::thread("windows", move || unsafe {
        POST.set(Some(post));
        for (a, b) in [
            (EVENT_OBJECT_CLOAKED, EVENT_OBJECT_UNCLOAKED),
            (EVENT_SYSTEM_MINIMIZESTART, EVENT_SYSTEM_MINIMIZEEND),
            (EVENT_SYSTEM_MOVESIZEEND, EVENT_SYSTEM_MOVESIZEEND),
            (EVENT_SYSTEM_FOREGROUND, EVENT_SYSTEM_FOREGROUND),
            (EVENT_OBJECT_SHOW, EVENT_OBJECT_SHOW),
        ] {
            SetWinEventHook(a, b, None, Some(hook), 0, 0, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS);
        }
        follow(GetForegroundWindow());
        let mut m = MSG::default();
        while GetMessageW(&mut m, None, 0, 0).as_bool() {
            DispatchMessageW(&m);
        }
    });
}

/// A readable name for a program without one: its file description, else the file name.
pub fn describe(exe: &str) -> String {
    use windows::Win32::Storage::FileSystem::*;
    let read = || unsafe {
        let p = HSTRING::from(exe);
        let n = GetFileVersionInfoSizeW(&p, None);
        if n == 0 {
            return None;
        }
        let mut b = vec![0u8; n as usize];
        GetFileVersionInfoW(&p, None, n, b.as_mut_ptr() as _).ok()?;
        let (mut q, mut len) = (std::ptr::null_mut(), 0u32);
        if !VerQueryValueW(b.as_ptr() as _, w!(r"\VarFileInfo\Translation"), &mut q, &mut len).as_bool() || len < 4 {
            return None;
        }
        let t = std::slice::from_raw_parts(q as *const u16, 2);
        let key = HSTRING::from(format!(r"\StringFileInfo\{:04x}{:04x}\FileDescription", t[0], t[1]));
        if !VerQueryValueW(b.as_ptr() as _, &key, &mut q, &mut len).as_bool() || len < 2 {
            return None;
        }
        let s = text(std::slice::from_raw_parts(q as *const u16, len as usize));
        (!s.trim().is_empty()).then(|| s.trim().to_string())
    };
    read().unwrap_or_else(|| file_stem(exe))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forward_retries_only_while_nothing_else_was_chosen() {
        // Front is still the app the user Alt+Tabbed from: the request was dropped, keep asking.
        assert!(retry_forward(true, false, 20, 20, false, 0));
        assert!(retry_forward(true, false, 0, 20, true, 0), "desktop/ours in front");
        assert!(!retry_forward(true, true, 30, 20, false, 0), "already in front");
        assert!(!retry_forward(true, false, 40, 20, false, 0), "the user went somewhere else");
        assert!(!retry_forward(false, false, 20, 20, false, 0), "gone");
        assert!(!retry_forward(true, false, 20, 20, false, 10), "bounded");
        // Bar-icon click: front at start is our own bar, the game was restored
        // but not brought forward, so the bar/desktop is still in front.
        assert!(retry_forward(true, false, 0, 99, true, 3), "restored game, bar still in front");
    }
    #[test]
    fn restored_place_covering_the_screen_is_full_screen() {
        let screen = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
        assert!(covers(screen, screen));
        assert!(covers(RECT { left: -8, top: -8, right: 2568, bottom: 1608 }, screen));
        assert!(!covers(RECT { left: 0, top: 0, right: 1920, bottom: 1080 }, screen), "a smaller game resolution restored");
        assert!(!covers(RECT { left: 100, top: 100, right: 1200, bottom: 900 }, screen));
    }
    #[test]
    fn borderless_maximised_windows_are_not_full_screen() {
        let screen = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
        let over = RECT { left: -7, top: -7, right: 2567, bottom: 1607 };
        assert!(is_fullscreen_window("Chrome_WidgetWin_1", WS_POPUP, false, screen, screen));
        assert!(is_fullscreen_window("UnityWndClass", WINDOW_STYLE(0), false, screen, screen));
        assert!(is_fullscreen_window("Chrome_WidgetWin_1", WS_MAXIMIZE | WS_SYSMENU, true, screen, screen), "a video in a browser that was maximised");
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE, true, over, screen));
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_POPUP | WS_THICKFRAME | WS_MAXIMIZE, true, screen, screen));
        assert!(!is_fullscreen_window("Chrome_WidgetWin_1", WS_THICKFRAME, false, screen, screen));
        assert!(!is_fullscreen_window("IslandWindow", WS_POPUP, false, screen, screen));
        assert!(!is_fullscreen_window("Windows.UI.Core.CoreWindow", WS_POPUP, false, screen, screen));
    }
    #[test]
    fn game_place_is_a_frameless_screen_sized_window() {
        let screen = RECT { left: 0, top: 0, right: 2560, bottom: 1600 };
        // Rocket League: 2560x1440 on a 2560x1600 desktop.
        assert!(game_place(RECT { left: 0, top: 80, right: 2560, bottom: 1520 }, screen, WS_POPUP, false));
        assert!(game_place(screen, screen, WS_POPUP, false));
        assert!(game_place(RECT { left: 0, top: 80, right: 2560, bottom: 1520 }, screen, WS_CAPTION | WS_THICKFRAME, false), "engine keeping frame bits");
        assert!(!game_place(RECT { left: 0, top: 0, right: 1280, bottom: 800 }, screen, WS_POPUP, false), "ordinary popup");
        assert!(!game_place(screen, screen, WS_POPUP | WS_CAPTION, true), "maximised framed");
        assert!(!game_place(screen, screen, WS_POPUP | WS_THICKFRAME, true), "maximised resizable");
        assert!(!game_place(screen, screen, WS_CAPTION | WS_THICKFRAME | WS_MAXIMIZE, true), "maximised app");
    }
    #[test]
    fn click_through_and_overlay_styles() {
        assert!(click_through(WS_EX_TRANSPARENT | WS_EX_LAYERED));
        assert!(click_through(WS_EX_TRANSPARENT | WS_EX_LAYERED | WS_EX_TOPMOST));
        assert!(!click_through(WS_EX_TRANSPARENT));
        assert!(!click_through(WS_EX_LAYERED));
        assert!(!click_through(WINDOW_EX_STYLE(0)));
        assert!(overlay_style(WS_EX_TRANSPARENT | WS_EX_LAYERED));
        assert!(overlay_style(WS_EX_NOACTIVATE));
        assert!(!overlay_style(WS_EX_TOOLWINDOW));
        assert!(!overlay_style(WS_EX_TOPMOST));
    }
}
