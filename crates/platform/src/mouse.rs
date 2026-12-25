//! A wireless mouse's battery, asked of its dongle over HID.
//!
//! Windows knows nothing about a 2.4 GHz mouse's charge, so the receiver is
//! queried in its family's dialect (see `smooth_core::mouse`). This runs on
//! a worker thread every few minutes; between looks nothing is open and
//! nothing polls. A mouse that is off or absent simply yields `None`.
use smooth_core::mouse::{self, Charge, Dialect};
use windows::core::*;
use windows::Win32::Devices::DeviceAndDriverInstallation::*;
use windows::Win32::Devices::HumanInterfaceDevice::*;
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::*;
use windows::Win32::System::Threading::{CreateEventW, WaitForSingleObject};
use windows::Win32::System::IO::{CancelIoEx, GetOverlappedResult, OVERLAPPED};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Mouse {
    pub name: String,
    pub percent: u8,
    pub charging: Option<bool>,
}

struct Coll {
    path: Vec<u16>,
    vid: u16,
    pid: u16,
    page: u16,
    usage: u16,
    in_len: usize,
    out_len: usize,
    feat_len: usize,
    name: String,
}

/// The first wireless mouse that answers, if any.
pub fn battery() -> Option<Mouse> {
    let mut colls = collections();
    // The battery channel of CompX-family receivers is FF02:0002; other
    // vendor collections on the same dongle are tried only after it.
    colls.sort_by_key(|c| !(c.page == 0xFF02 && c.usage == 0x0002));
    // Vendor dialects first: they know charging state and are unambiguous.
    for c in &colls {
        let charge = match mouse::dialect(c.vid) {
            Dialect::Hidpp if c.page == 0xFF00 && c.out_len >= 7 && c.in_len >= 7 => hidpp(c),
            Dialect::Razer if c.feat_len >= 91 => razer(c),
            Dialect::Kysona if c.page >= 0xFF00 && c.in_len >= 17 && c.out_len >= 17 && !headset(c) => kysona(c),
            _ => None,
        };
        if let Some(ch) = charge {
            return Some(Mouse { name: name(c), percent: ch.percent, charging: ch.charging });
        }
    }
    // Then any mouse exposing the standard HID battery usage.
    let mice: Vec<(u16, u16)> = colls.iter().filter(|c| c.page == 1 && c.usage == 2).map(|c| (c.vid, c.pid)).collect();
    for c in &colls {
        if c.page == 0x0D || !mice.contains(&(c.vid, c.pid)) {
            continue; // digitizers are never asked; keyboards are not mice
        }
        if let Some(ch) = generic(c) {
            return Some(Mouse { name: name(c), percent: ch.percent, charging: ch.charging });
        }
    }
    None
}

fn name(c: &Coll) -> String {
    if !c.name.is_empty() {
        return c.name.clone();
    }
    match c.vid {
        0x046D => "Logitech mouse".into(),
        0x1532 => "Razer mouse".into(),
        _ => "Wireless mouse".into(),
    }
}

/// ATK headsets share the vendor id but speak a serial protocol; never send
/// them mouse queries.
fn headset(c: &Coll) -> bool {
    c.vid == 0x373B && matches!(c.pid, 0x11CA | 0x11CB | 0x1203 | 0x1204)
}

fn collections() -> Vec<Coll> {
    unsafe {
        let Ok(set) = SetupDiGetClassDevsW(Some(&GUID_DEVINTERFACE_HID), None, None, DIGCF_PRESENT | DIGCF_DEVICEINTERFACE) else {
            return vec![];
        };
        let mut out = vec![];
        for i in 0..512 {
            let mut iface = SP_DEVICE_INTERFACE_DATA { cbSize: std::mem::size_of::<SP_DEVICE_INTERFACE_DATA>() as u32, ..Default::default() };
            if SetupDiEnumDeviceInterfaces(set, None, &GUID_DEVINTERFACE_HID, i, &mut iface).is_err() {
                break;
            }
            let mut need = 0u32;
            let _ = SetupDiGetDeviceInterfaceDetailW(set, &iface, None, 0, Some(&mut need), None);
            if need == 0 || need > 8192 {
                continue;
            }
            let mut buf = vec![0u8; need as usize];
            let detail = buf.as_mut_ptr() as *mut SP_DEVICE_INTERFACE_DETAIL_DATA_W;
            (*detail).cbSize = std::mem::size_of::<SP_DEVICE_INTERFACE_DETAIL_DATA_W>() as u32;
            if SetupDiGetDeviceInterfaceDetailW(set, &iface, Some(detail), need, None, None).is_err() {
                continue;
            }
            let path: Vec<u16> = {
                let start = &(*detail).DevicePath as *const u16;
                let mut v = vec![];
                let mut p = start;
                while *p != 0 {
                    v.push(*p);
                    p = p.add(1);
                }
                v.push(0);
                v
            };
            if let Some(c) = describe(path) {
                out.push(c);
            }
        }
        let _ = SetupDiDestroyDeviceInfoList(set);
        out
    }
}

