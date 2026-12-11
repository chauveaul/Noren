//! DDC/CI packets for external monitors' brightness (NORE-323), as sent over Apple Silicon's
//! `IOAVServiceWriteI2C`/`ReadI2C` to the monitor's DDC/CI address (0x37) at data address
//! 0x51 (the host). VESA DDC/CI 1.1: Set VCP Feature (opcode 0x03) and Get VCP Feature
//! (0x01, reply 0x02). The checksum is the XOR of the destination address (0x6E, the
//! monitor's 0x37 shifted for a write), the source (0x51) and every byte.
//!
//! Matching a monitor's I²C service to a display uses the EDID numbers both sides expose:
//! the IORegistry's `ManufacturerID` (three letters) and `ProductID`, and CoreGraphics' vendor
//! and model numbers.

/// The I²C address DDC/CI monitors answer on.
pub const CHIP_ADDRESS: u8 = 0x37;
/// The host's sub-address, which IOAVService takes as the data address.
pub const DATA_ADDRESS: u8 = 0x51;
/// Brightness (luminance).
pub const VCP_BRIGHTNESS: u8 = 0x10;

fn checksum(dest: u8, bytes: &[u8]) -> u8 {
    bytes.iter().fold(dest ^ DATA_ADDRESS, |a, b| a ^ b)
}

/// Set VCP Feature: `length | 0x80`, opcode, code, value (big endian), checksum.
pub fn set_vcp(vcp: u8, value: u16) -> [u8; 6] {
    let [hi, lo] = value.to_be_bytes();
    let body = [0x84, 0x03, vcp, hi, lo];
    let c = checksum(0x6E, &body);
    [body[0], body[1], body[2], body[3], body[4], c]
}

/// Get VCP Feature request.
pub fn get_vcp(vcp: u8) -> [u8; 4] {
    let body = [0x82, 0x01, vcp];
    [body[0], body[1], body[2], checksum(0x6E, &body)]
}

/// A Get VCP Feature reply as IOAVService reads it: source (0x6E), `length | 0x80`, 0x02,
/// result (0 = supported), the code, type, max (2 bytes), current (2 bytes), checksum.
/// Returns `(current, max)` when it's a valid answer for `vcp`.
pub fn parse_vcp_reply(vcp: u8, r: &[u8]) -> Option<(u16, u16)> {
    if r.len() < 11 || r[2] != 0x02 || r[3] != 0x00 || r[4] != vcp {
        return None;
    }
    // The reply's checksum covers every byte from the source on, starting from the virtual
    // host address 0x50 (DDC/CI 1.1 §4.4; MonitorControl checks it the same way).
    let c = r[..10].iter().fold(0x50, |a, b| a ^ b);
    if c != r[10] {
        return None;
    }
    let max = u16::from_be_bytes([r[6], r[7]]);
    let cur = u16::from_be_bytes([r[8], r[9]]);
    (max > 0).then_some((cur.min(max), max))
}

/// An EDID manufacturer id (`"DEL"`) as the 16-bit number CoreGraphics reports.
pub fn eisa_id(s: &str) -> Option<u32> {
    let b = s.as_bytes();
    if b.len() != 3 || !b.iter().all(u8::is_ascii_uppercase) {
        return None;
    }
    let l = |c: u8| (c - b'@') as u32;
    Some((l(b[0]) << 10) | (l(b[1]) << 5) | l(b[2]))
}

/// What identifies a monitor on either side.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ident {
    pub vendor: u32,
    pub model: u32,
    /// 0 when unknown.
    pub serial: u32,
}

