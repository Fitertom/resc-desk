//! Networking through NetworkManager over our D-Bus client (dbus.rs): Wi-Fi on/off, the
//! networks around with their signal, connect (a saved profile, an open network, or a
//! password for WPA/WPA3-Personal), disconnect; whether a cable is plugged in.

use crate::dbus::{dict, Bus, Val};
use std::io::Result;

const NM: &str = "org.freedesktop.NetworkManager";
const NM_PATH: &str = "/org/freedesktop/NetworkManager";
const DEV: &str = "org.freedesktop.NetworkManager.Device";
const WIFI: &str = "org.freedesktop.NetworkManager.Device.Wireless";
const AP: &str = "org.freedesktop.NetworkManager.AccessPoint";
const SETTINGS: &str = "org.freedesktop.NetworkManager.Settings";
const SETTINGS_PATH: &str = "/org/freedesktop/NetworkManager/Settings";
const CONN: &str = "org.freedesktop.NetworkManager.Settings.Connection";

/// NM_DEVICE_STATE_*.
pub const DEV_ACTIVATED: u32 = 100;
pub const DEV_FAILED: u32 = 120;
pub const DEV_DISCONNECTED: u32 = 30;

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Ap {
    pub path: String,
    pub ssid: String,
    /// 0–100.
    pub strength: u8,
    pub secure: bool,
    /// WPA3 only (SAE, no PSK).
    pub sae: bool,
    /// 802.1X (enterprise): not ours to connect.
    pub enterprise: bool,
    pub active: bool,
    pub saved: bool,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Net {
    /// NetworkManager answers.
    pub available: bool,
    pub wifi_enabled: bool,
    /// The Wi-Fi device (D-Bus path), its state.
    pub wifi_dev: Option<String>,
    pub wifi_state: u32,
    /// An Ethernet device is connected.
    pub wired: bool,
    pub aps: Vec<Ap>,
}

impl Net {
    pub fn active(&self) -> Option<&Ap> {
        self.aps.iter().find(|a| a.active)
    }
    /// The Wi-Fi device is connecting (prepare … secondaries).
    pub fn connecting(&self) -> bool {
        (40..DEV_ACTIVATED).contains(&self.wifi_state)
    }
}

fn ssid_of(v: &Val) -> String {
    String::from_utf8_lossy(&v.bytes()).into_owned()
}

/// Saved Wi-Fi profiles: (SSID, connection path).
pub fn saved(bus: &mut Bus) -> Result<Vec<(String, String)>> {
    let list = bus.call(NM, SETTINGS_PATH, SETTINGS, "ListConnections", &[])?;
    let mut out = Vec::new();
    for c in list.first().map(|v| v.array().to_vec()).unwrap_or_default() {
        let Some(path) = c.str() else { continue };
        let Ok(s) = bus.call(NM, path, CONN, "GetSettings", &[]) else { continue };
        let Some(wifi) = s.first().and_then(|s| s.get("802-11-wireless")) else { continue };
        // (Our own hotspot is no network to join.)
        if wifi.get("mode").and_then(|v| v.str()) == Some("ap") {
            continue;
        }
        if let Some(ssid) = wifi.get("ssid") {
            out.push((ssid_of(ssid), path.to_string()));
        }
    }
    Ok(out)
}

/// Everything the tray shows. `with_saved`: every network around and which have a profile
/// (calls per network and per profile: only while the flyout is open); else only the one
/// connected to (the tray's icon).
pub fn state(bus: &mut Bus, with_saved: bool) -> Result<Net> {
    let mut n = Net { available: true, ..Default::default() };
    n.wifi_enabled = bus.prop(NM, NM_PATH, NM, "WirelessEnabled")?.bool().unwrap_or(false);
    let devs = bus.call(NM, NM_PATH, NM, "GetDevices", &[])?;
    for d in devs.first().map(|v| v.array().to_vec()).unwrap_or_default() {
        let Some(path) = d.str() else { continue };
        let p = bus.props(NM, path, DEV)?;
        let ty = p.get("DeviceType").and_then(|v| v.u32()).unwrap_or(0);
        let st = p.get("State").and_then(|v| v.u32()).unwrap_or(0);
        match ty {
            1 if st == DEV_ACTIVATED => n.wired = true,
            2 if n.wifi_dev.is_none() => {
                n.wifi_dev = Some(path.to_string());
                n.wifi_state = st;
            }
            _ => {}
        }
    }
    let Some(dev) = n.wifi_dev.clone() else { return Ok(n) };
    let active = bus.prop(NM, &dev, WIFI, "ActiveAccessPoint")?.str().unwrap_or("/").to_string();
    let paths: Vec<String> = if with_saved {
        let aps = bus.call(NM, &dev, WIFI, "GetAllAccessPoints", &[])?;
        aps.first().map(|v| v.array().iter().filter_map(|a| a.str().map(str::to_string)).collect()).unwrap_or_default()
    } else if active != "/" {
        vec![active.clone()]
    } else {
        Vec::new()
    };
    let saved = if with_saved { saved(bus).unwrap_or_default() } else { Vec::new() };
    for path in &paths {
        let path = path.as_str();
        let Ok(p) = bus.props(NM, path, AP) else { continue };
        let ssid = p.get("Ssid").map(ssid_of).unwrap_or_default();
        if ssid.is_empty() {
            continue;
        }
        let flags = p.get("Flags").and_then(|v| v.u32()).unwrap_or(0);
        let wpa = p.get("WpaFlags").and_then(|v| v.u32()).unwrap_or(0);
        let rsn = p.get("RsnFlags").and_then(|v| v.u32()).unwrap_or(0);
        let key = wpa | rsn;
        let ap = Ap {
            path: path.to_string(),
            strength: p.get("Strength").and_then(|v| v.u32()).unwrap_or(0) as u8,
            secure: flags & 1 != 0 || key != 0,
            sae: key & 0x400 != 0 && key & 0x100 == 0,
            enterprise: key & 0x200 != 0,
            active: path == active,
            saved: saved.iter().any(|(s, _)| *s == ssid),
            ssid,
        };
        // One row per network: the active access point, else the strongest.
        match n.aps.iter_mut().find(|x| x.ssid == ap.ssid) {
            Some(x) => {
                if ap.active || (!x.active && ap.strength > x.strength) {
                    let saved = x.saved;
                    *x = ap;
                    x.saved |= saved;
                }
            }
            None => n.aps.push(ap),
        }
    }
    n.aps.sort_by(|a, b| b.active.cmp(&a.active).then(b.strength.cmp(&a.strength)));
    Ok(n)
}

pub fn set_wifi(bus: &mut Bus, on: bool) -> Result<()> {
    bus.set_prop(NM, NM_PATH, NM, "WirelessEnabled", Val::B(on))
}

pub fn scan(bus: &mut Bus, dev: &str) -> Result<()> {
    bus.call(NM, dev, WIFI, "RequestScan", &[dict(vec![])]).map(|_| ())
}

pub fn disconnect(bus: &mut Bus, dev: &str) -> Result<()> {
    bus.call(NM, dev, DEV, "Disconnect", &[]).map(|_| ())
}

/// Connects to `ap`: its saved profile, or a new one (with `password` for a secured
/// network; a wrong old profile is replaced when a password is given).
pub fn connect(bus: &mut Bus, dev: &str, ap: &Ap, password: Option<&str>) -> Result<()> {
    let profiles = saved(bus).unwrap_or_default();
    let mine: Vec<&String> = profiles.iter().filter(|(s, _)| *s == ap.ssid).map(|(_, p)| p).collect();
    if password.is_none() {
        if let Some(p) = mine.first() {
            let args = [Val::O((*p).clone()), Val::O(dev.into()), Val::O(ap.path.clone())];
            return bus.call(NM, NM_PATH, NM, "ActivateConnection", &args).map(|_| ());
        }
    } else {
        for p in mine {
            let _ = bus.call(NM, p, CONN, "Delete", &[]);
        }
    }
    let mut groups = Vec::new();
    if let Some(pw) = password {
        let key = if ap.sae { "sae" } else { "wpa-psk" };
        groups.push(Val::E(Box::new(Val::S("802-11-wireless-security".into())), Box::new(dict(vec![("key-mgmt", Val::S(key.into())), ("psk", Val::S(pw.into()))]))));
    }
    let settings = Val::A("{sa{sv}}".into(), groups);
    bus.call(NM, NM_PATH, NM, "AddAndActivateConnection", &[settings, Val::O(dev.into()), Val::O(ap.path.clone())]).map(|_| ())
}

// ------------------------------------------------------------------ hotspot

/// The hotspot's profile in NetworkManager (its `connection.id`): kept between sessions.
pub const HOTSPOT_ID: &str = "resc-desk hotspot";
const ACTIVE: &str = "org.freedesktop.NetworkManager.Connection.Active";

/// «Режим модема»: this computer's Wi-Fi as an access point the others join (a VR headset),
/// sharing its connection (NetworkManager's `ipv4.method shared`: DHCP and NAT).
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Hotspot {
    pub ssid: String,
    pub psk: String,
    /// 5 GHz (`band a`), else 2.4 GHz (`band bg`).
    pub band5: bool,
    /// Its profile (D-Bus path) and its uuid, if there is one yet.
    pub profile: Option<String>,
    pub uuid: String,
    /// The channel it is set to.
    pub channel: u32,
    /// Up now: its active connection (D-Bus path), and the state (NM_ACTIVE_CONNECTION_STATE_*:
    /// 1 activating, 2 activated).
    pub active: Option<(String, u32)>,
    /// There is a Wi-Fi device to make it with.
    pub wifi_dev: Option<String>,
}

/// The hotspot's profile and whether it is up.
pub fn hotspot(bus: &mut Bus) -> Result<Hotspot> {
    let mut h = Hotspot { ssid: "resc-desk".into(), ..Default::default() };
    let devs = bus.call(NM, NM_PATH, NM, "GetDevices", &[])?;
    for d in devs.first().map(|v| v.array().to_vec()).unwrap_or_default() {
        let Some(path) = d.str() else { continue };
        if bus.prop(NM, path, DEV, "DeviceType")?.u32() == Some(2) {
            h.wifi_dev = Some(path.to_string());
            break;
        }
    }
    let list = bus.call(NM, SETTINGS_PATH, SETTINGS, "ListConnections", &[])?;
    for c in list.first().map(|v| v.array().to_vec()).unwrap_or_default() {
        let Some(path) = c.str() else { continue };
        let Ok(s) = bus.call(NM, path, CONN, "GetSettings", &[]) else { continue };
        let Some(s) = s.first() else { continue };
        if s.get("connection").and_then(|c| c.get("id")).and_then(|v| v.str()) != Some(HOTSPOT_ID) {
            continue;
        }
        h.uuid = s.get("connection").and_then(|c| c.get("uuid")).and_then(|v| v.str()).unwrap_or_default().to_string();
        if let Some(w) = s.get("802-11-wireless") {
            if let Some(ssid) = w.get("ssid") {
                h.ssid = ssid_of(ssid);
            }
            h.band5 = w.get("band").and_then(|v| v.str()) == Some("a");
            h.channel = w.get("channel").and_then(|v| v.u32()).unwrap_or(0);
        }
        if let Ok(sec) = bus.call(NM, path, CONN, "GetSecrets", &[Val::S("802-11-wireless-security".into())]) {
            if let Some(psk) = sec.first().and_then(|s| s.get("802-11-wireless-security")).and_then(|w| w.get("psk")).and_then(|v| v.str()) {
                h.psk = psk.to_string();
            }
        }
        h.profile = Some(path.to_string());
        break;
    }
    if let Some(profile) = &h.profile {
        let act = bus.prop(NM, NM_PATH, NM, "ActiveConnections")?;
        for a in act.array() {
            let Some(path) = a.str() else { continue };
            if bus.prop(NM, path, ACTIVE, "Connection").ok().and_then(|v| v.str().map(str::to_string)).as_deref() == Some(profile.as_str()) {
                let st = bus.prop(NM, path, ACTIVE, "State").ok().and_then(|v| v.u32()).unwrap_or(0);
                h.active = Some((path.to_string(), st));
            }
        }
    }
    Ok(h)
}

fn hotspot_settings(ssid: &str, psk: &str, band5: bool, channel: u32, uuid: &str) -> Val {
    let group = |name: &str, d: Val| Val::E(Box::new(Val::S(name.into())), Box::new(d));
    let strs = |v: &[&str]| Val::A("s".into(), v.iter().map(|s| Val::S(s.to_string())).collect());
    Val::A(
        "{sa{sv}}".into(),
        vec![
            group("connection", {
                let mut c = vec![("id", Val::S(HOTSPOT_ID.into())), ("type", Val::S("802-11-wireless".into())), ("autoconnect", Val::B(false))];
                if !uuid.is_empty() {
                    c.push(("uuid", Val::S(uuid.into())));
                }
                dict(c)
            }),
            group(
                "802-11-wireless",
                dict(vec![
                    ("ssid", Val::A("y".into(), ssid.bytes().map(Val::Y).collect())),
                    ("mode", Val::S("ap".into())),
                    ("band", Val::S(if band5 { "a" } else { "bg" }.into())),
                    // One the card may send on (nl80211.rs): left to NetworkManager, a
                    // forbidden one is picked and it never comes up.
                    ("channel", Val::U32(channel)),
                ]),
            ),
            // WPA2 (AES): what every headset and phone joins.
            group(
                "802-11-wireless-security",
                dict(vec![("key-mgmt", Val::S("wpa-psk".into())), ("psk", Val::S(psk.into())), ("proto", strs(&["rsn"])), ("pairwise", strs(&["ccmp"])), ("group", strs(&["ccmp"]))]),
            ),
            group("ipv4", dict(vec![("method", Val::S("shared".into()))])),
            group("ipv6", dict(vec![("method", Val::S("ignore".into()))])),
        ],
    )
}

/// Sets the hotspot's name, password and band (its profile made or changed), and turns it on
/// or off. Already up and changed: brought up again with the new settings.
pub fn set_hotspot(bus: &mut Bus, ssid: &str, psk: &str, band5: bool, on: bool) -> Result<()> {
    let h = hotspot(bus)?;
    // A channel the card may start an access point on now (nl80211.rs), asked each time.
    let channel = match crate::nl80211::ap_channel(band5) {
        Some(c) => c,
        None if band5 => return Err(std::io::Error::other("адаптер не разрешает раздачу ни на одном канале 5 ГГц — выберите 2,4 ГГц")),
        None => 0,
    };
    let settings = hotspot_settings(ssid, psk, band5, channel, &h.uuid);
    let changed = h.ssid != ssid || h.psk != psk || h.band5 != band5 || h.channel != channel;
    let profile = match &h.profile {
        Some(p) => {
            if changed {
                bus.call(NM, p, CONN, "Update", &[settings])?;
            }
            p.clone()
        }
        None => {
            let r = bus.call(NM, SETTINGS_PATH, SETTINGS, "AddConnection", &[settings])?;
            r.first().and_then(|v| v.str()).map(str::to_string).ok_or_else(|| std::io::Error::other("NetworkManager gave no profile"))?
        }
    };
    if let Some((a, _)) = &h.active {
        if !on || changed {
            bus.call(NM, NM_PATH, NM, "DeactivateConnection", &[Val::O(a.clone())])?;
        }
        if on && !changed {
            return Ok(());
        }
    }
    if on {
        let dev = h.wifi_dev.ok_or_else(|| std::io::Error::other("нет Wi-Fi адаптера"))?;
        bus.call(NM, NM_PATH, NM, "ActivateConnection", &[Val::O(profile), Val::O(dev), Val::O("/".into())])?;
    }
    Ok(())
}

/// What NetworkManager needs to share the connection: dnsmasq (DHCP and DNS for those who
/// join). None: there; else what to do.
pub fn hotspot_missing() -> Option<&'static str> {
    let found = ["/usr/bin/dnsmasq", "/usr/sbin/dnsmasq", "/bin/dnsmasq", "/sbin/dnsmasq"].iter().any(|p| std::path::Path::new(p).exists());
    (!found).then_some("Для раздачи нужен dnsmasq (адреса для подключившихся): sudo pacman -S dnsmasq")
}
