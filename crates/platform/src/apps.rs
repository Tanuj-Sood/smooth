//! Installed apps, their icons, and what is pinned to the Windows taskbar.
use crate::image::{self, Pixels};
use crate::util::{reg_bytes, reg_keys, reg_text, reg_u32, take};
use crate::Post;
use smooth_core::removal::{self, Entries, Entry, Remove};
use smooth_core::tasks::Shortcut;
use std::path::{Path, PathBuf};
use windows::core::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::DeleteObject;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::Storage::FileSystem::{FindCloseChangeNotification, FindFirstChangeNotificationW, FindNextChangeNotification, FILE_NOTIFY_CHANGE_DIR_NAME, FILE_NOTIFY_CHANGE_FILE_NAME};
use windows::Win32::Storage::Packaging::Appx::{GetStagedPackageOrigin, PackageOrigin, PackageOrigin_Inbox};
use windows::Win32::System::Com::*;
use windows::Win32::System::Registry::{RegCloseKey, RegNotifyChangeKeyValue, RegOpenKeyExW, HKEY, HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE, KEY_NOTIFY, KEY_READ, REG_NOTIFY_CHANGE_NAME};
use windows::Win32::System::Threading::{CreateEventW, WaitForMultipleObjects, INFINITE};
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::{AllowSetForegroundWindow, CreatePopupMenu, DestroyIcon, DestroyMenu, GetCursorPos, GetDesktopWindow, GetMenuDefaultItem, GetMenuItemCount, HICON};

#[derive(Clone, Debug, Default, PartialEq)]
pub struct App {
    /// The name Windows knows it by, valid under `shell:AppsFolder`; a `steam:` link for games.
    pub id: String,
    pub name: String,
    /// The program behind the shortcut, if there is one.
    pub target: String,
    /// The folder of a package or a game.
    pub place: String,
    pub remove: Remove,
}

fn prop(i: &IShellItem2, k: &PROPERTYKEY) -> String {
    unsafe { i.GetString(k).map(take).unwrap_or_default() }
}

/// Known to Windows by these names, but not to the bindings.
const fn package(pid: u32) -> PROPERTYKEY {
    PROPERTYKEY { fmtid: GUID::from_u128(0x9F4C2855_9F79_4B39_A8D0_E1D42DE1D5F3), pid }
}
const PACKAGE_PLACE: PROPERTYKEY = package(15);
const PACKAGE_NAME: PROPERTYKEY = package(21);

/// Shortcuts that hand something to a common program, such as a prepared command prompt, must
/// not claim every window of that program. The flag says whether the shortcut has arguments.
fn own_targets(v: Vec<(App, bool)>) -> Vec<App> {
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_lowercase();
    let plain: std::collections::HashSet<String> = v.iter().filter(|a| !a.1).map(|a| a.0.target.to_lowercase()).collect();
    v.into_iter()
        .map(|(mut a, args)| {
            let t = a.target.to_lowercase();
            if args && (t.starts_with(&windows) || plain.contains(&t)) {
                a.target.clear();
            }
            a
        })
        .collect()
}

/// Everything in the Start menu's app list.
pub fn installed() -> Vec<App> {
    let read = || -> Result<Vec<(App, bool)>> {
        unsafe {
            let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
            let list: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
            let mut out = vec![];
            loop {
                let mut one = [None];
                let mut n = 0;
                if list.Next(&mut one, Some(&mut n)).is_err() || n == 0 {
                    break;
                }
                let Some(i) = one[0].take() else { break };
                let Ok(id) = i.GetDisplayName(SIGDN_PARENTRELATIVEPARSING) else { continue };
                let Ok(name) = i.GetDisplayName(SIGDN_NORMALDISPLAY) else { continue };
                let i = i.cast::<IShellItem2>().ok();
                let get = |k| i.as_ref().map(|i| prop(i, k)).unwrap_or_default();
                let mut a = App { id: take(id), name: take(name), target: get(&PKEY_Link_TargetParsingPath), ..Default::default() };
                if a.id.contains('!') {
                    a.place = get(&PACKAGE_PLACE);
                    a.remove = removable(get(&PACKAGE_NAME));
                }
                out.push((a, !get(&PKEY_Link_Arguments).is_empty()));
            }
            Ok(out)
        }
    };
    let mut v = own_targets(read().unwrap_or_default());
    // Manuals and web links next to programs only get in the way.
    v.retain(|a| {
        let t = a.target.to_lowercase();
        !(t.starts_with("http") || a.id.starts_with("http") || [".url", ".chm", ".txt", ".pdf", ".html", ".htm", ".rtf"].iter().any(|e| t.ends_with(e)))
    });
    let entries = Entries::new(entries());
    let windows = std::env::var("SystemRoot").unwrap_or_default().to_lowercase() + "\\";
    for a in v.iter_mut().filter(|a| !a.id.contains('!')) {
        // What only starts a part of Windows can still have been installed.
        let own = a.target.get(1..3) == Some(":\\") && !a.target.to_lowercase().starts_with(&windows);
        a.remove = match (a.id.strip_prefix(STEAM), entries.find(&a.name, if own { &a.target } else { "" })) {
            (Some(n), _) => Remove::Steam(n.into()),
            (_, Some(e)) => Remove::Entry(e.clone()),
            _ if own => Remove::List,
            _ => Remove::No,
        };
    }
    v
}
fn removable(full: String) -> Remove {
    // Windows says no to these, although they come from the Store.
    let needed = ["Microsoft.SecHealthUI_", "Microsoft.DesktopAppInstaller_"].iter().any(|n| full.starts_with(n));
    let mut from = PackageOrigin::default();
    let known = !full.is_empty() && unsafe { GetStagedPackageOrigin(&HSTRING::from(&full), &mut from) }.is_ok();
    if known && !needed && from != PackageOrigin_Inbox {
        Remove::Package(full)
    } else {
        Remove::No
    }
}

