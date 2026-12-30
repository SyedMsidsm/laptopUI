//! The laptop itself: sound, brightness, Wi-Fi, Bluetooth, battery, load and the keyboard language.
//! Slow questions run on their own thread, so the strip never waits for them.
use crate::{
    apps::wide,
    switches::{self, Spot, Voice},
};
use std::{
    sync::mpsc::*,
    thread,
    time::{Duration, Instant},
};
use windows::{
    Devices::{Bluetooth::*, Enumeration::*, Radios::*},
    Win32::{
        Devices::FunctionDiscovery::PKEY_Device_FriendlyName,
        Foundation::*,
        Media::{
            Audio::{Endpoints::*, *},
            KernelStreaming::*,
        },
        NetworkManagement::{
            IpHelper::*,
            Ndis::{IfOperStatusUp, NdisPhysicalMediumBluetooth},
            WiFi::*,
        },
        System::{
            Com::*, Power::*, SystemInformation::*, Threading::GetSystemTimes, Variant::*, Wmi::*,
        },
        UI::{Input::KeyboardAndMouse::*, Magnification::*, WindowsAndMessaging::*},
    },
    core::*,
};

#[derive(Clone, PartialEq, Debug)]
pub struct Out {
    pub id: String,
    pub name: String,
    pub kind: u32,
    pub used: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Net {
    pub name: String,
    pub known: bool,
    pub lock: bool,
    pub used: bool,
    profile: String,
    auth: i32,
    plain: bool,
}
#[derive(Clone, PartialEq, Debug)]
pub struct Device {
    pub name: String,
    pub on: bool,
    pub kind: u32,
    pub sound: bool,
}
/// What the panels show. `None`: this laptop does not have it, or Windows does not say.
#[derive(Clone, Default, PartialEq, Debug)]
pub struct Sys {
    pub bright: Option<u8>,
    pub outs: Vec<Out>,
    pub wifi: Option<bool>,
    pub net: Option<String>,
    /// The internet comes through a cable.
    pub wired: bool,
    pub nets: Vec<Net>,
    pub hidden: bool,
    pub joining: Option<String>,
    pub refused: Option<String>,
    pub blue: Option<bool>,
    pub devices: Vec<Device>,
    pub mics: Vec<Out>,
    pub voices: Vec<Voice>,
    pub saver: Option<bool>,
    pub spot: Option<Spot>,
    pub helpers: [bool; 3],
    /// Who uses the microphone, and who the camera.
    pub using: [Vec<String>; 2],
}
pub enum Ask {
    Look(bool),
    Who,
    Bright(u8),
    Output(String),
    Wifi(bool),
    Blue(bool),
    Fly(bool, bool),
    Join(Net, String),
    Leave,
    Sound(String, bool),
    Loud(String, u8),
    /// Mutes one app, or not.
    Hush(String, bool),
    Saver(bool),
    Spot(bool),
}

pub struct Helper {
    ask: Sender<Ask>,
    pub news: Receiver<Sys>,
}
impl Helper {
    /// `tell`: the window that gets `message` when there is something new.
    pub fn new(tell: HWND, message: u32) -> Helper {
        let ((ask, asked), (say, news)) = (channel(), channel());
        let h = tell.0 as isize;
        thread::spawn(move || work(asked, say, h, message));
        Helper { ask, news }
    }
    pub fn ask(&self, a: Ask) {
        let _ = self.ask.send(a);
    }
}
fn work(asked: Receiver<Ask>, say: Sender<Sys>, tell: isize, message: u32) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let _ = CoInitializeSecurity(
            None,
            -1,
            None,
            None,
            RPC_C_AUTHN_LEVEL_DEFAULT,
            RPC_C_IMP_LEVEL_IMPERSONATE,
            None,
            EOAC_NONE,
            None,
        );
    }
    let mut s = Sys::default();
    let (mut wifi, mut light) = (Wifi::new(), Light::new().ok());
    let (began, mut tried) = (Instant::now(), Instant::now());
    let post = |s: &Sys| {
        let _ = say.send(s.clone());
        let _ = unsafe { PostMessageW(Some(HWND(tell as *mut _)), message, WPARAM(0), LPARAM(0)) };
    };
    while let Ok(a) = asked.recv() {
        // Windows' own service may have started again, and then the old line to it is dead.
        wifi = wifi.filter(|w| Wifi::cards(w.h).contains(&w.card));
        // Right after you sign in, Windows may not have these ready yet. Later once a minute is enough.
        let missing = wifi.is_none() || light.is_none();
        if missing && (began.elapsed().as_secs() < 120 || tried.elapsed().as_secs() >= 60) {
            tried = Instant::now();
            wifi = wifi.or_else(Wifi::new);
            light = light.or_else(|| Light::new().ok())
        }
        // A slider sends many values. Only the last one counts.
        let mut todo = vec![a];
        while let Ok(b) = asked.try_recv() {
            let same = match (&b, todo.last()) {
                (Ask::Bright(_), Some(Ask::Bright(_))) => true,
                (Ask::Loud(a, _), Some(Ask::Loud(b, _))) => a == b,
                _ => false,
            };
            if same {
                todo.pop();
            }
            todo.push(b)
        }
        for a in todo {
            let mut full = true;
            match a {
                Ask::Look(all) => full = all,
                Ask::Who => {
                    let new = switches::users();
                    if new != s.using {
                        s.using = new;
                        post(&s)
                    }
                    continue;
                }
                Ask::Bright(v) => {
                    if let Some(l) = &light {
                        let _ = l.set(v);
                    }
                    s.bright = s.bright.map(|_| v);
                    continue;
                }
                Ask::Loud(file, v) => {
                    switches::loud(&file, v);
                    if let Some(x) = s.voices.iter_mut().find(|x| x.file == file) {
                        x.v = v
                    }
                    continue;
                }
                Ask::Hush(file, on) => {
                    switches::hush(&file, on);
                    if let Some(x) = s.voices.iter_mut().find(|x| x.file == file) {
                        x.mute = on
                    }
                    continue;
                }
                Ask::Saver(on) => {
                    let _ = if on {
                        switches::save_power()
                    } else {
                        switches::saver_back()
                    };
                    settle(|| switches::saver() == Some(on))
                }
                Ask::Spot(on) => {
                    switches::share(on);
                }
                Ask::Output(id) => {
                    let _ = use_output(&id);
                }
                Ask::Wifi(on) => {
                    s.refused = None;
                    let _ = radio(RadioKind::WiFi, on);
                    settle(|| radio_on(RadioKind::WiFi) == Some(on));
                }
                Ask::Blue(on) => {
                    let _ = radio(RadioKind::Bluetooth, on);
                    settle(|| radio_on(RadioKind::Bluetooth) == Some(on));
                }
                Ask::Fly(w, b) => {
                    let _ = radio(RadioKind::WiFi, w);
                    let _ = radio(RadioKind::Bluetooth, b);
                    settle(|| radio_on(RadioKind::WiFi) != Some(!w));
                }
                Ask::Leave => {
                    if let Some(w) = &wifi {
                        w.leave()
                    }
                }
                Ask::Join(n, key) => {
                    s.refused = None;
                    s.joining = Some(n.name.clone());
                    s.net = None;
                    post(&s);
                    let ok = wifi.as_ref().is_some_and(|w| w.join(&n, &key));
                    s.joining = None;
                    if !ok {
                        s.refused = Some(n.name)
                    }
                }
                Ask::Sound(name, on) => {
                    let _ = bluetooth_sound(&name, on);
                    thread::sleep(Duration::from_millis(900));
                }
            }
            s.wifi = radio_on(RadioKind::WiFi);
            s.blue = radio_on(RadioKind::Bluetooth);
            s.wired = wired();
            s.net = wifi
                .as_ref()
                .and_then(Wifi::current)
                .or_else(|| network_name(s.wifi).filter(|_| !s.wired));
            s.saver = switches::saver();
            s.helpers = switches::helpers();
            if full {
                s.bright = light.as_ref().and_then(|l| l.get().ok());
                if s.bright.is_none() {
                    light = None
                }
                s.outs = ends(eRender).unwrap_or_default();
                s.mics = ends(eCapture).unwrap_or_default();
                s.voices = switches::voices();
                s.spot = switches::spot();
                s.devices = if s.blue == Some(true) {
                    devices().unwrap_or_default()
                } else {
                    vec![]
                };
                if let Some(w) = &wifi {
                    (s.nets, s.hidden) = w.list()
                }
            }
            post(&s);
        }
    }
}
fn settle(done: impl Fn() -> bool) {
    let t = Instant::now();
    while !done() && t.elapsed().as_secs() < 4 {
        thread::sleep(Duration::from_millis(100))
    }
}

