//! What the Wi-Fi card may do where, from the kernel (nl80211 over generic netlink, no `iw`):
//! each channel and whether this computer may start sending on it. An access point (the
//! hotspot, net.rs) needs a channel without NO_IR: Intel cards set their own rules (LAR) and
//! forbid most of 5 GHz until they hear a country from other access points, often all but
//! 149–165; NetworkManager left to itself picks a forbidden one and the hotspot never comes
//! up.

use std::io::{Read, Result, Write};

const NLMSG_ERROR: u16 = 2;
const NLMSG_DONE: u16 = 3;
const GENL_ID_CTRL: u16 = 0x10;
const CTRL_CMD_GETFAMILY: u8 = 3;
const CTRL_ATTR_FAMILY_ID: u16 = 1;
const CTRL_ATTR_FAMILY_NAME: u16 = 2;
const NLM_F_REQUEST: u16 = 1;
const NLM_F_ACK: u16 = 4;
const NLM_F_DUMP: u16 = 0x300;
const NL80211_CMD_GET_WIPHY: u8 = 1;
const NL80211_ATTR_WIPHY_BANDS: u16 = 22;
const NL80211_ATTR_SPLIT_WIPHY_DUMP: u16 = 174;
const NL80211_BAND_ATTR_FREQS: u16 = 1;
const FREQ: u16 = 1;
const FREQ_DISABLED: u16 = 2;
const FREQ_NO_IR: u16 = 3;
const FREQ_RADAR: u16 = 5;

/// A channel of the card's: its frequency (MHz) and whether an access point may use it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chan {
    pub mhz: u32,
    pub ap: bool,
}

impl Chan {
    /// The channel's number (2.4 and 5 GHz).
    pub fn number(&self) -> u32 {
        match self.mhz {
            2484 => 14,
            f if f < 2484 => (f - 2407) / 5,
            f => (f - 5000) / 5,
        }
    }
}

fn attr(t: u16, data: &[u8]) -> Vec<u8> {
    let l = 4 + data.len();
    let mut v = Vec::with_capacity((l + 3) & !3);
    v.extend_from_slice(&(l as u16).to_ne_bytes());
    v.extend_from_slice(&t.to_ne_bytes());
    v.extend_from_slice(data);
    v.resize((l + 3) & !3, 0);
    v
}

/// The attributes in `b`: (type without the nested/byte-order bits, payload).
fn attrs(b: &[u8]) -> Vec<(u16, &[u8])> {
    let mut out = Vec::new();
    let mut off = 0;
    while off + 4 <= b.len() {
        let l = u16::from_ne_bytes([b[off], b[off + 1]]) as usize;
        let t = u16::from_ne_bytes([b[off + 2], b[off + 3]]) & 0x3fff;
        if l < 4 || off + l > b.len() {
            break;
        }
        out.push((t, &b[off + 4..off + l]));
        off += (l + 3) & !3;
    }
    out
}

struct Sock {
    f: std::fs::File,
    seq: u32,
}

impl Sock {
    fn send(&mut self, family: u16, cmd: u8, flags: u16, body: &[u8]) -> Result<()> {
        self.seq += 1;
        let len = 16 + 4 + body.len();
        let mut m = Vec::with_capacity(len);
        m.extend_from_slice(&(len as u32).to_ne_bytes());
        m.extend_from_slice(&family.to_ne_bytes());
        m.extend_from_slice(&flags.to_ne_bytes());
        m.extend_from_slice(&self.seq.to_ne_bytes());
        m.extend_from_slice(&0u32.to_ne_bytes());
        m.extend_from_slice(&[cmd, 1, 0, 0]);
        m.extend_from_slice(body);
        self.f.write_all(&m)
    }