const LISTS: [(HKEY, &str); 3] = [
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_LOCAL_MACHINE, r"SOFTWARE\WOW6432Node\Microsoft\Windows\CurrentVersion\Uninstall"),
    (HKEY_CURRENT_USER, r"SOFTWARE\Microsoft\Windows\CurrentVersion\Uninstall"),
];
/// What "Installed apps" in the settings of Windows lists, except packages.
fn entries() -> Vec<Entry> {
    let mut out = vec![];
    for (n, (root, list)) in LISTS.into_iter().enumerate() {
        for k in reg_keys(root, list) {
            let at = format!("{list}\\{k}");
            let text = |v| reg_text(root, &at, v).unwrap_or_default();
            let on = |v| reg_u32(root, &at, v) == Some(1);
            let name = text("DisplayName");
            if name.is_empty() || on("SystemComponent") || on("NoRemove") || !text("ParentKeyName").is_empty() {
                continue;
            }
            let mut command = removal::msi(&text("UninstallString"));
            if command.is_empty() && on("WindowsInstaller") {
                command = format!("MsiExec.exe /X{k}");
            }
            if !command.is_empty() {
                out.push(Entry { key: format!("{n}{k}"), name, place: text("InstallLocation"), icon: text("DisplayIcon"), command });
            }
        }
    }
    out
}
/// Whether an entry is still in the list.
pub fn listed(e: &Entry) -> bool {
    let list = e.key.get(..1).and_then(|n| LISTS.get(n.parse::<usize>().ok()?));
    list.is_some_and(|(root, list)| reg_text(*root, &format!("{list}\\{}", &e.key[1..]), "DisplayName").is_some())
}

/// Start whatever removes an app. `Ok(false)`: somebody has thought better of it.
/// A package is gone when this returns; everything else asks its own questions and takes its time.
pub fn uninstall(r: &Remove) -> std::result::Result<bool, String> {
    let (program, args) = match r {
        Remove::No | Remove::List => return Ok(false),
        Remove::Package(full) => {
            use windows::Management::Deployment::PackageManager;
            let gone = PackageManager::new().and_then(|m| m.RemovePackageAsync(&HSTRING::from(full))).and_then(|o| o.join());
            let error = gone.and_then(|d| Ok((d.ExtendedErrorCode()?, d.ErrorText()?))).map_err(|e| e.message())?;
            return if error.0.is_ok() { Ok(true) } else { Err(Error::from(error.0).message()) };
        }
        Remove::Steam(n) => (format!("steam://uninstall/{n}"), String::new()),
        Remove::Entry(e) => removal::split(&e.command, |p| Path::new(p).is_file()),
    };
    if crate::util::run(&program, &args, false) {
        return Ok(true);
    }
    let e = Error::from_thread();
    if e.code() == ERROR_CANCELLED.to_hresult() {
        Ok(false)
    } else {
        Err(e.message())
    }
}

const STEAM: &str = "steam://rungameid/";
fn steam_libs() -> Vec<PathBuf> {
    use smooth_core::feeds::vdf;
    let Some(root) = reg_text(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath") else { return vec![] };
    let mut libs = vec![PathBuf::from(&root)];
    if let Ok(t) = std::fs::read_to_string(PathBuf::from(&root).join("steamapps/libraryfolders.vdf")) {
        libs.extend(vdf(&t, "path").into_iter().map(|p| PathBuf::from(p.replace("\\\\", "\\"))));
    }
    let mut seen = std::collections::HashSet::new();
    libs.retain(|p| seen.insert(p.to_string_lossy().replace('/', "\\").trim_end_matches('\\').to_lowercase()));
    libs
}
/// Installed Steam games.
pub fn steam() -> Vec<App> {
    use smooth_core::feeds::vdf;
    let mut out: Vec<App> = vec![];
    for l in steam_libs() {
        for f in std::fs::read_dir(l.join("steamapps")).into_iter().flatten().flatten() {
            let n = f.file_name().to_string_lossy().into_owned();
            if !(n.starts_with("appmanifest_") && n.ends_with(".acf")) {
                continue;
            }
            let Ok(t) = std::fs::read_to_string(f.path()) else { continue };
            if let (Some(id), Some(name)) = (vdf(&t, "appid").first(), vdf(&t, "name").first()) {
                let place = vdf(&t, "installdir").first().map(|d| l.join("steamapps/common").join(d).to_string_lossy().replace('/', "\\")).unwrap_or_default();
                let remove = Remove::Steam(id.to_string());
                let id = format!("{STEAM}{id}");
                if !name.starts_with("Steamworks") && !out.iter().any(|a| a.id == id) {
                    out.push(App { id, name: name.to_string(), place, remove, ..Default::default() });
                }
            }
        }
    }
    out
}

fn item(id: &str) -> Result<IShellItem> {
    unsafe {
        let direct = id.contains(":\\") || id.starts_with("\\\\") || id.starts_with("::");
        let p = if direct { id.to_string() } else { format!("shell:AppsFolder\\{id}") };
        SHCreateItemFromParsingName(&HSTRING::from(p), None)
    }
}

/// The icon of an app id or of any file. `px` is the wanted size in pixels.
pub fn icon(id: &str, px: i32) -> Option<Pixels> {
    if let Some(app) = id.strip_prefix(STEAM) {
        return steam_icon(app, px);
    }
    unsafe {
        let it = item(id).ok()?;
        if let Some(p) = drawn(&it, px) {
            return Some(image::trim(p));
        }
        let f: IShellItemImageFactory = it.cast().ok()?;
        let b = f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_ICONONLY).ok()?;
        let p = image::from_hbitmap(b);
        let _ = DeleteObject(b.into());
        p.map(image::trim)
    }
}
/// The icon straight from the file it is in. The usual way leaves every icon it has touched in a
/// list of the shell's, at 256×256 and for as long as the process lives: 48 MB for all apps here.
fn drawn(it: &IShellItem, px: i32) -> Option<Pixels> {
    unsafe {
        let x: IExtractIconW = it.BindToHandler(None, &BHID_SFUIObject).ok()?;
        let (mut path, mut index, mut flags) = ([0u16; 1024], 0, 0);
        x.GetIconLocation(GIL_FORSHELL, &mut path, &mut index, &mut flags).ok()?;
        let mut h = HICON::default();
        if flags & GIL_NOTFILENAME == 0 {
            SHDefExtractIconW(PCWSTR(path.as_ptr()), index, 0, Some(&mut h), None, px as u32).ok().ok()?;
        } else {
            x.Extract(PCWSTR(path.as_ptr()), index as u32, Some(&mut h), None, px as u32).ok()?;
        }
        let p = image::from_hicon(h);
        let _ = DestroyIcon(h);
        p
    }
}
/// A small preview of a file: the picture itself, a page, a video frame, or else its icon.
pub fn preview(path: &str, px: i32) -> Option<Pixels> {
    unsafe {
        let f: IShellItemImageFactory = item(path).ok()?.cast().ok()?;
        let b = f.GetImage(SIZE { cx: px, cy: px }, SIIGBF_RESIZETOFIT).ok()?;
        let p = image::from_hbitmap(b);
        let _ = DeleteObject(b.into());
        p
    }
}
/// Open a picture where it can be drawn on: in the Snipping Tool, or in whatever edits pictures here.
pub fn draw_on(path: &str) -> bool {
    unsafe {
        let snip = || -> Result<u32> {
            let m: IApplicationActivationManager = CoCreateInstance(&ApplicationActivationManager, None, CLSCTX_ALL)?;
            let one: IShellItemArray = SHCreateShellItemArrayFromShellItem(&item(path)?)?;
            m.ActivateForFile(w!("Microsoft.ScreenSketch_8wekyb3d8bbwe!App"), &one, w!("open"))
        };
        snip().is_ok() || crate::util::edit(path)
    }
}
/// What a program that sends notifications calls itself; empty if nobody knows.
pub fn sender_name(id: &str) -> String {
    let key = format!(r"Software\Classes\AppUserModelId\{id}");
    let own = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| reg_text(root, &key, "DisplayName"));
    own.filter(|n| !n.is_empty() && !n.starts_with("ms-resource:") && !n.starts_with('@')).or_else(|| unsafe { item(id).ok()?.GetDisplayName(SIGDN_NORMALDISPLAY).ok().map(take) }).unwrap_or_default()
}
/// The picture a program registered for its notifications, when it is no app Windows knows.
pub fn sender_icon(id: &str) -> Option<Pixels> {
    let key = format!(r"Software\Classes\AppUserModelId\{id}");
    let path = [HKEY_CURRENT_USER, HKEY_LOCAL_MACHINE].into_iter().find_map(|root| reg_text(root, &key, "IconUri"))?;
    image::load(&path, 128).ok()
}
fn steam_icon(app: &str, px: i32) -> Option<Pixels> {
    let root = PathBuf::from(reg_text(HKEY_CURRENT_USER, r"Software\Valve\Steam", "SteamPath")?);
    let dir = root.join("appcache/librarycache").join(app);
    // Newer Steam keeps the square icon under a hashed name.
    let hashed = std::fs::read_dir(&dir).into_iter().flatten().flatten().map(|f| f.path()).find(|p| p.extension().is_some_and(|e| e == "jpg") && p.file_stem().is_some_and(|s| s.len() == 40));
    let old = root.join(format!("appcache/librarycache/{app}_icon.jpg"));
    let file = hashed.or(old.exists().then_some(old));
    match file {
        Some(f) => image::load(&f.to_string_lossy(), px as u32).ok(),
        None => icon(&root.join("steam.exe").to_string_lossy().replace('/', "\\"), px),
    }
}