/// Pairs each I²C service (by index, with its EDID numbers when known) to a display id:
/// same vendor and model (and serial when both know it), each used once. With one external
/// display and one service left over, they're paired even without numbers.
pub fn pair(services: &[Option<Ident>], displays: &[(u32, Ident)]) -> Vec<(usize, u32)> {
    let mut out: Vec<(usize, u32)> = vec![];
    let used = |out: &Vec<(usize, u32)>, id: u32| out.iter().any(|&(_, d)| d == id);
    for (i, s) in services.iter().enumerate() {
        let Some(s) = s else { continue };
        let hit = displays.iter().find(|(id, d)| {
            !used(&out, *id)
                && d.vendor == s.vendor
                && d.model == s.model
                && (s.serial == 0 || d.serial == 0 || d.serial == s.serial)
        });
        if let Some(&(id, _)) = hit {
            out.push((i, id));
        }
    }
    let free_s: Vec<usize> = (0..services.len())
        .filter(|i| !out.iter().any(|&(s, _)| s == *i))
        .collect();
    let free_d: Vec<u32> = displays
        .iter()
        .map(|&(id, _)| id)
        .filter(|&id| !used(&out, id))
        .collect();
    if let ([s], [d]) = (free_s.as_slice(), free_d.as_slice()) {
        out.push((*s, *d));
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn set_and_get_packets() {
        // m1ddc's brightness 50: 84 03 10 00 32, checksum 6E^51^84^03^10^00^32.
        let p = set_vcp(VCP_BRIGHTNESS, 50);
        assert_eq!(&p[..5], &[0x84, 0x03, 0x10, 0x00, 0x32]);
        assert_eq!(
            p[5],
            0x6E ^ 0x51 ^ 0x84 ^ 0x03 ^ 0x10 ^ 0x32,
            "the 0x00 byte drops out"
        );
        assert_eq!(set_vcp(VCP_BRIGHTNESS, 0x0123)[3..5], [0x01, 0x23]);
        let g = get_vcp(VCP_BRIGHTNESS);
        assert_eq!(g, [0x82, 0x01, 0x10, 0x6E ^ 0x51 ^ 0x82 ^ 0x01 ^ 0x10]);
    }

    fn reply(vcp: u8, max: u16, cur: u16) -> [u8; 11] {
        let [mh, ml] = max.to_be_bytes();
        let [ch, cl] = cur.to_be_bytes();
        let mut r = [0x6E, 0x88, 0x02, 0x00, vcp, 0x00, mh, ml, ch, cl, 0];
        r[10] = r[..10].iter().fold(0x50, |a, b| a ^ b);
        r
    }

    #[test]
    fn replies_are_checked() {
        assert_eq!(
            parse_vcp_reply(VCP_BRIGHTNESS, &reply(0x10, 100, 42)),
            Some((42, 100))
        );
        let mut bad = reply(0x10, 100, 42);
        bad[9] ^= 1;
        assert_eq!(parse_vcp_reply(VCP_BRIGHTNESS, &bad), None, "checksum");
        assert_eq!(parse_vcp_reply(VCP_BRIGHTNESS, &reply(0x12, 100, 42)), None);
        let mut unsupported = reply(0x10, 100, 42);
        unsupported[3] = 0x01;
        assert_eq!(parse_vcp_reply(VCP_BRIGHTNESS, &unsupported), None);
        assert_eq!(parse_vcp_reply(VCP_BRIGHTNESS, &reply(0x10, 0, 0)), None);
        assert_eq!(parse_vcp_reply(VCP_BRIGHTNESS, &[0x6E, 0x88]), None);
    }

    #[test]
    fn eisa_ids() {
        // Dell's "DEL" is 0x10AC, which CGDisplayVendorNumber reports for Dell monitors.
        assert_eq!(eisa_id("DEL"), Some(0x10AC));
        assert_eq!(eisa_id("APP"), Some(0x0610));
        assert_eq!(eisa_id("del"), None);
        assert_eq!(eisa_id("DELL"), None);
    }

    #[test]
    fn pairing() {
        let dell = Ident {
            vendor: 0x10AC,
            model: 0xA0F2,
            serial: 7,
        };
        let lg = Ident {
            vendor: 0x1E6D,
            model: 0x5B09,
            serial: 0,
        };
        let displays = [(2, dell), (3, lg)];
        assert_eq!(
            pair(&[Some(lg), Some(dell)], &displays),
            vec![(0, 3), (1, 2)]
        );
        // Two identical monitors: serials tell them apart.
        let dell2 = Ident { serial: 9, ..dell };
        assert_eq!(
            pair(&[Some(dell2), Some(dell)], &[(2, dell), (4, dell2)]),
            vec![(0, 4), (1, 2)]
        );
        // Unknown numbers on one service and one display left: paired anyway.
        assert_eq!(pair(&[None], &[(5, lg)]), vec![(0, 5)]);
        // Two unknowns and two displays: no guessing.
        assert_eq!(pair(&[None, None], &displays), vec![]);
    }
}