// Sound
pub struct Sound(IAudioEndpointVolume);
fn sounds() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}
impl Sound {
    pub fn output() -> Option<Sound> {
        Self::of(eRender)
    }
    pub fn microphone() -> Option<Sound> {
        Self::of(eCapture)
    }
    fn of(f: EDataFlow) -> Option<Sound> {
        unsafe {
            Some(Sound(
                sounds()
                    .ok()?
                    .GetDefaultAudioEndpoint(f, eConsole)
                    .ok()?
                    .Activate(CLSCTX_ALL, None)
                    .ok()?,
            ))
        }
    }
    pub fn level(&self) -> u8 {
        unsafe { (self.0.GetMasterVolumeLevelScalar().unwrap_or(0.0) * 100.0).round() as u8 }
    }
    pub fn set_level(&self, v: u8) {
        let _ = unsafe {
            self.0
                .SetMasterVolumeLevelScalar(v as f32 / 100.0, std::ptr::null())
        };
    }
    pub fn muted(&self) -> bool {
        unsafe { self.0.GetMute().is_ok_and(|m| m.as_bool()) }
    }
    pub fn mute(&self, m: bool) {
        let _ = unsafe { self.0.SetMute(m, std::ptr::null()) };
    }
}
fn text_of(d: &IMMDevice) -> String {
    unsafe {
        d.OpenPropertyStore(STGM_READ)
            .and_then(|p| p.GetValue(&PKEY_Device_FriendlyName))
            .map(|v| v.to_string())
            .unwrap_or_default()
    }
}
fn id_of(d: &IMMDevice) -> Result<String> {
    unsafe {
        let p = d.GetId()?;
        let s = p.to_string().unwrap_or_default();
        CoTaskMemFree(Some(p.0.cast()));
        Ok(s)
    }
}
/// The speakers or the microphones.
fn ends(way: EDataFlow) -> Result<Vec<Out>> {
    unsafe {
        let e = sounds()?;
        let used = e
            .GetDefaultAudioEndpoint(way, eConsole)
            .and_then(|d| id_of(&d))
            .unwrap_or_default();
        let all = e.EnumAudioEndpoints(way, DEVICE_STATE_ACTIVE)?;
        // One that is just going away must not hide the others.
        Ok((0..all.GetCount()?)
            .filter_map(|i| {
                let d = all.Item(i).ok()?;
                let id = id_of(&d).ok()?;
                let kind = d
                    .OpenPropertyStore(STGM_READ)
                    .and_then(|p| p.GetValue(&PKEY_AudioEndpoint_FormFactor))
                    .ok()
                    .and_then(|v| u32::try_from(&v).ok())
                    .unwrap_or(10);
                Some(Out {
                    used: id == used,
                    name: text_of(&d),
                    id,
                    kind,
                })
            })
            .collect())
    }
}
/// Windows has no official way to choose the output; this one is what every sound switcher uses.
#[interface("f8679f50-850a-41cf-9c72-430f290290c8")]
unsafe trait IPolicyConfig: IUnknown {
    fn a(&self) -> HRESULT;
    fn b(&self) -> HRESULT;
    fn c(&self) -> HRESULT;
    fn d(&self) -> HRESULT;
    fn e(&self) -> HRESULT;
    fn f(&self) -> HRESULT;
    fn g(&self) -> HRESULT;
    fn h(&self) -> HRESULT;
    fn i(&self) -> HRESULT;
    fn j(&self) -> HRESULT;
    fn set_default(&self, id: PCWSTR, role: i32) -> HRESULT;
}
fn use_output(id: &str) -> Result<()> {
    unsafe {
        let p: IPolicyConfig = CoCreateInstance(
            &GUID::from_u128(0x870af99c_171d_4f9e_af0d_e63df40c2bc9),
            None,
            CLSCTX_ALL,
        )?;
        let id = HSTRING::from(id);
        for role in 0..3 {
            p.set_default(PCWSTR(id.as_ptr()), role).ok()?
        }
        Ok(())
    }
}
/// One soft tone, so you hear which output you picked.
pub fn tone() {
    #[cfg(own_tone)]
    static TONE: &[u8] = include_bytes!("../assets/output-check.wav");
    #[cfg(not(own_tone))]
    static TONE: &[u8] = include_bytes!("../assets/tone.wav");
    let _ = unsafe {
        PlaySoundW(
            PCWSTR(TONE.as_ptr().cast()),
            None,
            SND_MEMORY | SND_ASYNC | SND_NODEFAULT,
        )
    };
}
/// Connects or disconnects Bluetooth headphones: the sound driver has a switch for that.
fn bluetooth_sound(name: &str, on: bool) -> Result<()> {
    unsafe {
        let all = sounds()?.EnumAudioEndpoints(
            eAll,
            DEVICE_STATE(DEVICE_STATE_ACTIVE.0 | DEVICE_STATE_UNPLUGGED.0),
        )?;
        let mut done = Err(Error::empty());
        for i in 0..all.GetCount()? {
            let d = all.Item(i)?;
            if !text_of(&d).contains(name) {
                continue;
            }
            let far = d
                .Activate::<IDeviceTopology>(CLSCTX_ALL, None)?
                .GetConnector(0)?
                .GetDeviceIdConnectedTo()?;
            let k: IKsControl = sounds()?
                .GetDevice(PCWSTR(far.0))?
                .Activate(CLSCTX_ALL, None)?;
            CoTaskMemFree(Some(far.0.cast()));
            let p = KSIDENTIFIER {
                Anonymous: KSIDENTIFIER_0 {
                    Anonymous: KSIDENTIFIER_0_0 {
                        Set: GUID::from_u128(0x7fa06c40_b8f6_4c7e_8556_e8c33a12e54d),
                        Id: !on as u32,
                        Flags: KSPROPERTY_TYPE_GET,
                    },
                },
            };
            let mut n = 0;
            if k.KsProperty(
                &p,
                size_of::<KSIDENTIFIER>() as u32,
                std::ptr::null_mut(),
                0,
                &mut n,
            )
            .is_ok()
            {
                done = Ok(())
            }
        }
        done
    }
}