pub fn launch(id: &str, admin: bool) -> bool {
    // One launch sequence per app at a time. Every click spawns a thread,
    // and a packaged launch can walk its doors for half a minute; parallel
    // sequences for the same single-instance app interleave their signals
    // and verification polls, and each new spawn can kill the surfacing
    // the previous one started. Extra clicks while one is in flight are
    // the same request, so they are dropped, not queued.
    use std::sync::{Mutex, OnceLock};
    static IN_FLIGHT: OnceLock<Mutex<std::collections::HashSet<String>>> = OnceLock::new();
    let in_flight = IN_FLIGHT.get_or_init(|| Mutex::new(std::collections::HashSet::new()));
    {
        let mut set = in_flight.lock().unwrap_or_else(|e| e.into_inner());
        if !set.insert(id.to_owned()) {
            crate::util::debug_log(&format!("launch debounced id={id} already in progress"));
            return true;
        }
    }
    let ok = launch_inner(id, admin);
    in_flight.lock().unwrap_or_else(|e| e.into_inner()).remove(id);
    crate::util::debug_log(&format!("launch id={id} admin={admin} ok={ok}"));
    ok
}
/// The shortcut file that stands for this id, if one is pinned or in the
/// Start menu. Launching the `.lnk` itself is what Explorer does, and it
/// matters: Squirrel/Electron-style apps pin a stub (`Update.exe
/// --processStart App.exe`) whose arguments and working directory are the
/// whole launch. Starting the app by name through `shell:AppsFolder`
/// instead runs the stub bare — the icon hops, the process exits or
/// forwards to a hidden instance, and nothing opens.
fn shortcut_file(id: &str) -> Option<String> {
    let mut dirs: Vec<PathBuf> = vec![];
    if let Some(appdata) = std::env::var_os("APPDATA") {
        let base = PathBuf::from(appdata);
        dirs.push(base.join(r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar"));
        dirs.push(base.join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    if let Some(profile) = std::env::var_os("USERPROFILE") {
        dirs.push(PathBuf::from(profile).join("Desktop"));
    }
    if let Some(programdata) = std::env::var_os("ProgramData") {
        dirs.push(PathBuf::from(programdata).join(r"Microsoft\Windows\Start Menu\Programs"));
    }
    let mut stack = dirs;
    while let Some(dir) = stack.pop() {
        for entry in std::fs::read_dir(&dir).into_iter().flatten().flatten() {
            let path = entry.path();
            if path.is_dir() {
                stack.push(path);
                continue;
            }
            if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
                continue;
            }
            let file = path.to_string_lossy().into_owned();
            let Ok(item) = (unsafe { SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(&file), None) }) else { continue };
            let aumid = prop(&item, &PKEY_AppUserModel_ID);
            let target = prop(&item, &PKEY_Link_TargetParsingPath);
            // Search results name a desktop app by its AppsFolder id, which
            // can be the shortcut's own relative path; pins name it by app
            // id or target. Match all three spellings of the same app.
            let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
            let id_stem = id.rsplit(['\\', '/']).next().unwrap_or(id).trim_end_matches(".lnk");
            // A packaged pin often has no .lnk at all; when one exists its
            // stem is the display name ("Muse"), which appears inside the
            // package name ("Facebook.Muse_..."). Match that too.
            let packaged_stem = id.contains('!') && !stem.is_empty() && id.to_lowercase().contains(&stem.to_lowercase());
            if aumid.eq_ignore_ascii_case(id) || target.eq_ignore_ascii_case(id) || stem.eq_ignore_ascii_case(id_stem) || packaged_stem {
                crate::util::debug_log(&format!("launch shortcut file={file} target={target} args={}", prop(&item, &PKEY_Link_Arguments)));
                return Some(file);
            }
        }
    }
    None
}
fn launch_inner(id: &str, admin: bool) -> bool {
    if id.starts_with("steam:") {
        return crate::util::open(id);
    }
    // Explorer launches the pinned shortcut itself; so do we, whenever one
    // stands for this id — packaged apps included: their pin is a shortcut
    // carrying the app id, and launching it is the signal a tray-hidden
    // single instance answers. That preserves target, arguments and
    // working directory exactly, for stub launchers and profile shortcuts
    // alike. A packaged launch is only believed once a window shows.
    // A tray-hidden single instance may already own a real but hidden
    // window. Surfacing it directly beats every launch signal.
    if id.contains('!') {
        let hidden = crate::wins::all_windows_for_aumid(id);
        for (_, desc) in &hidden {
            crate::util::debug_log(&format!("launch existing window {desc}"));
        }
        if let Some((h, _)) = hidden.first() {
            let h = *h;
            if attempt(id, "surface", || {
                crate::wins::surface(h);
                true
            }) {
                return true;
            }
        }
    }
    // A desktop shortcut double-clicked in Explorer surfaces some packaged
    // apps that refuse every Smooth-invoked door (their process dies
    // windowless unless Explorer is the invoker). Replicate that: hand the
    // desktop `.lnk` to a detached explorer.exe, as a double-click does.
    if id.contains('!') && !admin {
        if attempt(id, "desktop-lnk", || launch_desktop_lnk(id)) {
            return true;
        }
        // Stop here. Hammering every remaining door (verb, activation,
        // protocol, direct exe) can poison a single-instance packaged
        // app so even a desktop double-click stops surfacing it. One
        // Explorer-invoked attempt leaves the desktop shortcut — the
        // user's guaranteed way in — working.
        crate::util::debug_log(&format!("launch stopped-to-protect-desktop-launch id={id}"));
        return false;
    }
    if let Some(file) = shortcut_file(id) {
        if attempt(id, "shortcut", || crate::util::run(&file, "", admin)) {
            return true;
        }
    }
    // No shortcut file stands for a packaged pin (the pin lives only in
    // the taskbar registry), so make the shortcut Explorer would have:
    // a `.lnk` carrying the app id in its System.AppUserModel.ID property.
    // The shell activates the package from that property instead of
    // running the target bare — the closest thing to a pin click.
    // The shell item's own default verb, the door a double-click in the
    // AppsFolder view uses.
    if id.contains('!') && !admin && attempt(id, "verb", || invoke_default_verb(id)) {
        return true;
    }
    if id.contains('!') && !admin && attempt(id, "lnk-aumid", || launch_lnk_aumid(id, false)) {
        return true;
    }
    if id.contains('!') && !admin && attempt(id, "lnk-explorer", || launch_lnk_aumid(id, true)) {
        return true;
    }
    let direct = id.contains(":\\");
    if admin && !direct {
        // Only a real program can be started as administrator.
        let (target, args) = item(id).ok().and_then(|i| i.cast::<IShellItem2>().ok()).map(|i| (prop(&i, &PKEY_Link_TargetParsingPath), prop(&i, &PKEY_Link_Arguments))).unwrap_or_default();
        if !target.is_empty() {
            return crate::util::run(&target, &args, true);
        }
        return crate::util::run(&format!("shell:AppsFolder\\{id}"), "", true);
    }
    if direct {
        return crate::util::run(id, "", admin);
    }
    // A packaged app is started by its name through the activation manager,
    // the same door the Start menu uses; `shell:AppsFolder` alone leaves
    // some of them (and single-instance apps hidden to the tray, which a
    // fresh start is meant to signal back into view) unopened.
    if id.contains('!') && attempt(id, "activate", || activate_packaged(id)) {
        return true;
    }
    if id.contains('!') && attempt(id, "activate-flags", || activate_packaged_flags(id)) {
        return true;
    }
    if id.contains('!') && attempt(id, "protocol", || activate_protocol(id)) {
        return true;
    }
    if id.contains('!') && attempt(id, "protocol-bare", || activate_protocol_bare(id)) {
        return true;
    }
    if id.contains('!') && attempt(id, "direct-exe", || launch_direct_exe(id)) {
        return true;
    }
    if attempt(id, "appsfolder", || crate::util::run(&format!("shell:AppsFolder\\{id}"), "", admin)) {
        return true;
    }
    // The name did not start anything visible: try the program behind it,
    // then the name itself, before giving up silently.
    let target = item(id).ok().and_then(|i| i.cast::<IShellItem2>().ok()).map(|i| prop(&i, &PKEY_Link_TargetParsingPath)).unwrap_or_default();
    if !target.is_empty() && attempt(id, "target", || crate::util::run(&target, "", admin)) {
        return true;
    }
    attempt(id, "open", || crate::util::open(id))
}
/// One launch attempt. For a packaged app, success from the call is not
/// enough — activation can return ok while a tray-hidden single instance
/// shows nothing — so wait briefly for a visible window of that app id
/// before believing it, and let the caller fall through to the next door.
/// Desktop apps keep the old trust-the-call behaviour: their window may
/// legitimately carry no app id to check against.
fn attempt(id: &str, how: &str, go: impl FnOnce() -> bool) -> bool {
    // Any process may take the foreground after this grant; without it a
    // freshly started app can be refused and hide itself.
    unsafe {
        let _ = AllowSetForegroundWindow(u32::MAX);
    }
    let called = go();
    if !id.contains('!') {
        crate::util::debug_log(&format!("launch attempt {how} id={id} called={called}"));
        return called;
    }
    let mut window = None;
    if called {
        for _ in 0..10 {
            window = crate::wins::window_for_aumid(id);
            if window.is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(250));
        }
    }
    crate::util::debug_log(&format!("launch attempt {how} id={id} called={called} window={window:?}"));
    if called && window.is_none() {
        crate::util::debug_log(&format!("launch visible windows {:?}", crate::wins::visible_aumids()));
    }
    called && window.is_some()
}
/// Find (or create) this packaged app's desktop shortcut, give it the
/// package executable's icon, and hand it to a detached explorer.exe —
/// the closest replication of a desktop double-click, whose invoker is
/// Explorer itself rather than Smooth.
fn launch_desktop_lnk(id: &str) -> bool {
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    let Some(profile) = std::env::var_os("USERPROFILE") else { return false };
    let desktop = PathBuf::from(profile).join("Desktop");
    let mut file: Option<PathBuf> = None;
    for entry in std::fs::read_dir(&desktop).into_iter().flatten().flatten() {
        let path = entry.path();
        if !path.extension().is_some_and(|e| e.eq_ignore_ascii_case("lnk")) {
            continue;
        }
        let name = path.to_string_lossy().into_owned();
        let Ok(it) = (unsafe { SHCreateItemFromParsingName::<_, _, IShellItem2>(&HSTRING::from(&name), None) }) else { continue };
        let stem = path.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
        let packaged_stem = !stem.is_empty() && id.to_lowercase().contains(&stem.to_lowercase());
        if prop(&it, &PKEY_AppUserModel_ID).eq_ignore_ascii_case(id) || packaged_stem {
            file = Some(path);
            break;
        }
    }
    let Some(exe) = direct_exe_path(id) else { return false };
    let existing = file.is_some();
    let file = match file {
        Some(f) => f,
        None => {
            let display = item(id).and_then(|i| unsafe { i.GetDisplayName(SIGDN_NORMALDISPLAY) }).map(take).unwrap_or_default();
            let safe: String = display.chars().map(|c| if r#"<>:"/\|?*"#.contains(c) { '_' } else { c }).collect();
            let safe = safe.trim();
            if safe.is_empty() {
                return false;
            }
            desktop.join(format!("{safe}.lnk"))
        }
    };
    // Never rewrite an existing desktop shortcut: it may be the user's
    // working way into the app, and rewriting target/icon/app-id can
    // break it. Icon is set only when we create the shortcut.
    if !existing {
        let made = unsafe {
            (|| -> Result<()> {
                let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
                l.SetPath(&HSTRING::from(&exe))?;
                let _ = l.SetIconLocation(&HSTRING::from(&exe), 0);
                let store: IPropertyStore = l.cast()?;
                store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(id))?;
                store.Commit()?;
                l.cast::<IPersistFile>()?.Save(&HSTRING::from(file.as_os_str()), true)
            })()
        };
        if let Err(e) = made {
            crate::util::debug_log(&format!("launch desktop-lnk id={id} error={e}"));
            return false;
        }
    }
    let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
    let explorer = format!(r"{root}\explorer.exe");
    crate::util::debug_log(&format!("launch desktop-lnk id={id} file={} icon={exe}", file.display()));
    std::process::Command::new(&explorer).arg(&file).spawn().is_ok()
}
/// Write a `.lnk` for this packaged app into Smooth's own data folder,
/// with System.AppUserModel.ID set to the app id, and open it. With
/// `via_explorer` the target is `explorer.exe shell:AppsFolder\<id>`
/// (the Start-menu spelling); otherwise the target is the package's own
/// executable, as a real taskbar pin's shortcut has it. Either way the
/// app-id property is what makes the shell activate the package.
fn launch_lnk_aumid(id: &str, via_explorer: bool) -> bool {
    use windows::Win32::System::Com::StructuredStorage::PROPVARIANT;
    use windows::Win32::UI::Shell::PropertiesSystem::IPropertyStore;
    let (target, args) = if via_explorer {
        let root = std::env::var("SystemRoot").unwrap_or_else(|_| r"C:\Windows".into());
        (format!(r"{root}\explorer.exe"), format!(r"shell:AppsFolder\{id}"))
    } else {
        match direct_exe_path(id) {
            Some(p) => (p, String::new()),
            None => return false,
        }
    };
    let dir = crate::util::data_dir().join("launch");
    if std::fs::create_dir_all(&dir).is_err() {
        return false;
    }
    let safe: String = id.chars().map(|c| if c.is_ascii_alphanumeric() || "._-".contains(c) { c } else { '_' }).collect();
    let file = dir.join(format!("{safe}{}.lnk", if via_explorer { "-explorer" } else { "" }));
    let made = unsafe {
        (|| -> Result<()> {
            let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
            l.SetPath(&HSTRING::from(&target))?;
            if !via_explorer {
                let _ = l.SetIconLocation(&HSTRING::from(&target), 0);
            }
            if !args.is_empty() {
                l.SetArguments(&HSTRING::from(&args))?;
            }
            let store: IPropertyStore = l.cast()?;
            store.SetValue(&PKEY_AppUserModel_ID, &PROPVARIANT::from(id))?;
            store.Commit()?;
            l.cast::<IPersistFile>()?.Save(&HSTRING::from(file.as_os_str()), true)
        })()
    };
    match made {
        Ok(()) => {
            crate::util::debug_log(&format!("launch lnk-aumid id={id} file={} target={target} args={args}", file.display()));
            crate::util::run(&file.to_string_lossy(), "", false)
        }
        Err(e) => {
            crate::util::debug_log(&format!("launch lnk-aumid id={id} error={e}"));
            false
        }
    }
}
/// Invoke the default verb of the app's shell item, as a double-click in
/// the AppsFolder view would. Several spellings are tried, each logged:
/// handlers differ in which they accept, and a bare null verb (offset 0
/// with CMIC_MASK_UNICODE and null W fields) is rejected E_INVALIDARG.
fn invoke_default_verb(id: &str) -> bool {
    unsafe {
        let Ok(it) = item(id) else {
            crate::util::debug_log(&format!("launch verb id={id} no shell item"));
            return false;
        };
        let Ok(menu) = it.BindToHandler::<_, IContextMenu>(None, &BHID_SFUIObject) else {
            crate::util::debug_log(&format!("launch verb id={id} no context menu"));
            return false;
        };
        let hmenu = CreatePopupMenu().unwrap_or_default();
        // Full menu, not DEFAULTONLY: some handlers only build their verb
        // table for a normal query.
        let queried = menu.QueryContextMenu(hmenu, 0, 1, 0x7fff, CMF_NORMAL);
        let count = GetMenuItemCount(Some(hmenu));
        let default = GetMenuDefaultItem(hmenu, 0, windows::Win32::UI::WindowsAndMessaging::GET_MENU_DEFAULT_ITEM_FLAGS(0));
        crate::util::debug_log(&format!("launch verb id={id} query={queried:?} items={count} default={default}"));
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        let fg = crate::wins::foreground();
        let owner = if fg != 0 { HWND(fg as *mut core::ffi::c_void) } else { GetDesktopWindow() };
        // 1) By menu offset of the default item (id - idCmdFirst).
        // 2) By the "open" verb string, both spellings, point included.
        let offset = if default > 0 { (default - 1) as usize } else { 0 };
        let tries: [(&str, PCSTR, PCWSTR); 2] =
            [("offset", PCSTR(offset as *const u8), PCWSTR(offset as *const u16)), ("open", PCSTR(c"open".as_ptr().cast()), PCWSTR(windows::core::w!("open").as_ptr()))];
        let mut ok = false;
        for (name, verb, verb_w) in tries {
            let info = CMINVOKECOMMANDINFOEX {
                cbSize: std::mem::size_of::<CMINVOKECOMMANDINFOEX>() as u32,
                // CMIC_MASK_UNICODE | CMIC_MASK_PTINVOKE
                fMask: 0x4000 | 0x2000_0000,
                hwnd: owner,
                lpVerb: verb,
                lpVerbW: verb_w,
                nShow: 1,
                ptInvoke: pt,
                ..Default::default()
            };
            match menu.InvokeCommand(&info as *const CMINVOKECOMMANDINFOEX as *const CMINVOKECOMMANDINFO) {
                Ok(()) => {
                    crate::util::debug_log(&format!("launch verb id={id} via={name} ok"));
                    ok = true;
                    break;
                }
                Err(e) => crate::util::debug_log(&format!("launch verb id={id} via={name} error={e}")),
            }
        }
        let _ = DestroyMenu(hmenu);
        ok
    }
}
fn activate_packaged(id: &str) -> bool {
    unsafe {
        let Ok(m) = CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, CLSCTX_ALL) else { return false };
        match m.ActivateApplication(&HSTRING::from(id), PCWSTR::null(), ACTIVATEOPTIONS(0)) {
            Ok(pid) => {
                crate::util::debug_log(&format!("launch activate id={id} pid={pid}"));
                // We are not the foreground app; without this grant the new
                // process may be refused the foreground and hide itself.
                let _ = AllowSetForegroundWindow(pid);
                true
            }
            Err(e) => {
                crate::util::debug_log(&format!("launch activate id={id} error={e}"));
                false
            }
        }
    }
}

