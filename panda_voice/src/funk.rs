//! The connections voices travel on: to a Simple Voice Chat server, or to the relay where the
//! Minecraft server has none. Each runs on threads of its own.
use crate::json::Json;
use crate::protokoll::{self as p, Antwort, Geheimnis, Mensch, Schloss, Woher};
use crate::ton::Stimme;
use std::any::Any;
use std::collections::HashMap;
use std::io::ErrorKind;
use sha2::Digest;
use std::net::{ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, TryRecvError, channel};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// The same for the game's own thread, which must never wait for sound: `None` where it is busy.
pub fn versuche<T>(m: &Mutex<T>) -> Option<MutexGuard<'_, T>> {
    match m.try_lock() {
        Ok(g) => Some(g),
        Err(TryLockError::Poisoned(p)) => Some(p.into_inner()),
        Err(TryLockError::WouldBlock) => None,
    }
}
pub fn sperre<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// 20 ms of the own voice; no bytes where it stops.
#[derive(Clone, Debug)]
pub struct Paket {
    pub opus: Vec<u8>,
    pub nr: i64,
    pub fluestern: bool,
}
pub enum Auftrag {
    Ton(Paket),
    /// Something for the relay.
    Sage(String),
}
pub struct Sprecher {
    pub wer: u128,
    pub stimme: Stimme,
    pub woher: Woher,
    /// Left and right, worked out by the game thread.
    pub laut: [f32; 2],
    pub zuletzt: Instant,
}
/// The voices heard, shared by connection, speakers and game.
#[derive(Default)]
pub struct Ohr {
    pub sprecher: Mutex<HashMap<u128, Sprecher>>,
    /// Everything is turned off: nothing is taken in.
    pub taub: AtomicBool,
}
/// More voices at once than this nobody can follow, and nobody can force.
const VIELE: usize = 48;
impl Ohr {
    pub fn hoere(&self, kanal: u128, wer: u128, woher: Woher, nr: i64, opus: Vec<u8>) {
        if self.taub.load(Relaxed) {
            return;
        }
        let mut s = sperre(&self.sprecher);
        if !s.contains_key(&kanal) {
            if opus.is_empty() || s.len() >= VIELE {
                return;
            }
            let Some(stimme) = Stimme::neu() else { return };
            // Silent until the game has said where it comes from.
            s.insert(kanal, Sprecher { wer, stimme, woher, laut: [0.0; 2], zuletzt: Instant::now() });
        }
        if let Some(s) = s.get_mut(&kanal) {
            s.woher = woher;
            if !opus.is_empty() {
                s.zuletzt = Instant::now();
            }
            s.stimme.dazu(nr, opus);
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Stand {
    Verbindet = 0,
    Da = 1,
    Weg = 2,
}
#[derive(Debug, PartialEq)]
pub enum Neues {
    Mensch(Mensch, Option<p::Gruppe>),
    Weg(u16),
    /// The first list, and the own number.
    Alle(u16, Vec<(Mensch, Option<p::Gruppe>)>),
    Nein(String),
}
pub struct Leitung {
    pub an: Sender<Auftrag>,
    stand: Arc<AtomicU8>,
    ende: Arc<AtomicBool>,
    pub neues: Arc<Mutex<Vec<Neues>>>,
    faeden: Vec<JoinHandle<()>>,
}
impl Leitung {
    pub fn stand(&self) -> Stand {
        match self.stand.load(Relaxed) {
            0 => Stand::Verbindet,
            1 => Stand::Da,
            _ => Stand::Weg,
        }
    }
}
#[cfg(debug_assertions)]
impl Leitung {
    /// One that is connected to nothing, for pictures of the page.
    pub fn probe() -> (Self, Receiver<Auftrag>) {
        let (an, rx) = channel();
        (Self { an, stand: Arc::new(AtomicU8::new(1)), ende: Arc::default(), neues: Arc::default(), faeden: Vec::new() }, rx)
    }
}
impl Drop for Leitung {
    fn drop(&mut self) {
        // The threads notice by themselves; the game never waits for them.
        self.ende.store(true, Relaxed);
        self.faeden.clear();
    }
}
fn faden(f: impl FnOnce() + Send + 'static) -> Option<JoinHandle<()>> {
    std::thread::Builder::new().name("panda-voice".into()).spawn(f).ok()
}

#[derive(Clone, Copy, PartialEq)]
enum Phase {
    Hallo,
    Pruefe(Option<[u8; 16]>),
    Da,
}
/// Connects to a Simple Voice Chat server.
pub fn server(g: Geheimnis, host: String, port: u16, ohr: Arc<Ohr>) -> Leitung {
    let (an, rx) = channel();
    let (stand, ende) = (Arc::new(AtomicU8::new(0)), Arc::new(AtomicBool::new(false)));
    let l = (stand.clone(), ende.clone());
    let f = faden(move || {
        if server_lauf(&g, &host, port, &ohr, &rx, &l.0, &l.1).is_none() && !l.1.load(Relaxed) {
            l.0.store(Stand::Weg as u8, Relaxed);
        }
    });
    Leitung { an, stand, ende, neues: Arc::default(), faeden: f.into_iter().collect() }
}
fn server_lauf(g: &Geheimnis, host: &str, port: u16, ohr: &Arc<Ohr>, rx: &Receiver<Auftrag>, stand: &Arc<AtomicU8>, ende: &Arc<AtomicBool>) -> Option<()> {
    let ziel = (host, port).to_socket_addrs().ok()?.next()?;
    let s = UdpSocket::bind(if ziel.is_ipv6() { "[::]:0" } else { "0.0.0.0:0" }).ok()?;
    s.connect(ziel).ok()?;
    s.set_read_timeout(Some(Duration::from_millis(250))).ok()?;
    let schloss = Arc::new(Schloss::neu(&g.schluessel)?);
    let phase = Arc::new(Mutex::new(Phase::Hallo));
    let gehoert = Arc::new(Mutex::new(Instant::now()));
    // One thread listens; this one speaks, so that neither waits for the other.
    let hoerer = {
        let (s, schloss, phase, gehoert, ohr, stand, ende, von) =
            (s.try_clone().ok()?, schloss.clone(), phase.clone(), gehoert.clone(), ohr.clone(), stand.clone(), ende.clone(), g.verbindung);
        faden(move || {
            let mut b = [0u8; 4096];
            let sende = |art, inhalt: &[u8]| p::paket(&schloss, von, art, inhalt).map(|p| s.send(&p));
            while !ende.load(Relaxed) {
                let n = match s.recv(&mut b) {
                    Ok(n) => n,
                    Err(e) if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => continue,
                    // "Nobody there", from an earlier packet; the server may still be starting.
                    Err(_) => {
                        std::thread::sleep(Duration::from_millis(50));
                        continue;
                    }
                };
                let Some(a) = p::lies(&schloss, &b[..n]) else { continue };
                *sperre(&gehoert) = Instant::now();
                match a {
                    Antwort::Ton { kanal, wer, opus, nr, woher } => ohr.hoere(kanal, wer, woher, nr, opus),
                    Antwort::Hallo(zahl) => {
                        let mut ph = sperre(&phase);
                        if *ph == Phase::Hallo {
                            *ph = Phase::Pruefe(zahl);
                            sende(p::PRUEFE, &zahl.map(Vec::from).unwrap_or_default());
                        }
                    }
                    Antwort::Geprueft => {
                        *sperre(&phase) = Phase::Da;
                        stand.store(Stand::Da as u8, Relaxed);
                    }
                    Antwort::Ping(inhalt) => {
                        sende(p::PING, &inhalt);
                    }
                    Antwort::Da => {
                        sende(p::DA, &[]);
                    }
                }
            }
        })
    };
    hoerer.as_ref()?;
    let sende = |art, inhalt: &[u8]| p::paket(&schloss, g.verbindung, art, inhalt).map(|p| s.send(&p));
    let mut naechste = Instant::now();
    while !ende.load(Relaxed) {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok(Auftrag::Ton(t)) if *sperre(&phase) == Phase::Da => {
                sende(p::TON, &p::ton(&t.opus, t.nr, t.fluestern));
            }
            Err(RecvTimeoutError::Disconnected) => break,
            _ => {}
        }
        if Instant::now() < naechste {
            continue;
        }
        naechste = Instant::now() + Duration::from_secs(1);
        let ph = *sperre(&phase);
        match ph {
            Phase::Hallo => {
                let alt = if g.version < 21 { [&g.ich.to_be_bytes()[..], &g.schluessel].concat() } else { Vec::new() };
                sende(p::HALLO, &alt);
            }
            Phase::Pruefe(zahl) => {
                sende(p::PRUEFE, &zahl.map(Vec::from).unwrap_or_default());
            }
            Phase::Da => {}
        }
        // Gone quiet: start again from the beginning.
        if ph != Phase::Hallo && sperre(&gehoert).elapsed() > Duration::from_millis(u64::from(g.takt) * 10) {
            *sperre(&phase) = Phase::Hallo;
            stand.store(Stand::Verbindet as u8, Relaxed);
        }
    }
    Some(())
}

/// The game's sign-in, as the game keeps it. Only the hook in the game can look inside.
pub type Sitzung = Arc<dyn Any + Send + Sync>;
#[derive(Clone)]
pub struct Konto {
    pub uuid: u128,
    pub sitzung: Sitzung,
}
/// Signs a sentence with the account's chat key: the fields that prove who this is.
pub static AUSWEIS: OnceLock<fn(&Sitzung, &str) -> Result<String, String>> = OnceLock::new();
pub static KONTO: Mutex<Option<Konto>> = Mutex::new(None);

/// The room of a Minecraft server: nobody can read its address from this.
pub fn raum_nr(adresse: &str) -> String {
    let a = adresse.trim().trim_end_matches('.').to_lowercase();
    let a = a.strip_suffix(":25565").unwrap_or(&a);
    sha2::Sha256::digest(format!("panda_voice|{a}")).iter().map(|b| format!("{b:02x}")).collect()
}
/// Distance beyond which a voice through the relay is silent.
pub const WEIT: f64 = 48.0;

/// Connects to the relay. `url` is `wss://host`, or `ws://` for one on this machine.
pub fn raum(url: String, nr: String, konto: Konto, ohr: Arc<Ohr>) -> Leitung {
    let (an, rx) = channel();
    let (stand, ende, neues) = (Arc::new(AtomicU8::new(0)), Arc::new(AtomicBool::new(false)), Arc::<Mutex<Vec<Neues>>>::default());
    let (a, b, c) = (stand.clone(), ende.clone(), neues.clone());
    let f = faden(move || {
        if let Err(e) = raum_lauf(&url, &nr, &konto, &ohr, &rx, &a, &b, &c)
            && !b.load(Relaxed)
        {
            sperre(&c).push(Neues::Nein(e));
        }
        a.store(Stand::Weg as u8, Relaxed);
    });
    Leitung { an, stand, ende, neues, faeden: f.into_iter().collect() }
}
pub enum Nachricht {
    Wort(String),
    Bytes(Vec<u8>),
    /// The other side hung up, with its reason.
    Zu(String),
}
/// An open websocket that never waits. The game brings one with it, so the mod needs no encryption
/// for it of its own.
pub trait Draht {
    /// `None` when nothing has come.
    fn lies(&mut self) -> Result<Option<Nachricht>, String>;
    fn sende(&mut self, n: Nachricht) -> Result<(), String>;
    /// Passes on what didn't fit before.
    fn schieb(&mut self) -> Result<(), String>;
}
/// Opens one to an address, or says why not: `full`, `quota` or `offline`.
pub static WAEHLE: OnceLock<fn(&str) -> Result<Box<dyn Draht>, String>> = OnceLock::new();

fn mensch(j: &Json) -> Option<(Mensch, Option<p::Gruppe>)> {
    let id = |j: &Json| u128::from_str_radix(j.wort(), 16).ok();
    let g = j.feld("g");
    let gruppe = id(g.feld("id")).map(|id| p::Gruppe { id, name: g.feld("name").wort().to_owned(), schloss: *g.feld("p") == Json::Ja(true), versteckt: false, art: g.feld("k").zahl() as u8 });
    let m = Mensch {
        uuid: id(j.feld("uuid"))?,
        name: j.feld("name").wort().to_owned(),
        stumm: *j.feld("m") == Json::Ja(true),
        aus: *j.feld("d") == Json::Ja(true),
        fort: false,
        gruppe: gruppe.as_ref().map(|g| g.id),
        nr: j.feld("id").zahl() as u16,
    };
    Some((m, gruppe))
}
/// Frames as the relay carries them: two at a time, each with its length.
fn buendel(p: &[Paket]) -> Vec<u8> {
    let Some(e) = p.first() else { return Vec::new() };
    let mut b = vec![u8::from(e.fluestern)];
    b.extend((e.nr as u32).to_be_bytes());
    for t in p {
        b.extend((t.opus.len() as u16).to_be_bytes());
        b.extend(&t.opus);
    }
    b
}
fn entbuendel(b: &[u8]) -> Option<(bool, u16, bool, Vec<(i64, Vec<u8>)>)> {
    let mut l = p::Leser(b);
    let gruppe = l.byte()? == 1;
    let wer = u16::from_be_bytes(l.nimm(2)?.try_into().ok()?);
    let fluestern = l.byte()? & 1 != 0;
    let nr = u32::from_be_bytes(l.nimm(4)?.try_into().ok()?);
    let mut t = Vec::new();
    while !l.0.is_empty() && t.len() < 8 {
        let n = u16::from_be_bytes(l.nimm(2)?.try_into().ok()?);
        t.push((i64::from(nr) + t.len() as i64, l.nimm(n.into())?.to_vec()));
    }
    Some((gruppe, wer, fluestern, t))
}

#[allow(clippy::too_many_arguments)]
fn raum_lauf(url: &str, nr: &str, konto: &Konto, ohr: &Ohr, rx: &Receiver<Auftrag>, stand: &AtomicU8, ende: &AtomicBool, neues: &Mutex<Vec<Neues>>) -> Result<(), String> {
    let weg = || "offline".to_owned();
    let host = url.split("//").nth(1).unwrap_or("");
    let mut ws = WAEHLE.get().ok_or_else(weg)?(&format!("{url}/v1/room/{nr}"))?;
    let mut menschen: HashMap<u16, u128> = HashMap::new();
    let mut offen: Vec<Paket> = Vec::new();
    let (mut gehoert, mut gepingt) = (Instant::now(), Instant::now());
    while !ende.load(Relaxed) {
        let mut still = true;
        loop {
            match ws.lies()? {
                Some(Nachricht::Bytes(b)) => {
                    still = false;
                    gehoert = Instant::now();
                    if let Some((gruppe, wer, fluestern, t)) = entbuendel(&b)
                        && let Some(uuid) = menschen.get(&wer)
                    {
                        let woher = if gruppe { Woher::Gruppe } else { Woher::Nah(if fluestern { WEIT / 4.0 } else { WEIT }) };
                        t.into_iter().for_each(|(nr, o)| ohr.hoere(u128::from(wer), *uuid, woher, nr, o));
                    }
                }
                Some(Nachricht::Wort(t)) => {
                    still = false;
                    gehoert = Instant::now();
                    let Some(j) = Json::lies(t.as_bytes()) else { continue };
                    match j.feld("t").wort() {
                        "hello" => {
                            let frage = j.feld("challenge").wort();
                            let f = AUSWEIS.get().ok_or("account")?;
                            // This asks Mojang and may take a moment; nothing else is going on yet.
                            let a = f(&konto.sitzung, &format!("panda_voice|{host}|{nr}|{frage}"))?;
                            ws.sende(Nachricht::Wort(format!("{{\"t\":\"proof\",{a}}}")))?;
                            gehoert = Instant::now();
                        }
                        "in" => {
                            let Json::Liste(l) = j.feld("players") else { return Err(weg()) };
                            let l: Vec<_> = l.iter().filter_map(mensch).collect();
                            menschen = l.iter().map(|(m, _)| (m.nr, m.uuid)).collect();
                            sperre(neues).push(Neues::Alle(j.feld("id").zahl() as u16, l));
                            stand.store(Stand::Da as u8, Relaxed);
                        }
                        "player" => {
                            if let Some((m, g)) = mensch(j.feld("p")) {
                                menschen.insert(m.nr, m.uuid);
                                sperre(neues).push(Neues::Mensch(m, g));
                            }
                        }
                        "left" => {
                            let n = j.feld("id").zahl() as u16;
                            menschen.remove(&n);
                            sperre(neues).push(Neues::Weg(n));
                        }
                        "no" => sperre(neues).push(Neues::Nein(j.feld("why").wort().to_owned())),
                        _ => {}
                    }
                }
                Some(Nachricht::Zu(warum)) => return Err(warum),
                None => break,
            }
        }
        loop {
            match rx.try_recv() {
                Ok(Auftrag::Ton(t)) => {
                    let schluss = t.opus.is_empty();
                    offen.push(t);
                    if offen.len() >= 2 || schluss {
                        ws.sende(Nachricht::Bytes(buendel(&std::mem::take(&mut offen))))?;
                    }
                }
                Ok(Auftrag::Sage(t)) => ws.sende(Nachricht::Wort(t))?,
                Err(TryRecvError::Disconnected) => return Ok(()),
                Err(TryRecvError::Empty) => break,
            }
            still = false;
        }
        if gepingt.elapsed() > Duration::from_secs(20) {
            gepingt = Instant::now();
            ws.sende(Nachricht::Wort("ping".into()))?;
        }
        ws.schieb()?;
        if gehoert.elapsed() > Duration::from_secs(50) {
            return Err(weg());
        }
        if still {
            std::thread::sleep(Duration::from_millis(3));
        }
    }
    Ok(())
}

/// A number both threads look at, kept in an integer.
#[derive(Default)]
pub struct Zahl(AtomicU32);
impl Zahl {
    pub fn setze(&self, f: f32) {
        self.0.store(f.to_bits(), Relaxed);
    }
    pub fn lies(&self) -> f32 {
        f32::from_bits(self.0.load(Relaxed))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protokoll::Schreiber;

    fn warte(was: &str, f: impl Fn() -> bool) {
        let t = Instant::now();
        while !f() {
            assert!(t.elapsed() < Duration::from_secs(8), "{was}");
            std::thread::sleep(Duration::from_millis(5));
        }
    }
    fn opus() -> Vec<u8> {
        crate::ton::Packer::neu(false, 40_000).unwrap().packe(&[0.1; crate::ton::FRAME]).unwrap()
    }
    /// A small voice server, as Simple Voice Chat's behaves: hello, check, sound both ways, going
    /// quiet and coming back.
    #[test]
    fn wie_simple_voice_chat() {
        for version in [21, 20] {
            let s = UdpSocket::bind("127.0.0.1:0").unwrap();
            s.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
            let port = s.local_addr().unwrap().port();
            let g = Geheimnis { version, schluessel: [9; 16], verbindung: 77, port, ich: 5, musik: false, weit: 48.0, takt: 100, gruppen: true, host: String::new() };
            let ohr = Arc::<Ohr>::default();
            let l = server(g, "127.0.0.1".into(), port, ohr.clone());
            let schloss = Schloss::neu(&[9; 16]).unwrap();
            let lies = || {
                let mut b = [0; 4096];
                let (n, von) = s.recv_from(&mut b).unwrap();
                assert_eq!((b[0], u128::from_be_bytes(b[1..17].try_into().unwrap())), (0xFF, 77));
                let ab = if b[17] & 0x80 == 0 { 18 } else { 19 };
                (schloss.auf(&b[ab..n]).unwrap(), von)
            };
            let sage = |von, klar: &[u8]| {
                let zu = schloss.zu(klar).unwrap();
                let mut b = Schreiber(vec![0xFF]);
                if zu.len() > 127 { b.0.push(zu.len() as u8 | 0x80); b.0.push((zu.len() >> 7) as u8) } else { b.0.push(zu.len() as u8) }
                s.send_to(&b.roh(&zu).0, von).unwrap()
            };
            for runde in 0..2 {
                let (k, von) = loop { let r = lies(); if r.0[0] == 5 { break r; } };
                assert_eq!(k.len(), if version == 21 { 1 } else { 33 });
                sage(von, &[&[6][..], &[4u8; 16][..if version == 21 { 16 } else { 0 }]].concat());
                let (k, _) = lies();
                assert_eq!(k, [&[9][..], &[4u8; 16][..if version == 21 { 16 } else { 0 }]].concat());
                sage(von, &[10]);
                warte("connected", || l.stand() == Stand::Da);
                l.an.send(Auftrag::Ton(Paket { opus: vec![1, 2, 3], nr: 6, fluestern: true })).unwrap();
                assert_eq!(lies().0, [1, 3, 1, 2, 3, 0, 0, 0, 0, 0, 0, 0, 6, 1]);
                sage(von, &[&[7][..], &[8; 24]].concat());
                assert_eq!(lies().0, [&[7][..], &[8; 24]].concat());
                let o = opus();
                let mut t = vec![2u8]; t.extend(3u128.to_be_bytes()); t.extend(4u128.to_be_bytes()); t = Schreiber(t).roh(&if o.len() > 127 { vec![o.len() as u8 | 0x80, (o.len() >> 7) as u8] } else { vec![o.len() as u8] }).roh(&o).0; t.extend(1i64.to_be_bytes()); t.extend(24f32.to_be_bytes()); t.push(0);
                sage(von, &t);
                warte("heard", || sperre(&ohr.sprecher).get(&3).is_some_and(|s| s.wer == 4 && s.woher == Woher::Nah(24.0)));
                if runde == 0 {
                    warte("notices that the server is gone", || l.stand() == Stand::Verbindet);
                }
            }
        }
    }
    #[test]
    fn buendel_hin_und_zurueck() {
        let p = [Paket { opus: vec![1; 300], nr: 40, fluestern: true }, Paket { opus: vec![], nr: 41, fluestern: true }];
        let b = [&[1u8, 0, 9][..], &buendel(&p)].concat();
        assert_eq!(entbuendel(&b), Some((true, 9, true, vec![(40, vec![1; 300]), (41, vec![])])));
        (0..b.len()).for_each(|n| drop(entbuendel(&b[..n])));
    }
    #[test]
    fn gleicher_server_gleicher_raum() {
        assert_eq!(raum_nr("MC.Example.de"), raum_nr("mc.example.de:25565"));
        assert_ne!(raum_nr("mc.example.de"), raum_nr("mc.example.de:25566"));
        assert_eq!(raum_nr("a").len(), 64);
    }
    use std::net::TcpStream;
    struct Spieldraht(tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<::std::net::TcpStream>>);
    fn waehle(url: &str) -> ::core::result::Result<Box<dyn Draht>, String> {
        use tungstenite::{Error, HandshakeError, stream::MaybeTlsStream};
        use ::std::net::ToSocketAddrs as _;
        let weg = || String::from("offline");
        // Without encryption only to this machine.
        let (host, port) = match url.strip_prefix("wss://") {
            Some(r) => (r.split('/').next().unwrap_or(r).to_owned(), 443),
            None => {
                let a = url.strip_prefix("ws://127.0.0.1:").and_then(|r| r.split('/').next()?.parse::<u16>().ok()).ok_or_else(weg)?;
                (String::from("127.0.0.1"), a)
            }
        };
        let zeit = ::std::time::Duration::from_secs(8);
        let tcp = (&*host, port).to_socket_addrs().map_err(|_| weg())?.find_map(|z| ::std::net::TcpStream::connect_timeout(&z, zeit).ok()).ok_or_else(weg)?;
        let _ = (tcp.set_nodelay(true), tcp.set_read_timeout(Some(zeit)), tcp.set_write_timeout(Some(zeit)));
        let griff = tcp.try_clone().map_err(|_| weg())?;
        let c = tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(256 << 10)).max_frame_size(Some(256 << 10));
        let r = tungstenite::client::client_with_config(url, MaybeTlsStream::Plain(tcp), Some(c));
        let (ws, _) = r.map_err(|e| match e {
            HandshakeError::Failure(Error::Http(r)) if r.status().as_u16() == 503 => String::from("full"),
            HandshakeError::Failure(Error::Http(r)) if r.status().as_u16() == 429 => String::from("quota"),
            _ => weg(),
        })?;
        // From here on nothing waits: sound comes and goes on the same line.
        griff.set_nonblocking(true).map_err(|_| weg())?;
        Ok(Box::new(Spieldraht(ws)))
    }
    impl Spieldraht {
        fn gut(r: ::core::result::Result<(), tungstenite::Error>) -> ::core::result::Result<(), String> {
            match r {
                Err(tungstenite::Error::Io(e)) if e.kind() == ::std::io::ErrorKind::WouldBlock => Ok(()),
                r => r.map_err(|_| String::from("offline")),
            }
        }
    }
    impl Draht for Spieldraht {
        fn lies(&mut self) -> ::core::result::Result<Option<Nachricht>, String> {
            use tungstenite::{Error, Message};
            loop {
                return match self.0.read() {
                    Ok(m) if m.is_text() => Ok(m.to_text().ok().map(|t| Nachricht::Wort(t.to_owned()))),
                    Ok(Message::Binary(b)) => Ok(Some(Nachricht::Bytes(b.to_vec()))),
                    Ok(Message::Close(c)) => Ok(Some(Nachricht::Zu(c.map_or_else(|| String::from("offline"), |c| c.reason.to_string())))),
                    Ok(_) => continue,
                    Err(Error::Io(e)) if e.kind() == ::std::io::ErrorKind::WouldBlock => Ok(None),
                    Err(_) => Err(String::from("offline")),
                };
            }
        }
        fn sende(&mut self, n: Nachricht) -> ::core::result::Result<(), String> {
            use tungstenite::Message;
            Self::gut(self.0.send(match n {
                Nachricht::Wort(t) => Message::text(t),
                Nachricht::Bytes(b) => Message::binary(b),
                Nachricht::Zu(_) => Message::Close(None),
            }))
        }
        fn schieb(&mut self) -> ::core::result::Result<(), String> {
            Self::gut(self.0.flush())
        }
    }
    /// Against the real relay, started by `pruefe.mjs`.
    #[test]
    #[ignore]
    fn ueber_den_vermittler() {
        let _ = WAEHLE.set(waehle);
        AUSWEIS.set(|s, text| {
            let url = std::env::var("AUSWEIS").unwrap();
            let name = s.downcast_ref::<String>().unwrap();
            let mut t = TcpStream::connect(url).unwrap();
            use std::io::{Read, Write};
            write!(t, "GET /?n={name}&t={} HTTP/1.0\r\n\r\n", text.replace('|', "%7C")).unwrap();
            let mut a = String::new();
            t.read_to_string(&mut a).unwrap();
            Ok(a.split_once("\r\n\r\n").unwrap().1.to_owned())
        }).unwrap();
        let da = |n: &str| { let ohr = Arc::<Ohr>::default(); (raum(std::env::var("RELAY").unwrap(), raum_nr("x"), Konto { uuid: 0, sitzung: Arc::new(n.to_owned()) }, ohr.clone()), ohr) };
        let (a, _a) = da("Anna");
        warte("Anna", || a.stand() == Stand::Da);
        let (b, ohr) = da("Ben");
        warte("Ben", || b.stand() == Stand::Da);
        warte("Anna sees Ben", || sperre(&a.neues).iter().any(|n| matches!(n, Neues::Mensch(m, None) if m.name == "Ben" && m.nr == 2)));
        let rede = |von: i64| (von..von + 6).for_each(|nr| a.an.send(Auftrag::Ton(Paket { opus: opus(), nr, fluestern: false })).unwrap());
        rede(0);
        std::thread::sleep(Duration::from_millis(300));
        assert!(sperre(&ohr.sprecher).is_empty(), "not near: hears nothing");
        a.an.send(Auftrag::Sage("{\"t\":\"near\",\"ids\":[2]}".into())).unwrap();
        rede(10);
        warte("near", || sperre(&ohr.sprecher).get(&1).is_some_and(|s| s.woher == Woher::Nah(WEIT)));
        a.an.send(Auftrag::Sage("{\"t\":\"create\",\"name\":\"Pandas\",\"k\":0,\"pw\":\"x\"}".into())).unwrap();
        warte("group", || sperre(&b.neues).iter().any(|n| matches!(n, Neues::Mensch(m, Some(g)) if m.name == "Anna" && g.schloss && g.name == "Pandas")));
        let id = sperre(&b.neues).iter().find_map(|n| match n { Neues::Mensch(_, Some(g)) => Some(g.id), _ => None }).unwrap();
        b.an.send(Auftrag::Sage(format!("{{\"t\":\"join\",\"id\":\"{id:032x}\",\"pw\":\"y\"}}"))).unwrap();
        warte("wrong password", || sperre(&b.neues).contains(&Neues::Nein("password".into())));
        b.an.send(Auftrag::Sage(format!("{{\"t\":\"join\",\"id\":\"{id:032x}\",\"pw\":\"x\"}}"))).unwrap();
        warte("joined", || sperre(&a.neues).iter().any(|n| matches!(n, Neues::Mensch(m, Some(_)) if m.name == "Ben")));
        rede(20);
        warte("as a group", || sperre(&ohr.sprecher).get(&1).is_some_and(|s| s.woher == Woher::Gruppe));
        drop(a);
        warte("Anna left", || sperre(&b.neues).contains(&Neues::Weg(1)));
    }
}
