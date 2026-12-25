//! Wireless-mouse battery protocols, decided without Windows.
//!
//! A 2.4 GHz dongle mouse does not report its battery to Windows, so each
//! receiver family is asked in its own dialect. The requests here are
//! read-only queries; the platform crate only carries the bytes.
//!
//! Protocol facts cross-checked against Wireless Battery
//! (github.com/cngksy/wireless-battery, GPL-3.0-or-later), OpenRazer and
//! Solaar. No code was copied; the frames are reimplemented from the
//! documented layouts.

/// Which dialect a receiver speaks, chosen by USB vendor id.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Dialect {
    /// Logitech HID++ 2.0 (Unifying, Bolt, Lightspeed, Nano).
    Hidpp,
    /// Razer's 90-byte feature report.
    Razer,
    /// The shared 17-byte report of Kysona, Pulsar, ATK/VXE, Lamzu-class
    /// and Attack Shark receivers.
    Kysona,
    /// Only the standard HID battery usage, if the device exposes one.
    Generic,
}

pub fn dialect(vid: u16) -> Dialect {
    match vid {
        0x046D => Dialect::Hidpp,
        0x1532 => Dialect::Razer,
        // Kysona/Pulsar/ATK share 3554; ATK dongles also appear as 373B,
        // Pulsar's own receivers as 3710, G-Wolves as 33E4.
        0x3554 | 0x373B | 0x3710 | 0x33E4 => Dialect::Kysona,
        _ => Dialect::Generic,
    }
}

/// One battery reading: percent, and whether it is charging when known.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Charge {
    pub percent: u8,
    pub charging: Option<bool>,
}

fn charge(percent: u32, charging: Option<bool>) -> Option<Charge> {
    (percent <= 100).then_some(Charge { percent: percent as u8, charging })
}

// Razer: 90-byte feature report, report id 0 in front on the wire.
// [status][transaction][remaining 2][protocol][size][class][id][args 80][crc][0]
// Battery is class 07 id 80, charging class 07 id 84; the value is args[1].

pub fn razer_request(transaction: u8, id: u8) -> [u8; 91] {
    let mut r = [0u8; 91];
    r[2] = transaction;
    r[6] = 2; // data size
    r[7] = 0x07;
    r[8] = id;
    r[89] = r[3..89].iter().fold(0, |a, b| a ^ b);
    r
}

/// The reply's argument byte, when the reply is the one asked for and says ok.
pub fn razer_value(reply: &[u8], transaction: u8, id: u8) -> Option<u8> {
    let r = reply.get(1..91)?;
    (r[0] == 0x02 && r[1] == transaction && r[6] == 0x07 && r[7] == id).then_some(r[9])
}

pub fn razer_percent(raw: u8) -> u8 {
    ((raw as u32 * 100 + 127) / 255) as u8
}

// Kysona family: 17-byte output/input report id 08,
// [08][cmd][zeros][checksum], checksum = 0x55 - sum of the first 16 bytes.
// Cmd 03 asks whether the mouse is online, cmd 04 asks its battery:
// reply[6] percent, reply[7] charging, reply[8..10] millivolts.