fn activate_packaged_flags(id: &str) -> bool {
    unsafe {
        let Ok(m) = CoCreateInstance::<_, IApplicationActivationManager>(&ApplicationActivationManager, None, CLSCTX_ALL) else { return false };
        // AO_NOERRORUI | AO_NOSPLASHSCREEN: the quiet door, in case the
        // splash/error UI path is what the app chokes on.
        match m.ActivateApplication(&HSTRING::from(id), PCWSTR::null(), ACTIVATEOPTIONS(2 | 4)) {
            Ok(pid) => {
                crate::util::debug_log(&format!("launch activate-flags id={id} pid={pid}"));
                let _ = AllowSetForegroundWindow(pid);
                true
            }
            Err(e) => {
                crate::util::debug_log(&format!("launch activate-flags id={id} error={e}"));
                false
            }
        }
    }
}
/// Some packaged apps surface only through their declared protocol: a bare
/// `scheme://` link is the signal their hidden instance answers. Find the
/// protocol in the package manifest and open it, generically for any
/// packaged app. The app id carries the package *family* name
/// (`Name_publisherhash`); the installed package's full name puts version
/// and architecture between the two (`Name_version_arch__publisherhash`),
/// so matching must anchor on both ends, never a plain prefix.
fn activate_protocol(id: &str) -> bool {
    let places = package_places(id);
    for place in &places {
        let Ok(manifest) = std::fs::read_to_string(Path::new(place).join("AppxManifest.xml")) else { continue };
        if let Some(scheme) = protocol_scheme(&manifest) {
            crate::util::debug_log(&format!("launch protocol id={id} scheme={scheme} place={place}"));
            return crate::util::open(&format!("{scheme}://"));
        }
    }
    crate::util::debug_log(&format!("launch protocol id={id} none declared places={}", places.len()));
    false
}
/// Every folder this packaged app may live in, most direct first: the
/// shell's own record for the app id, the AppModel repository, then the
/// WindowsApps folder itself. Matching anchors on both ends of the full
/// package name, never a plain prefix (see above).
fn package_places(id: &str) -> Vec<String> {
    let Some((family, _)) = id.split_once('!') else { return vec![] };
    let (name, hash) = family.rsplit_once('_').unwrap_or((family, ""));
    let ours = |full: &str| {
        let full = full.to_lowercase();
        full.starts_with(&format!("{}_", name.to_lowercase())) && (hash.is_empty() || full.ends_with(&format!("_{}", hash.to_lowercase())))
    };
    let mut places: Vec<String> = vec![];
    if let Some(place) = item(id).ok().and_then(|i| i.cast::<IShellItem2>().ok()).map(|i| prop(&i, &PACKAGE_PLACE)).filter(|p| !p.is_empty()) {
        places.push(place);
    }
    for (root, path) in [
        (HKEY_CURRENT_USER, r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages"),
        (HKEY_LOCAL_MACHINE, r"Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages"),
    ] {
        for key in reg_keys(root, path).into_iter().filter(|k| ours(k)) {
            if let Some(place) = reg_text(root, &format!("{path}\\{key}"), "PackageRootFolder") {
                places.push(place);
            }
        }
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        let apps = PathBuf::from(program_files).join("WindowsApps");
        for entry in std::fs::read_dir(&apps).into_iter().flatten().flatten() {
            if ours(&entry.file_name().to_string_lossy()) {
                places.push(entry.path().to_string_lossy().into_owned());
            }
        }
    }
    places.sort();
    places.dedup();
    places
}
fn activate_protocol_bare(id: &str) -> bool {
    for place in package_places(id) {
        let Ok(manifest) = std::fs::read_to_string(Path::new(&place).join("AppxManifest.xml")) else { continue };
        if let Some(scheme) = protocol_scheme(&manifest) {
            crate::util::debug_log(&format!("launch protocol-bare id={id} scheme={scheme}"));
            return crate::util::open(&format!("{scheme}:"));
        }
    }
    false
}
/// Start the package's own executable directly. Full-trust packaged apps
/// are ordinary programs in a folder; running the exe is the signal a
/// single instance redirects into surfacing itself.
fn direct_exe_path(id: &str) -> Option<String> {
    let app = id.split_once('!').map(|(_, a)| a).unwrap_or("");
    for place in package_places(id) {
        let Ok(manifest) = std::fs::read_to_string(Path::new(&place).join("AppxManifest.xml")) else { continue };
        if let Some(exe) = application_executable(&manifest, app) {
            return Some(Path::new(&place).join(&exe).to_string_lossy().into_owned());
        }
    }
    None
}
fn launch_direct_exe(id: &str) -> bool {
    let Some(path) = direct_exe_path(id) else {
        crate::util::debug_log(&format!("launch direct-exe id={id} none found"));
        return false;
    };
    crate::util::debug_log(&format!("launch direct-exe id={id} path={path}"));
    // Spawn it ourselves, not through the shell, so its exit is on the
    // record: a packaged exe that dies instantly with a code says why
    // every other door showed nothing.
    match std::process::Command::new(&path).spawn() {
        Ok(mut child) => {
            let pid = child.id();
            crate::util::debug_log(&format!("launch direct-exe id={id} pid={pid}"));
            let id = id.to_owned();
            std::thread::spawn(move || {
                let code = child.wait().map(|s| s.code()).unwrap_or(None);
                crate::util::debug_log(&format!("launch direct-exe id={id} pid={pid} exited code={code:?}"));
            });
            true
        }
        Err(e) => {
            crate::util::debug_log(&format!("launch direct-exe id={id} spawn error={e}"));
            false
        }
    }
}
/// The `Executable` of the manifest application with this id (or the
/// first application when the id names none of them).
fn application_executable(manifest: &str, app: &str) -> Option<String> {
    let mut first = None;
    for part in manifest.split("<Application ").skip(1) {
        let head = part.split('>').next().unwrap_or("");
        let attr = |name: &str| {
            let at = head.find(&format!("{name}=\""))? + name.len() + 2;
            head[at..].split('"').next().map(str::to_owned)
        };
        if let Some(exe) = attr("Executable") {
            if attr("Id").is_some_and(|i| i.eq_ignore_ascii_case(app)) {
                return Some(exe);
            }
            first.get_or_insert(exe);
        }
    }
    first
}
/// The first protocol scheme a package manifest declares, if any.
fn protocol_scheme(manifest: &str) -> Option<String> {
    for part in manifest.split("windows.protocol").skip(1) {
        // `<uap:Protocol Name="scheme">`, namespace prefix varies.
        let Some(at) = part.find("Protocol Name=") else { continue };
        let rest = &part[at + "Protocol Name=".len()..];
        let quote = rest.chars().next().filter(|c| *c == '"' || *c == '\'')?;
        let scheme = rest[1..].split(quote).next().unwrap_or_default();
        if !scheme.is_empty() && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+-.".contains(c)) {
            return Some(scheme.to_owned());
        }
    }
    None
}

