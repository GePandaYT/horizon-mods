//! The connection voices travel on, to a Simple Voice Chat server. It runs on threads of its own.
use crate::protokoll::{self as p, Antwort, Geheimnis, Schloss, Woher};
use crate::ton::Stimme;
use std::collections::HashMap;
use std::io::ErrorKind;
use std::net::{ToSocketAddrs, UdpSocket};
use std::sync::atomic::{AtomicBool, AtomicU8, AtomicU32, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError, TryLockError};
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
pub struct Leitung {
    pub an: Sender<Auftrag>,
    stand: Arc<AtomicU8>,
    ende: Arc<AtomicBool>,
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
        (Self { an, stand: Arc::new(AtomicU8::new(1)), ende: Arc::default(), faeden: Vec::new() }, rx)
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
    Leitung { an, stand, ende, faeden: f.into_iter().collect() }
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

/// Distance beyond which a voice is silent where the server names none.
pub const WEIT: f64 = 48.0;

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
}