pub fn kysona_request(cmd: u8) -> [u8; 17] {
    let mut r = [0u8; 17];
    r[0] = 0x08;
    r[1] = cmd;
    r[16] = 0x55u8.wrapping_sub(r[..16].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
    r
}

fn kysona_frame(reply: &[u8], cmd: u8) -> bool {
    reply.len() >= 17 && reply[0] == 0x08 && reply[1] == cmd && reply[16] == 0x55u8.wrapping_sub(reply[..16].iter().fold(0u8, |a, b| a.wrapping_add(*b)))
}

pub fn kysona_online(reply: &[u8]) -> Option<bool> {
    kysona_frame(reply, 0x03).then_some(reply[6] == 1)
}

pub fn kysona_charge(reply: &[u8]) -> Option<Charge> {
    if !kysona_frame(reply, 0x04) {
        return None;
    }
    charge(reply[6] as u32, Some(reply[7] != 0))
}

// Logitech HID++ 2.0: [report][device][feature][function << 4 | software id]
// [params]. Short report 0x10 is 7 bytes, long 0x11 is 20. Battery features
// are found through the root feature (index 0, function 0).

pub const HIDPP_SW: u8 = 0x0D;

pub fn hidpp_request(device: u8, feature: u8, function: u8, params: &[u8]) -> [u8; 20] {
    let mut r = [0u8; 20];
    r[0] = 0x11;
    r[1] = device;
    r[2] = feature;
    r[3] = (function << 4) | HIDPP_SW;
    r[4..4 + params.len().min(16)].copy_from_slice(&params[..params.len().min(16)]);
    r
}

/// The parameters of a reply, when it answers this call and is not an error.
pub fn hidpp_params(reply: &[u8], device: u8, feature: u8, function: u8) -> Option<&[u8]> {
    if reply.len() < 7 || (reply[0] != 0x10 && reply[0] != 0x11) || reply[1] != device {
        return None;
    }
    // Error replies carry 0xFF (2.0) or 0x8F (1.0) where the feature belongs.
    (reply[2] == feature && reply[3] == (function << 4) | HIDPP_SW).then_some(&reply[4..])
}

/// Feature 0x1004 (unified battery), function 1: [percent][level][status].
/// Percent is 0 on devices with only a coarse level; status 1, 2 and 4
/// mean charging, 3 means full.
pub fn hidpp_unified(params: &[u8]) -> Option<Charge> {
    let (soc, level, status) = (*params.first()?, *params.get(1)?, *params.get(2)?);
    let percent = if soc > 0 {
        soc as u32
    } else if level & 8 != 0 {
        100
    } else if level & 4 != 0 {
        60
    } else if level & 2 != 0 {
        20
    } else if level & 1 != 0 {
        5
    } else {
        return None;
    };
    charge(percent, Some(matches!(status, 1..=4)))
}

/// Feature 0x1000 (battery level), function 0: [percent][next][status],
/// status 0 discharging, 1 recharging, 2 almost full, 3 full.
pub fn hidpp_level(params: &[u8]) -> Option<Charge> {
    let (soc, status) = (*params.first()?, *params.get(2)?);
    if soc == 0 {
        return None;
    }
    charge(soc as u32, Some(matches!(status, 1..=3)))
}

/// Feature 0x1001 (battery voltage), function 0: millivolts, big-endian,
/// then a flags byte whose top bit means charging.
pub fn hidpp_voltage(params: &[u8]) -> Option<Charge> {
    let mv = u16::from_be_bytes([*params.first()?, *params.get(1)?]) as u32;
    let charging = params.get(2).map(|f| f & 0x80 != 0);
    charge(li_ion_percent(mv)? as u32, charging)
}

/// A typical lithium-ion discharge curve, millivolts to percent.
pub fn li_ion_percent(mv: u32) -> Option<u8> {
    const CURVE: [(u32, u8); 13] = [(4186, 100), (4067, 90), (3989, 80), (3922, 70), (3859, 60), (3811, 50), (3778, 40), (3751, 30), (3717, 20), (3671, 10), (3646, 5), (3579, 2), (3500, 0)];
    if !(3000..=4400).contains(&mv) {
        return None;
    }
    for w in CURVE.windows(2) {
        let ((hi_mv, hi), (lo_mv, lo)) = (w[0], w[1]);
        if mv >= lo_mv {
            let span = (hi_mv - lo_mv) as f32;
            return Some((lo as f32 + (hi - lo) as f32 * (mv - lo_mv) as f32 / span).round() as u8);
        }
    }
    Some(0)
}

/// The standard HID battery usages: Generic Device Controls 0x06/0x20 and
/// Battery System 0x85/0x65. The value is scaled by its logical range.
pub fn generic_percent(value: u32, logical_min: i32, logical_max: i32) -> Option<u8> {
    if logical_max <= logical_min || logical_max <= 0 {
        return None;
    }
    let v = (value as i64).clamp(logical_min as i64, logical_max as i64);
    let pct = (v - logical_min as i64) * 100 / (logical_max - logical_min) as i64;
    u8::try_from(pct).ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dialects_by_vendor() {
        assert_eq!(dialect(0x046D), Dialect::Hidpp);
        assert_eq!(dialect(0x1532), Dialect::Razer);
        assert_eq!(dialect(0x3554), Dialect::Kysona);
        assert_eq!(dialect(0x373B), Dialect::Kysona);
        assert_eq!(dialect(0x1234), Dialect::Generic);
    }

    #[test]
    fn razer_round_trip() {
        let req = razer_request(0x1F, 0x80);
        assert_eq!(req[0], 0);
        assert_eq!(req[2], 0x1F);
        assert_eq!(req[7], 0x07);
        assert_eq!(req[8], 0x80);
        assert_eq!(req[89], req[3..89].iter().fold(0, |a, b| a ^ b));
        let mut reply = req;
        reply[1] = 0x02;
        reply[10] = 200;
        assert_eq!(razer_value(&reply, 0x1F, 0x80), Some(200));
        assert_eq!(razer_value(&reply, 0x3F, 0x80), None);
        reply[1] = 0x04; // device off
        assert_eq!(razer_value(&reply, 0x1F, 0x80), None);
        assert_eq!(razer_percent(255), 100);
        assert_eq!(razer_percent(128), 50);
        assert_eq!(razer_percent(0), 0);
    }

    #[test]
    fn kysona_round_trip() {
        let req = kysona_request(0x04);
        assert_eq!(&req[..2], &[0x08, 0x04]);
        assert_eq!(req[16], 0x55u8.wrapping_sub(0x0C));
        let mut reply = [0u8; 17];
        reply[0] = 0x08;
        reply[1] = 0x04;
        reply[6] = 73;
        reply[7] = 1;
        reply[16] = 0x55u8.wrapping_sub(reply[..16].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        assert_eq!(kysona_charge(&reply), Some(Charge { percent: 73, charging: Some(true) }));
        reply[6] = 140;
        reply[16] = 0x55u8.wrapping_sub(reply[..16].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        assert_eq!(kysona_charge(&reply), None);
        reply[1] = 0x03;
        reply[6] = 1;
        reply[16] = 0x55u8.wrapping_sub(reply[..16].iter().fold(0u8, |a, b| a.wrapping_add(*b)));
        assert_eq!(kysona_online(&reply), Some(true));
        assert_eq!(kysona_charge(&reply), None);
    }

    #[test]
    fn hidpp_replies() {
        let req = hidpp_request(1, 0, 0, &[0x10, 0x04]);
        assert_eq!(&req[..6], &[0x11, 1, 0, HIDPP_SW, 0x10, 0x04]);
        let reply = [0x11, 1, 5, (1 << 4) | HIDPP_SW, 82, 4, 0];
        let p = hidpp_params(&reply, 1, 5, 1).unwrap();
        assert_eq!(hidpp_unified(p), Some(Charge { percent: 82, charging: Some(false) }));
        // Coarse level only, charging.
        assert_eq!(hidpp_unified(&[0, 2, 1]), Some(Charge { percent: 20, charging: Some(true) }));
        assert_eq!(hidpp_unified(&[0, 0, 0]), None);
        assert_eq!(hidpp_level(&[55, 50, 1]), Some(Charge { percent: 55, charging: Some(true) }));
        assert_eq!(hidpp_level(&[0, 0, 0]), None);
        // 3.9 V is roughly two thirds.
        let v = hidpp_voltage(&[0x0F, 0x3C, 0x80]).unwrap();
        assert!((60..=75).contains(&v.percent));
        assert_eq!(v.charging, Some(true));
        // An error reply is not an answer.
        let err = [0x11, 1, 0xFF, 5, (1 << 4) | HIDPP_SW, 5, 0];
        assert_eq!(hidpp_params(&err, 1, 5, 1), None);
    }

    #[test]
    fn generic_scaling() {
        assert_eq!(generic_percent(200, 0, 255), Some(78));
        assert_eq!(generic_percent(85, 0, 100), Some(85));
        assert_eq!(generic_percent(300, 0, 255), Some(100));
        assert_eq!(generic_percent(10, 0, 0), None);
    }
}