/// What is pinned to the Windows taskbar, in its order.
pub fn taskbar_pins() -> Vec<Shortcut> {
    let blob = reg_bytes(HKEY_CURRENT_USER, r"Software\Microsoft\Windows\CurrentVersion\Explorer\Taskband", "Favorites").unwrap_or_default();
    let mut out: Vec<Shortcut> = vec![];
    let mut at = 0;
    // Records of: one byte, a length, an item id list. 0xFF ends them.
    while at + 5 <= blob.len() && blob[at] != 0xFF {
        let n = u32::from_le_bytes(blob[at + 1..at + 5].try_into().unwrap()) as usize;
        let Some(list) = blob.get(at + 5..at + 5 + n) else { break };
        if let Some(p) = pin(list) {
            if !out.iter().any(|o| o.id == p.id) {
                out.push(p);
            }
        }
        at += 5 + n;
    }
    out
}
fn pin(list: &[u8]) -> Option<Shortcut> {
    use windows::Win32::UI::Shell::Common::ITEMIDLIST;
    // Check the chain of lengths before letting the shell walk it.
    let mut at = 0;
    loop {
        let n = u16::from_le_bytes(list.get(at..at + 2)?.try_into().ok()?) as usize;
        if n == 0 {
            break;
        }
        if n < 2 {
            return None;
        }
        at += n;
    }
    unsafe {
        let i: IShellItem2 = SHCreateItemFromIDList(list.as_ptr() as *const ITEMIDLIST).ok()?;
        let target = prop(&i, &PKEY_Link_TargetParsingPath);
        let mut id = prop(&i, &PKEY_AppUserModel_ID);
        if id.is_empty() {
            id = target.clone();
        }
        let file = i.GetDisplayName(SIGDN_FILESYSPATH).map(take).unwrap_or_default();
        if id.is_empty() {
            id = file.clone();
        }
        let plain = prop(&i, &PKEY_Link_Arguments).is_empty();
        (!id.is_empty()).then_some(Shortcut { id, program: if plain { target } else { String::new() }, file })
    }
}