fn open(path: &[u16]) -> Option<HANDLE> {
    unsafe {
        let h = CreateFileW(PCWSTR(path.as_ptr()), GENERIC_READ.0 | GENERIC_WRITE.0, FILE_SHARE_READ | FILE_SHARE_WRITE, None, OPEN_EXISTING, FILE_FLAG_OVERLAPPED, None).ok()?;
        (!h.is_invalid()).then_some(h)
    }
}

fn describe(path: Vec<u16>) -> Option<Coll> {
    unsafe {
        let h = open(&path)?;
        let mut attr = HIDD_ATTRIBUTES { Size: std::mem::size_of::<HIDD_ATTRIBUTES>() as u32, ..Default::default() };
        let mut pp = PHIDP_PREPARSED_DATA::default();
        let mut caps = HIDP_CAPS::default();
        let ok = HidD_GetAttributes(h, &mut attr) && HidD_GetPreparsedData(h, &mut pp) && HidP_GetCaps(pp, &mut caps) == HIDP_STATUS_SUCCESS;
        if pp.0 != 0 {
            HidD_FreePreparsedData(pp);
        }
        let mut name = String::new();
        if ok {
            let mut buf = [0u16; 128];
            if HidD_GetProductString(h, buf.as_mut_ptr() as *mut _, (buf.len() * 2) as u32) {
                let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
                name = String::from_utf16_lossy(&buf[..end]).trim().to_string();
            }
        }
        let _ = CloseHandle(h);
        ok.then_some(Coll {
            path,
            vid: attr.VendorID,
            pid: attr.ProductID,
            page: caps.UsagePage,
            usage: caps.Usage,
            in_len: caps.InputReportByteLength as usize,
            out_len: caps.OutputReportByteLength as usize,
            feat_len: caps.FeatureReportByteLength as usize,
            name,
        })
    }
}

/// Write one report and read one back, giving up after `ms`.
fn ask(h: HANDLE, out: &[u8], in_len: usize, ms: u32) -> Option<Vec<u8>> {
    unsafe {
        let ev = CreateEventW(None, true, false, None).ok()?;
        let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
        let mut done = 0u32;
        let wrote = WriteFile(h, Some(out), Some(&mut done), Some(&mut ov));
        if wrote.is_err() && GetLastError() == ERROR_IO_PENDING {
            if WaitForSingleObject(ev, ms) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(h, Some(&ov));
                let _ = CloseHandle(ev);
                return None;
            }
        } else if wrote.is_err() {
            let _ = CloseHandle(ev);
            return None;
        }
        let mut buf = vec![0u8; in_len];
        let mut ov = OVERLAPPED { hEvent: ev, ..Default::default() };
        let mut got = 0u32;
        let read = ReadFile(h, Some(&mut buf), Some(&mut got), Some(&mut ov));
        if read.is_err() && GetLastError() == ERROR_IO_PENDING {
            if WaitForSingleObject(ev, ms) != WAIT_OBJECT_0 {
                let _ = CancelIoEx(h, Some(&ov));
                let _ = CloseHandle(ev);
                return None;
            }
            let _ = GetOverlappedResult(h, &ov, &mut got, false);
        } else if read.is_err() {
            let _ = CloseHandle(ev);
            return None;
        }
        let _ = CloseHandle(ev);
        buf.truncate(got as usize);
        Some(buf)
    }
}

fn razer(c: &Coll) -> Option<Charge> {
    unsafe {
        let h = open(&c.path)?;
        let mut found = None;
        for tid in [0x1F, 0x3F, 0xFF, 0x9F, 0x08] {
            let req = mouse::razer_request(tid, 0x80);
            let mut reply = [0u8; 91];
            if !HidD_SetFeature(h, req.as_ptr() as *const _, 91) {
                continue;
            }
            std::thread::sleep(std::time::Duration::from_millis(15));
            if HidD_GetFeature(h, reply.as_mut_ptr() as *mut _, 91) {
                if let Some(raw) = mouse::razer_value(&reply, tid, 0x80) {
                    let charging = {
                        let req = mouse::razer_request(tid, 0x84);
                        let mut reply = [0u8; 91];
                        (HidD_SetFeature(h, req.as_ptr() as *const _, 91) && {
                            std::thread::sleep(std::time::Duration::from_millis(15));
                            HidD_GetFeature(h, reply.as_mut_ptr() as *mut _, 91)
                        })
                        .then(|| mouse::razer_value(&reply, tid, 0x84).map(|v| v == 1))
                        .flatten()
                    };
                    found = Some(Charge { percent: mouse::razer_percent(raw), charging });
                    break;
                }
            }
        }
        let _ = CloseHandle(h);
        found
    }
}