// Radios
fn radios(k: RadioKind) -> Result<Vec<Radio>> {
    Ok(Radio::GetRadiosAsync()?
        .join()?
        .into_iter()
        .filter(|r| r.Kind() == Ok(k))
        .collect())
}
fn radio_on(k: RadioKind) -> Option<bool> {
    let r = radios(k).ok()?;
    (!r.is_empty()).then(|| r.iter().any(|r| r.State() == Ok(RadioState::On)))
}
fn radio(k: RadioKind, on: bool) -> Result<()> {
    for r in radios(k)? {
        r.SetStateAsync(if on { RadioState::On } else { RadioState::Off })?
            .join()?;
    }
    Ok(())
}
fn devices() -> Result<Vec<Device>> {
    let mut v: Vec<Device> = vec![];
    for d in DeviceInformation::FindAllAsyncAqsFilter(
        &BluetoothDevice::GetDeviceSelectorFromPairingState(true)?,
    )?
    .join()?
    {
        if let Ok(b) = BluetoothDevice::FromIdAsync(&d.Id()?).and_then(|a| a.join()) {
            let kind = b
                .ClassOfDevice()
                .and_then(|c| c.MajorClass())
                .map_or(0, |c| c.0 as u32);
            v.push(Device {
                name: d.Name()?.to_string(),
                on: b.ConnectionStatus()? == BluetoothConnectionStatus::Connected,
                kind,
                sound: kind == 4,
            })
        }
    }
    for d in DeviceInformation::FindAllAsyncAqsFilter(
        &BluetoothLEDevice::GetDeviceSelectorFromPairingState(true)?,
    )?
    .join()?
    {
        if let Ok(b) = BluetoothLEDevice::FromIdAsync(&d.Id()?).and_then(|a| a.join()) {
            let name = d.Name()?.to_string();
            let on = b.ConnectionStatus()? == BluetoothConnectionStatus::Connected;
            match v.iter_mut().find(|x| x.name == name) {
                Some(x) => x.on |= on,
                None => v.push(Device {
                    name,
                    on,
                    kind: 5,
                    sound: false,
                }),
            }
        }
    }
    v.sort_by_key(|d| !d.on);
    Ok(v)
}