/// Recently used documents, newest first: name and full path.
pub fn recent(max: usize) -> Vec<(String, String)> {
    let Some(dir) = std::env::var_os("APPDATA") else { return vec![] };
    let dir = PathBuf::from(dir).join(r"Microsoft\Windows\Recent");
    let mut v: Vec<_> = std::fs::read_dir(dir)
        .into_iter()
        .flatten()
        .flatten()
        .filter(|f| f.path().extension().is_some_and(|e| e == "lnk"))
        .filter_map(|f| Some((f.metadata().ok()?.modified().ok()?, f.path())))
        .collect();
    v.sort_by_key(|x| std::cmp::Reverse(x.0));
    let mut out: Vec<(String, String)> = vec![];
    for (_, p) in v.into_iter().take(max * 4) {
        if let Some(t) = link_target(&p.to_string_lossy()) {
            let path = Path::new(&t);
            // Do not wake a sleeping network share just to list it.
            if !t.starts_with("\\\\") && path.is_file() && !out.iter().any(|o| o.1 == t) {
                out.push((path.file_name().unwrap_or_default().to_string_lossy().into_owned(), t));
            }
        }
        if out.len() == max {
            break;
        }
    }
    out
}
fn link_target(lnk: &str) -> Option<String> {
    unsafe {
        let i: IShellItem2 = SHCreateItemFromParsingName(&HSTRING::from(lnk), None).ok()?;
        Some(prop(&i, &PKEY_Link_TargetParsingPath)).filter(|t| !t.is_empty())
    }
}