fn kysona(c: &Coll) -> Option<Charge> {
    let h = open(&c.path)?;
    let found = (|| {
        // Online first: a sleeping mouse's dongle may answer with stale data.
        let online = ask(h, &mouse::kysona_request(0x03), c.in_len, 650)?;
        if mouse::kysona_online(&online) == Some(false) {
            return None;
        }
        let reply = ask(h, &mouse::kysona_request(0x04), c.in_len, 650)?;
        mouse::kysona_charge(&reply)
    })();
    unsafe {
        let _ = CloseHandle(h);
    }
    found
}

fn hidpp(c: &Coll) -> Option<Charge> {
    let h = open(&c.path)?;
    let found = (1..=6u8).find_map(|device| hidpp_device(h, c, device));
    unsafe {
        let _ = CloseHandle(h);
    }
    found
}

fn hidpp_call(h: HANDLE, c: &Coll, device: u8, feature: u8, function: u8, params: &[u8]) -> Option<Vec<u8>> {
    let req = mouse::hidpp_request(device, feature, function, params);
    let len = if c.out_len >= 20 { 20 } else { 7 };
    for _ in 0..4 {
        let reply = ask(h, &req[..len], c.in_len.max(7), 400)?;
        if let Some(p) = mouse::hidpp_params(&reply, device, feature, function) {
            return Some(p.to_vec());
        }
        // Some other traffic on the receiver; ask again.
    }
    None
}

fn hidpp_device(h: HANDLE, c: &Coll, device: u8) -> Option<Charge> {
    // Root feature, function 0: where does a feature id live on this device?
    let index = |id: u16| {
        let p = hidpp_call(h, c, device, 0, 0, &id.to_be_bytes())?;
        (*p.first()? != 0).then_some(p[0])
    };
    if let Some(f) = index(0x1004) {
        if let Some(p) = hidpp_call(h, c, device, f, 1, &[]) {
            if let Some(ch) = mouse::hidpp_unified(&p) {
                return Some(ch);
            }
        }
    }
    if let Some(f) = index(0x1000) {
        if let Some(p) = hidpp_call(h, c, device, f, 0, &[]) {
            if let Some(ch) = mouse::hidpp_level(&p) {
                return Some(ch);
            }
        }
    }
    if let Some(f) = index(0x1001) {
        if let Some(p) = hidpp_call(h, c, device, f, 0, &[]) {
            if let Some(ch) = mouse::hidpp_voltage(&p) {
                return Some(ch);
            }
        }
    }
    None
}

fn generic(c: &Coll) -> Option<Charge> {
    unsafe {
        let h = open(&c.path)?;
        let mut pp = PHIDP_PREPARSED_DATA::default();
        if !HidD_GetPreparsedData(h, &mut pp) {
            let _ = CloseHandle(h);
            return None;
        }
        let mut caps = HIDP_CAPS::default();
        let mut found = None;
        if HidP_GetCaps(pp, &mut caps) == HIDP_STATUS_SUCCESS {
            for (kind, count, len) in [(HidP_Feature, caps.NumberFeatureValueCaps, caps.FeatureReportByteLength), (HidP_Input, caps.NumberInputValueCaps, caps.InputReportByteLength)] {
                if count == 0 || len == 0 || found.is_some() {
                    continue;
                }
                let mut vc = vec![HIDP_VALUE_CAPS::default(); count as usize];
                let mut n = count;
                if HidP_GetValueCaps(kind, vc.as_mut_ptr(), &mut n, pp) != HIDP_STATUS_SUCCESS {
                    continue;
                }
                for v in &vc[..n as usize] {
                    let usage = if v.IsRange { v.Anonymous.Range.UsageMin } else { v.Anonymous.NotRange.Usage };
                    if !matches!((v.UsagePage, usage), (0x06, 0x20) | (0x85, 0x65)) {
                        continue;
                    }
                    let mut buf = vec![0u8; len as usize];
                    buf[0] = v.ReportID;
                    let got = if kind == HidP_Feature { HidD_GetFeature(h, buf.as_mut_ptr() as *mut _, len as u32) } else { HidD_GetInputReport(h, buf.as_mut_ptr() as *mut _, len as u32) };
                    if !got {
                        continue;
                    }
                    let mut value = 0u32;
                    if HidP_GetUsageValue(kind, v.UsagePage, Some(v.LinkCollection), usage, &mut value, pp, &buf) == HIDP_STATUS_SUCCESS {
                        if let Some(pct) = mouse::generic_percent(value, v.LogicalMin, v.LogicalMax) {
                            found = Some(Charge { percent: pct, charging: None });
                        }
                    }
                }
            }
        }
        HidD_FreePreparsedData(pp);
        let _ = CloseHandle(h);
        found
    }
}