    /// Every message's attributes up to the end of the answer.
    fn answers(&mut self) -> Result<Vec<Vec<u8>>> {
        let mut out = Vec::new();
        let mut buf = vec![0u8; 1 << 16];
        loop {
            let n = self.f.read(&mut buf)?;
            let mut off = 0;
            while off + 16 <= n {
                let l = u32::from_ne_bytes(buf[off..off + 4].try_into().unwrap()) as usize;
                let t = u16::from_ne_bytes([buf[off + 4], buf[off + 5]]);
                if l < 16 || off + l > n {
                    return Ok(out);
                }
                match t {
                    NLMSG_DONE => return Ok(out),
                    NLMSG_ERROR => {
                        let e = i32::from_ne_bytes(buf[off + 16..off + 20].try_into().unwrap());
                        if e != 0 {
                            return Err(std::io::Error::from_raw_os_error(-e));
                        }
                        return Ok(out);
                    }
                    _ if l >= 20 => out.push(buf[off + 20..off + l].to_vec()),
                    _ => {}
                }
                off += (l + 3) & !3;
            }
        }
    }
}

/// The channels of the (first) Wi-Fi card.
pub fn channels() -> Result<Vec<Chan>> {
    let mut s = Sock { f: std::fs::File::from(sys::genl_socket()?), seq: 0 };
    s.send(GENL_ID_CTRL, CTRL_CMD_GETFAMILY, NLM_F_REQUEST | NLM_F_ACK, &attr(CTRL_ATTR_FAMILY_NAME, b"nl80211\0"))?;
    let fam = s
        .answers()?
        .iter()
        .flat_map(|m| attrs(m).into_iter().filter(|(t, _)| *t == CTRL_ATTR_FAMILY_ID).map(|(_, v)| u16::from_ne_bytes([v[0], v[1]])).collect::<Vec<_>>())
        .next()
        .ok_or_else(|| std::io::Error::other("no nl80211"))?;
    s.send(fam, NL80211_CMD_GET_WIPHY, NLM_F_REQUEST | NLM_F_DUMP, &attr(NL80211_ATTR_SPLIT_WIPHY_DUMP, &[]))?;
    let mut out: Vec<Chan> = Vec::new();
    for m in s.answers()? {
        for (_, bands) in attrs(&m).into_iter().filter(|(t, _)| *t == NL80211_ATTR_WIPHY_BANDS) {
            for (_, band) in attrs(bands) {
                for (_, freqs) in attrs(band).into_iter().filter(|(t, _)| *t == NL80211_BAND_ATTR_FREQS) {
                    for (_, f) in attrs(freqs) {
                        let a = attrs(f);
                        let Some(mhz) = a.iter().find(|(t, v)| *t == FREQ && v.len() >= 4).map(|(_, v)| u32::from_ne_bytes(v[..4].try_into().unwrap())) else { continue };
                        let bad = a.iter().any(|(t, _)| matches!(*t, FREQ_DISABLED | FREQ_NO_IR | FREQ_RADAR));
                        if !out.iter().any(|c| c.mhz == mhz) {
                            out.push(Chan { mhz, ap: !bad });
                        }
                    }
                }
            }
        }
    }
    out.sort_by_key(|c| c.mhz);
    Ok(out)
}

/// The channel an access point goes on: on 5 GHz the first allowed of 149, 153, 157, 161,
/// 36, 40, 44, 48, then any; on 2.4 GHz 6, 1 or 11 (every device sees them; 12 and 13 not
/// everywhere). None: none allowed (or the card could not be asked).
pub fn ap_channel(band5: bool) -> Option<u32> {
    let chans = channels().ok()?;
    let ok: Vec<u32> = chans.iter().filter(|c| c.ap && (c.mhz > 5000) == band5).map(|c| c.number()).collect();
    let prefer: &[u32] = if band5 { &[149, 153, 157, 161, 36, 40, 44, 48] } else { &[6, 1, 11] };
    prefer.iter().copied().find(|n| ok.contains(n)).or_else(|| ok.first().copied())
}