/// Put a shortcut to a program in a folder.
pub fn write_link(at: &Path, exe: &str, args: &str, about: &str) -> Result<()> {
    unsafe {
        let l: IShellLinkW = CoCreateInstance(&ShellLink, None, CLSCTX_INPROC_SERVER)?;
        l.SetPath(&HSTRING::from(exe))?;
        l.SetArguments(&HSTRING::from(args))?;
        l.SetDescription(&HSTRING::from(about))?;
        l.cast::<IPersistFile>()?.Save(&HSTRING::from(at.as_os_str()), true)
    }
}

enum Source {
    Dir(HANDLE),
    Reg(HKEY, HANDLE),
}
impl Source {
    fn dir(path: &Path, subtree: bool) -> Option<Source> {
        let h = unsafe { FindFirstChangeNotificationW(&HSTRING::from(path.as_os_str()), subtree, FILE_NOTIFY_CHANGE_FILE_NAME | FILE_NOTIFY_CHANGE_DIR_NAME) }.ok()?;
        (!h.is_invalid()).then_some(Source::Dir(h))
    }
    fn reg(root: HKEY, path: &str) -> Option<Source> {
        unsafe {
            let mut key = HKEY::default();
            RegOpenKeyExW(root, &HSTRING::from(path), None, KEY_NOTIFY | KEY_READ, &mut key).ok().ok()?;
            let Ok(event) = CreateEventW(None, false, false, None) else {
                let _ = RegCloseKey(key);
                return None;
            };
            let s = Source::Reg(key, event);
            s.arm().then_some(s)
        }
    }
    fn handle(&self) -> HANDLE {
        match *self {
            Source::Dir(h) | Source::Reg(_, h) => h,
        }
    }
    fn arm(&self) -> bool {
        unsafe {
            match *self {
                Source::Dir(h) => FindNextChangeNotification(h).is_ok(),
                Source::Reg(key, event) => RegNotifyChangeKeyValue(key, false, REG_NOTIFY_CHANGE_NAME, Some(event), true).is_ok(),
            }
        }
    }
}
impl Drop for Source {
    fn drop(&mut self) {
        unsafe {
            match *self {
                Source::Dir(h) => {
                    let _ = FindCloseChangeNotification(h);
                }
                Source::Reg(key, event) => {
                    // Cancel any pending notification on the key before closing its event handle.
                    let _ = RegCloseKey(key);
                    let _ = CloseHandle(event);
                }
            }
        }
    }
}