// Wi-Fi
struct Wifi {
    h: HANDLE,
    card: GUID,
}
fn ssid(s: &DOT11_SSID) -> String {
    String::from_utf8_lossy(&s.ucSSID[..s.uSSIDLength.min(32) as usize]).into_owned()
}
fn escape(t: &str) -> String {
    t.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
/// What Windows wants to know about a new network.
fn profile(name: &str, auth: &str, key: &str) -> String {
    let hex: String = name.bytes().map(|b| format!("{b:02X}")).collect();
    let n = escape(name);
    let lock = if key.is_empty() {
        "<authEncryption><authentication>open</authentication><encryption>none</encryption><useOneX>false</useOneX></authEncryption>".into()
    } else {
        format!(
            "<authEncryption><authentication>{auth}</authentication><encryption>AES</encryption><useOneX>false</useOneX></authEncryption><sharedKey><keyType>passPhrase</keyType><protected>false</protected><keyMaterial>{}</keyMaterial></sharedKey>",
            escape(key)
        )
    };
    format!(
        "<?xml version=\"1.0\"?><WLANProfile xmlns=\"http://www.microsoft.com/networking/WLAN/profile/v1\"><name>{n}</name><SSIDConfig><SSID><hex>{hex}</hex><name>{n}</name></SSID></SSIDConfig><connectionType>ESS</connectionType><connectionMode>auto</connectionMode><MSM><security>{lock}</security></MSM></WLANProfile>"
    )
}
impl Drop for Wifi {
    fn drop(&mut self) {
        unsafe { WlanCloseHandle(self.h, None) };
    }
}
impl Wifi {
    fn new() -> Option<Wifi> {
        unsafe {
            let (mut v, mut h) = (0, HANDLE::default());
            if WlanOpenHandle(2, None, &mut v, &mut h) != 0 {
                return None;
            }
            let card = Self::cards(h).first().copied();
            if card.is_none() {
                WlanCloseHandle(h, None);
            }
            Some(Wifi { h, card: card? })
        }
    }
    fn cards(h: HANDLE) -> Vec<GUID> {
        unsafe {
            let mut l = std::ptr::null_mut();
            if WlanEnumInterfaces(h, None, &mut l) != 0 {
                return vec![];
            }
            let n = (*l).dwNumberOfItems as usize;
            let all = std::slice::from_raw_parts((*l).InterfaceInfo.as_ptr(), n);
            let v = all.iter().map(|c| c.InterfaceGuid).collect();
            WlanFreeMemory(l.cast());
            v
        }
    }
    fn current(&self) -> Option<String> {
        unsafe {
            let (mut n, mut p) = (0, std::ptr::null_mut());
            if WlanQueryInterface(
                self.h,
                &self.card,
                wlan_intf_opcode_current_connection,
                None,
                &mut n,
                &mut p,
                None,
            ) != 0
            {
                return None;
            }
            let a = &*(p as *const WLAN_CONNECTION_ATTRIBUTES);
            let s = (a.isState == wlan_interface_state_connected)
                .then(|| ssid(&a.wlanAssociationAttributes.dot11Ssid));
            WlanFreeMemory(p);
            s.filter(|s| !s.is_empty())
        }
    }
    /// The networks around, the strongest first. True: Windows hides them, because its location switch is off.
    fn list(&self) -> (Vec<Net>, bool) {
        unsafe {
            let _ = WlanScan(self.h, &self.card, None, None, None);
            let mut p = std::ptr::null_mut();
            let e = WlanGetAvailableNetworkList(self.h, &self.card, 0, None, &mut p);
            if e != 0 {
                return (vec![], e == ERROR_ACCESS_DENIED.0);
            }
            let mut all =
                std::slice::from_raw_parts((*p).Network.as_ptr(), (*p).dwNumberOfItems as usize)
                    .to_vec();
            WlanFreeMemory(p.cast());
            all.sort_by_key(|n| (n.dwFlags & 1 == 0, std::cmp::Reverse(n.wlanSignalQuality)));
            let mut v: Vec<Net> = vec![];
            for n in all {
                let name = ssid(&n.dot11Ssid);
                let (known, used) = (n.dwFlags & 2 != 0, n.dwFlags & 1 != 0);
                if name.is_empty() {
                    continue;
                }
                if let Some(o) = v.iter_mut().find(|o| o.name == name) {
                    o.known |= known;
                    o.used |= used;
                    if o.profile.is_empty() {
                        o.profile = wide(&n.strProfileName)
                    }
                    continue;
                }
                let auth = n.dot11DefaultAuthAlgorithm.0;
                v.push(Net {
                    name,
                    known,
                    used,
                    lock: n.bSecurityEnabled.as_bool(),
                    profile: wide(&n.strProfileName),
                    auth,
                    plain: matches!(auth, 7 | 9) || !n.bSecurityEnabled.as_bool(),
                })
            }
            v.truncate(8);
            (v, false)
        }
    }
    fn leave(&self) {
        unsafe { WlanDisconnect(self.h, &self.card, None) };
    }
    /// True when it is really connected. A new network with a wrong password is forgotten again.
    fn join(&self, n: &Net, key: &str) -> bool {
        unsafe {
            let new = !n.known || n.profile.is_empty();
            let name = HSTRING::from(if new { &n.name } else { &n.profile });
            if new {
                let xml = HSTRING::from(profile(
                    &n.name,
                    if n.auth == 9 { "WPA3SAE" } else { "WPA2PSK" },
                    if n.lock { key } else { "" },
                ));
                let mut why = 0;
                if WlanSetProfile(self.h, &self.card, 0, &xml, None, true, None, &mut why) != 0 {
                    return false;
                }
            }
            let c = WLAN_CONNECTION_PARAMETERS {
                wlanConnectionMode: wlan_connection_mode_profile,
                strProfile: PCWSTR(name.as_ptr()),
                dot11BssType: dot11_BSS_type_infrastructure,
                ..Default::default()
            };
            let mut ok = WlanConnect(self.h, &self.card, &c, None) == 0;
            if ok {
                let t = Instant::now();
                loop {
                    thread::sleep(Duration::from_millis(250));
                    if self.current().as_deref() == Some(&n.name) {
                        break;
                    }
                    if t.elapsed().as_secs() >= 12 {
                        ok = false;
                        break;
                    }
                }
            }
            if !ok && new {
                WlanDeleteProfile(self.h, &self.card, &name, None);
            }
            ok
        }
    }
}
impl Net {
    /// A company network with a user name: only Windows' own settings can do that.
    pub fn simple(&self) -> bool {
        self.plain
    }
}
/// One way into a network: its number, its kind, whether it is a real part of the laptop, and whether it is connected.
struct Way {
    at: u32,
    kind: u32,
    real: bool,
    up: bool,
}
/// `best`: the number of the way that Windows takes to the internet.
fn by_cable(all: &[Way], best: Option<u32>) -> bool {
    // A VPN or a virtual machine can stand in between. Then a cable that is plugged in counts.
    let air = all.iter().any(|w| Some(w.at) == best && w.kind == IF_TYPE_IEEE80211);
    !air && all.iter().any(|w| w.kind == IF_TYPE_ETHERNET_CSMACD && w.real && w.up)
}
fn wired() -> bool {
    unsafe {
        let mut t = std::ptr::null_mut();
        if GetIfTable2(&mut t).is_err() {
            return false;
        }
        let rows = std::slice::from_raw_parts((*t).Table.as_ptr(), (*t).NumEntries as usize);
        let all: Vec<Way> = rows
            .iter()
            .map(|r| Way {
                at: r.InterfaceIndex,
                kind: r.Type,
                // The first sign: it is hardware. A phone over Bluetooth is no cable.
                real: r.InterfaceAndOperStatusFlags._bitfield & 1 != 0
                    && r.PhysicalMediumType != NdisPhysicalMediumBluetooth,
                up: r.OperStatus == IfOperStatusUp,
            })
            .collect();
        FreeMibTable(t.cast());
        // Only asks Windows for the way there. Nothing is sent.
        let mut best = 0;
        let there = GetBestInterface(u32::from_ne_bytes([1, 1, 1, 1]), &mut best) == 0;
        by_cable(&all, there.then_some(best))
    }
}
/// Without the location switch Windows does not tell the name, so the strip only says that it is connected.
fn network_name(on: Option<bool>) -> Option<String> {
    let up = unsafe {
        let l: windows::Win32::Networking::NetworkListManager::INetworkListManager =
            CoCreateInstance(
                &windows::Win32::Networking::NetworkListManager::NetworkListManager,
                None,
                CLSCTX_ALL,
            )
            .ok()?;
        l.IsConnected().ok()?.as_bool()
    };
    (up && on != Some(false)).then(|| "Connected".into())
}

// Screen
struct Light {
    wmi: IWbemServices,
}
impl Light {
    fn new() -> Result<Light> {
        unsafe {
            let l: IWbemLocator = CoCreateInstance(&WbemLocator, None, CLSCTX_INPROC_SERVER)?;
            let wmi = l.ConnectServer(
                &BSTR::from("ROOT\\WMI"),
                &BSTR::new(),
                &BSTR::new(),
                &BSTR::new(),
                0,
                &BSTR::new(),
                None,
            )?;
            CoSetProxyBlanket(
                &wmi,
                10,
                0,
                None,
                RPC_C_AUTHN_LEVEL_CALL,
                RPC_C_IMP_LEVEL_IMPERSONATE,
                None,
                EOAC_NONE,
            )?;
            Ok(Light { wmi })
        }
    }
    fn first(&self, class: &str) -> Result<IWbemClassObject> {
        unsafe {
            let e = self.wmi.ExecQuery(
                &BSTR::from("WQL"),
                &BSTR::from(format!("SELECT * FROM {class} WHERE Active=TRUE")),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            let (mut o, mut n) = ([None], 0);
            e.Next(3000, &mut o, &mut n).ok()?;
            o[0].take().ok_or_else(Error::empty)
        }
    }
    fn value(o: &IWbemClassObject, name: PCWSTR) -> Result<VARIANT> {
        let mut v = VARIANT::default();
        unsafe { o.Get(name, 0, &mut v, None, None)? };
        Ok(v)
    }
    fn get(&self) -> Result<u8> {
        Ok(u32::try_from(&Self::value(
            &self.first("WmiMonitorBrightness")?,
            w!("CurrentBrightness"),
        )?)? as u8)
    }
    fn set(&self, v: u8) -> Result<()> {
        unsafe {
            let path =
                Self::value(&self.first("WmiMonitorBrightnessMethods")?, w!("__PATH"))?.to_string();
            let mut c = None;
            self.wmi.GetObject(
                &BSTR::from("WmiMonitorBrightnessMethods"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                Some(&mut c),
                None,
            )?;
            let mut sig = None;
            c.ok_or_else(Error::empty)?.GetMethod(
                w!("WmiSetBrightness"),
                0,
                &mut sig,
                std::ptr::null_mut(),
            )?;
            let a = sig.ok_or_else(Error::empty)?.SpawnInstance(0)?;
            a.Put(w!("Timeout"), 0, &VARIANT::from(0i32), 0)?;
            a.Put(w!("Brightness"), 0, &VARIANT::from(v), 0)?;
            self.wmi.ExecMethod(
                &BSTR::from(path),
                &BSTR::from("WmiSetBrightness"),
                WBEM_GENERIC_FLAG_TYPE(0),
                None,
                &a,
                None,
                None,
            )
        }
    }
}
/// Warm colours in the evening. Windows takes them away by itself when Quanta ends, however that happens.
pub fn night(on: bool) -> bool {
    unsafe {
        static READY: std::sync::Once = std::sync::Once::new();
        READY.call_once(|| {
            let _ = MagInitialize();
        });
        let (g, b) = if on { (0.773, 0.561) } else { (1.0, 1.0) };
        MagSetFullscreenColorEffect(&MAGCOLOREFFECT {
            transform: [
                1.0, 0.0, 0.0, 0.0, 0.0, 0.0, g, 0.0, 0.0, 0.0, 0.0, 0.0, b, 0.0, 0.0, 0.0, 0.0,
                0.0, 1.0, 0.0, 0.0, 0.0, 0.0, 0.0, 1.0,
            ],
        })
        .as_bool()
    }
}

/// Battery: how full, plugged in, seconds left. `None`: no battery.
pub fn battery() -> Option<(u8, bool, Option<u32>)> {
    let mut s = SYSTEM_POWER_STATUS::default();
    unsafe { GetSystemPowerStatus(&mut s).ok()? };
    (s.BatteryFlag & 128 == 0 && s.BatteryLifePercent <= 100).then(|| {
        (
            s.BatteryLifePercent,
            s.ACLineStatus == 1,
            (s.BatteryLifeTime != u32::MAX).then_some(s.BatteryLifeTime),
        )
    })
}
#[derive(Default)]
pub struct Load {
    idle: u64,
    all: u64,
    pub cpu: f32,
    pub mem: f32,
}
impl Load {
    pub fn look(&mut self) {
        unsafe {
            let (mut i, mut k, mut u) = Default::default();
            let t = |f: FILETIME| (f.dwHighDateTime as u64) << 32 | f.dwLowDateTime as u64;
            if GetSystemTimes(Some(&mut i), Some(&mut k), Some(&mut u)).is_ok() {
                let (idle, all) = (t(i), t(k) + t(u));
                if all > self.all && self.all > 0 {
                    self.cpu = 1.0 - (idle - self.idle) as f32 / (all - self.all) as f32
                }
                self.idle = idle;
                self.all = all
            }
            let mut m = MEMORYSTATUSEX {
                dwLength: size_of::<MEMORYSTATUSEX>() as u32,
                ..Default::default()
            };
            if GlobalMemoryStatusEx(&mut m).is_ok() {
                self.mem = m.dwMemoryLoad as f32 / 100.0
            }
        }
    }
}

// Keyboard language
pub fn language(front: HWND) -> HKL {
    unsafe { GetKeyboardLayout(GetWindowThreadProcessId(front, None)) }
}
/// The short sign on the strip and the full name.
pub fn language_name(l: HKL) -> (String, String) {
    let id = l.0 as usize as u32 & 0xFFFF;
    if id & 0x3FF == 0x20 {
        return ("اردو".into(), "Urdu".into());
    }
    let ask = |what: u32| {
        let mut b = [0u16; 80];
        unsafe { windows::Win32::Globalization::GetLocaleInfoW(id, what, Some(&mut b)) };
        wide(&b)
    };
    (ask(0x59).to_uppercase(), ask(0x1001))
}
pub fn languages() -> Vec<HKL> {
    unsafe {
        let n = GetKeyboardLayoutList(None);
        let mut v = vec![HKL::default(); n.max(0) as usize];
        GetKeyboardLayoutList(Some(&mut v));
        v
    }
}
pub fn next_language(front: HWND) {
    let (all, now) = (languages(), language(front));
    if all.len() < 2 {
        return;
    }
    let i = all
        .iter()
        .position(|l| *l == now)
        .map_or(0, |i| (i + 1) % all.len());
    let _ = unsafe {
        PostMessageW(
            Some(front),
            WM_INPUTLANGCHANGEREQUEST,
            WPARAM(0),
            LPARAM(all[i].0 as isize),
        )
    };
}
/// Tells `window` with `message` when the screen gets brighter or darker, for example by its keys.
/// Quanta shows its sign beside the strip then. Windows' own one goes as soon as it opens, see desk.rs.
pub fn watch_light(window: HWND, message: u32) {
    let h = window.0 as isize;
    thread::spawn(move || unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let hear = || -> Result<()> {
            let l = Light::new()?;
            let e = l.wmi.ExecNotificationQuery(
                &BSTR::from("WQL"),
                &BSTR::from("SELECT * FROM WmiMonitorBrightnessEvent"),
                WBEM_FLAG_FORWARD_ONLY | WBEM_FLAG_RETURN_IMMEDIATELY,
                None,
            )?;
            loop {
                let (mut o, mut n) = ([None], 0);
                e.Next(-1, &mut o, &mut n).ok()?;
                let Some(o) = o[0].take() else { continue };
                let v = u32::try_from(&Light::value(&o, w!("Brightness"))?)?;
                let what = WPARAM(crate::keys::BRIGHT + v.min(100) as usize);
                PostMessageW(Some(HWND(h as *mut _)), message, what, LPARAM(0))?
            }
        };
        // Right after you sign in it may not be ready yet, and later it can break. Some laptops never have it.
        for i in 0.. {
            let _ = hear();
            thread::sleep(Duration::from_secs(if i < 5 { 20 } else { 300 }))
        }
    });
}
/// Your name as Windows shows it, and the file with your picture there.
pub fn me() -> (String, Option<std::path::PathBuf>) {
    use windows::Win32::{
        Security::{Authentication::Identity::*, Authorization::*, *},
        System::{Registry::*, Threading::*, WindowsProgramming::GetUserNameW},
    };
    let (mut b, mut n) = ([0u16; 260], 260);
    // Only a Microsoft or work account has a longer name. A local one shows the name you sign in with.
    let name = unsafe {
        let text = Some(PWSTR(b.as_mut_ptr()));
        if !GetUserNameExW(NameDisplay, text, &mut n) || b[0] == 0 {
            n = 260;
            let _ = GetUserNameW(text, &mut n);
        }
        wide(&b)
    };
    let picture = || -> Result<std::path::PathBuf> {
        // Room for the id of the account, at a place that fits its numbers.
        let (mut t, mut u, mut n) = (HANDLE::default(), [0u64; 32], 0);
        let mut file = [0u16; 260];
        unsafe {
            OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut t)?;
            let r = GetTokenInformation(t, TokenUser, Some(u.as_mut_ptr().cast()), 256, &mut n);
            let _ = CloseHandle(t);
            r?;
            let mut id = PWSTR::null();
            ConvertSidToStringSidW((*u.as_ptr().cast::<TOKEN_USER>()).User.Sid, &mut id)?;
            let key = format!(
                "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\AccountPicture\\Users\\{}",
                id.to_string().unwrap_or_default()
            );
            LocalFree(Some(HLOCAL(id.0.cast())));
            let mut size = 520;
            RegGetValueW(
                HKEY_LOCAL_MACHINE,
                &HSTRING::from(key),
                w!("Image96"),
                RRF_RT_REG_SZ,
                None,
                Some(file.as_mut_ptr().cast()),
                Some(&mut size),
            )
            .ok()?
        }
        Ok(wide(&file).into())
    };
    (name, picture().ok())
}
pub enum Power {
    Lock,
    Sleep,
    Restart,
    Off,
    SignOut,
    Hibernate,
    /// The page where you choose who signs in. Your programs stay open.
    Switch,
    /// Restarts, and Windows finishes its updates.
    Update,
}
pub fn can_hibernate() -> bool {
    let mut c = SYSTEM_POWER_CAPABILITIES::default();
    unsafe { GetPwrCapabilities(&mut c) && c.SystemS4 && c.HiberFilePresent }
}
/// An update waits for a restart.
pub fn update_waits() -> bool {
    use windows::Win32::System::Registry::*;
    let k = w!(
        "SOFTWARE\\Microsoft\\Windows\\CurrentVersion\\WindowsUpdate\\Auto Update\\RebootRequired"
    );
    let mut h = HKEY::default();
    unsafe {
        let there = RegOpenKeyExW(HKEY_LOCAL_MACHINE, k, None, KEY_READ, &mut h).is_ok();
        if there {
            let _ = RegCloseKey(h);
        }
        there
    }
}
/// The same as in Windows' own Start. Programs with unsaved work can still stop it.
pub fn power(p: Power) {
    use std::{os::windows::process::CommandExt, process::Command};
    use windows::Win32::System::{RemoteDesktop::*, Shutdown::*, Threading::CREATE_NO_WINDOW};
    thread::spawn(move || unsafe {
        let down = |args: &[&str]| {
            let _ = Command::new("shutdown.exe")
                .args(args)
                .creation_flags(CREATE_NO_WINDOW.0)
                .spawn();
        };
        match p {
            Power::Lock => {
                let _ = LockWorkStation();
            }
            Power::Sleep => {
                // Newer laptops have no old kind of sleep. They sleep as soon as the screen goes off.
                let mut c = SYSTEM_POWER_CAPABILITIES::default();
                if GetPwrCapabilities(&mut c) && c.AoAc {
                    let _ = PostMessageW(
                        Some(HWND_BROADCAST),
                        WM_SYSCOMMAND,
                        WPARAM(SC_MONITORPOWER as usize),
                        LPARAM(2),
                    );
                } else {
                    SetSuspendState(false, false, false);
                }
            }
            Power::Hibernate => {
                SetSuspendState(true, false, false);
            }
            Power::Switch => {
                let _ = WTSDisconnectSession(None, WTS_CURRENT_SESSION, false);
            }
            Power::Update => {
                let e = InitiateShutdownW(
                    None,
                    None,
                    0,
                    SHUTDOWN_RESTART | SHUTDOWN_INSTALL_UPDATES,
                    SHUTDOWN_REASON(0),
                );
                // Without that right a plain restart does the same.
                if e != 0 {
                    down(&["/r", "/t", "0"])
                }
            }
            Power::Restart => down(&["/r", "/t", "0"]),
            Power::Off => down(&["/s", "/hybrid", "/t", "0"]),
            Power::SignOut => {
                let _ = ExitWindowsEx(EWX_LOGOFF, SHUTDOWN_REASON(0));
            }
        }
    });
}
/// Presses keys for you, like Win+N for Windows' notifications.
pub fn press(keys: &[VIRTUAL_KEY]) {
    let k = |v: VIRTUAL_KEY, f| INPUT {
        r#type: INPUT_KEYBOARD,
        Anonymous: INPUT_0 {
            ki: KEYBDINPUT {
                wVk: v,
                dwFlags: f,
                ..Default::default()
            },
        },
    };
    let all: Vec<_> = keys
        .iter()
        .map(|v| k(*v, KEYBD_EVENT_FLAGS(0)))
        .chain(keys.iter().rev().map(|v| k(*v, KEYEVENTF_KEYUP)))
        .collect();
    unsafe { SendInput(&all, size_of::<INPUT>() as i32) };
}

#[cfg(test)]
mod tests {
    #[test]
    fn cable_or_wifi() {
        let way = |at, kind, real, up| super::Way { at, kind, real, up };
        let all = |cable| [way(1, 71, true, true), way(2, 6, true, cable), way(3, 6, false, true)];
        assert!(super::by_cable(&all(true), Some(2)), "both connected, the cable is used");
        assert!(!super::by_cable(&all(true), Some(1)), "a cable without internet");
        assert!(!super::by_cable(&all(false), Some(1)));
        assert!(super::by_cable(&all(true), Some(9)), "a VPN over the cable");
        assert!(!super::by_cable(&all(false), None), "a virtual machine is no cable");
    }
    #[test]
    fn new_network() {
        let p = super::profile("Tom & \"Jo\"", "WPA2PSK", "a<b>'c");
        assert!(
            p.contains("<name>Tom &amp; &quot;Jo&quot;</name>")
                && p.contains("<hex>546F6D2026")
                && p.contains("<keyMaterial>a&lt;b&gt;&apos;c</keyMaterial>")
        );
        assert!(super::profile("x", "", "").contains(">open<"));
    }
}