fn known_dir(id: &GUID) -> Option<PathBuf> {
    unsafe { SHGetKnownFolderPath(id, KF_FLAG_DEFAULT, None).ok().map(take).filter(|p| !p.is_empty()).map(PathBuf::from) }
}
fn steam_dirs() -> Vec<PathBuf> {
    steam_libs().into_iter().map(|l| l.join("steamapps")).filter(|d| d.is_dir()).take(8).collect()
}

fn wait_loop(mut sources: Vec<Source>, stop: Option<HANDLE>, post: Post<()>) {
    while !sources.is_empty() {
        let mut handles: Vec<HANDLE> = sources.iter().map(Source::handle).collect();
        if let Some(s) = stop {
            handles.push(s);
        }
        let r = unsafe { WaitForMultipleObjects(&handles, false, INFINITE) };
        let i = r.0.wrapping_sub(WAIT_OBJECT_0.0) as usize;
        if i >= sources.len() {
            break;
        }
        if !sources[i].arm() {
            sources.remove(i);
        }
        post(());
    }
}

/// Reports whenever apps are installed or removed; sleeps in between.
pub fn watch(post: Post<()>) {
    crate::util::thread("apps-watch", move || {
        let mut sources = vec![];
        for id in [&FOLDERID_StartMenu, &FOLDERID_CommonStartMenu] {
            if let Some(dir) = known_dir(id) {
                sources.extend(Source::dir(&dir, true));
            }
        }
        for dir in steam_dirs() {
            sources.extend(Source::dir(&dir, false));
        }
        const PACKAGES: &str = r"Software\Classes\Local Settings\Software\Microsoft\Windows\CurrentVersion\AppModel\Repository\Packages";
        for (root, path) in [(HKEY_CURRENT_USER, PACKAGES)].into_iter().chain(LISTS) {
            sources.extend(Source::reg(root, path));
        }
        wait_loop(sources, None, post);
    });
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn a_declared_protocol_is_found_in_the_manifest() {
        let manifest = r#"<uap:Extension Category="windows.protocol"><uap:Protocol Name="hatch"><uap:DisplayName>x</uap:DisplayName></uap:Protocol></uap:Extension>"#;
        assert_eq!(protocol_scheme(manifest).as_deref(), Some("hatch"));
        assert_eq!(protocol_scheme("<Package/>"), None);
        let manifest = r#"<Application Id="App" Executable="Main.exe" EntryPoint="Windows.FullTrustApplication"><Application Id="Host" Executable="Host.exe">"#;
        assert_eq!(application_executable(manifest, "App").as_deref(), Some("Main.exe"));
        assert_eq!(application_executable(manifest, "Host").as_deref(), Some("Host.exe"));
        assert_eq!(application_executable(manifest, "Nope").as_deref(), Some("Main.exe"));
    }
    #[test]
    fn a_shortcut_with_arguments_does_not_own_the_program() {
        let a = |n: &str, t: &str| App { id: n.into(), name: n.into(), target: t.into(), ..Default::default() };
        let cmd = format!("{}\\system32\\cmd.exe", std::env::var("SystemRoot").unwrap());
        let v = own_targets(vec![(a("Build prompt", &cmd), true), (a("Mail", r"C:\B\brave.exe"), true), (a("Brave", r"C:\B\brave.exe"), false), (a("Discord", r"C:\D\Update.exe"), true)]);
        assert_eq!(v.iter().map(|a| a.target.is_empty()).collect::<Vec<_>>(), [true, true, false, false]);
    }
    #[test]
    fn dir_watcher_hears_added_and_removed_shortcuts() {
        use std::sync::mpsc::channel;
        use std::time::Duration;
        use windows::Win32::System::Threading::SetEvent;
        let dir = std::env::temp_dir().join(format!("smooth-apps-watch-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let stop = unsafe { CreateEventW(None, true, false, None) }.unwrap();
        let stop_raw = stop.0 as isize;
        let (tx, rx) = channel();
        let (ready_tx, ready_rx) = channel();
        let watch_dir = dir.clone();
        let handle = std::thread::spawn(move || {
            let src = Source::dir(&watch_dir, true).unwrap();
            let _ = ready_tx.send(());
            wait_loop(
                vec![src],
                Some(HANDLE(stop_raw as _)),
                std::sync::Arc::new(move |()| {
                    let _ = tx.send(());
                }),
            );
        });
        ready_rx.recv_timeout(Duration::from_secs(2)).unwrap();
        let file = dir.join("demo.lnk");
        std::fs::write(&file, b"x").unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok(), "adding a shortcut notifies");
        while rx.try_recv().is_ok() {}
        std::fs::remove_file(&file).unwrap();
        assert!(rx.recv_timeout(Duration::from_secs(2)).is_ok(), "removing a shortcut notifies");
        unsafe {
            let _ = SetEvent(stop);
        }
        handle.join().unwrap();
        unsafe {
            let _ = CloseHandle(stop);
        }
        let _ = std::fs::remove_dir_all(&dir);
    }
}
