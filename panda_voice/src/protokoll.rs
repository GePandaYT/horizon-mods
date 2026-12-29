//! What Simple Voice Chat servers say and want to hear, on the game's connection and on their own.
//! Protocol 21 (2.7) and 20 (2.6). Written from descriptions of the protocol, with no code of that
//! mod; the layouts were checked against the MIT-licensed Navi's Voice Chat by Navitank.
use aes_gcm::aead::{Aead, AeadCore, KeyInit, OsRng};
use aes_gcm::{Aes128Gcm, Nonce};

/// Reads big-endian fields; `None` as soon as something doesn't fit.
pub struct Leser<'a>(pub &'a [u8]);
impl<'a> Leser<'a> {
    pub fn nimm(&mut self, n: usize) -> Option<&'a [u8]> {
        let (a, b) = self.0.split_at_checked(n)?;
        self.0 = b;
        Some(a)
    }
    fn feld<const N: usize>(&mut self) -> Option<[u8; N]> {
        self.nimm(N)?.try_into().ok()
    }
    pub fn byte(&mut self) -> Option<u8> {
        Some(self.nimm(1)?[0])
    }
    fn ja(&mut self) -> Option<bool> {
        Some(self.byte()? != 0)
    }
    fn i32(&mut self) -> Option<i32> {
        self.feld().map(i32::from_be_bytes)
    }
    fn i64(&mut self) -> Option<i64> {
        self.feld().map(i64::from_be_bytes)
    }
    fn f32(&mut self) -> Option<f32> {
        self.feld().map(f32::from_be_bytes).filter(|f| f.is_finite())
    }
    fn f64(&mut self) -> Option<f64> {
        self.feld().map(f64::from_be_bytes).filter(|f| f.is_finite())
    }
    pub fn uuid(&mut self) -> Option<u128> {
        self.feld().map(u128::from_be_bytes)
    }
    fn laenge(&mut self, hoechstens: usize) -> Option<usize> {
        let mut n = 0u32;
        for i in 0..5 {
            let b = self.byte()?;
            n |= u32::from(b & 0x7F) << (7 * i);
            if b & 0x80 == 0 {
                return Some(n as usize).filter(|n| *n <= hoechstens);
            }
        }
        None
    }
    fn stueck(&mut self, hoechstens: usize) -> Option<&'a [u8]> {
        let n = self.laenge(hoechstens)?;
        self.nimm(n)
    }
    fn text(&mut self, hoechstens: usize) -> Option<String> {
        String::from_utf8(self.stueck(hoechstens)?.to_vec()).ok()
    }
}
#[derive(Default)]
pub struct Schreiber(pub Vec<u8>);
impl Schreiber {
    pub fn roh(mut self, b: &[u8]) -> Self {
        self.0.extend_from_slice(b);
        self
    }
    fn stueck(mut self, b: &[u8]) -> Self {
        let mut n = b.len() as u32;
        while n > 0x7F {
            self.0.push(n as u8 | 0x80);
            n >>= 7;
        }
        self.0.push(n as u8);
        self.roh(b)
    }
    fn passwort(self, p: &str) -> Self {
        if p.is_empty() { self.roh(&[0]) } else { self.roh(&[1]).stueck(p.as_bytes()) }
    }
}

const KANAELE: [&str; 13] = [
    "request_secret", "secret", "update_state", "client_state", "state", "states", "remove_state", "add_group", "remove_group", "joined_group",
    "leave_group", "set_group", "create_group",
];
/// The body of a custom payload packet.
pub fn botschaft(kanal: &str, inhalt: &[u8]) -> Vec<u8> {
    Schreiber::default().stueck(kanal.as_bytes()).roh(inhalt).0
}
/// Which protocol a server speaks, from the channels it says it listens to: 2.7 has other names.
pub fn version_aus(kanaele: &[u8]) -> Option<i32> {
    let hat = |k: &[u8]| kanaele.split(|b| *b == 0).any(|n| n == k);
    if hat(b"voicechat:client_state") { Some(21) } else { hat(b"voicechat:update_state").then_some(20) }
}
pub fn anmeldung() -> Vec<u8> {
    KANAELE.map(|k| format!("voicechat:{k}")).join("\0").into_bytes()
}

#[derive(Clone, Debug, PartialEq)]
pub struct Geheimnis {
    pub version: i32,
    pub schluessel: [u8; 16],
    pub verbindung: u128,
    pub port: u16,
    pub ich: u128,
    /// The server asks for the codec's music mode.
    pub musik: bool,
    pub weit: f64,
    pub takt: u32,
    pub gruppen: bool,
    pub host: String,
}
/// The two versions differ by one id in the middle; only the right one uses every byte.
pub fn geheimnis(b: &[u8]) -> Option<Geheimnis> {
    [21, 20].into_iter().find_map(|version| {
        let mut l = Leser(b);
        let schluessel = l.feld()?;
        let verbindung = if version == 21 { Some(l.uuid()?) } else { None };
        let port = l.i32()?.try_into().ok().filter(|p| *p != 0)?;
        let ich = l.uuid()?;
        let musik = l.byte()? == 1;
        l.i32()?;
        let weit = l.f64()?.clamp(1.0, 1e6);
        let takt = l.i32()?.clamp(100, 60_000) as u32;
        let gruppen = l.ja()?;
        let host = l.text(1000)?;
        l.ja()?;
        l.0.is_empty().then_some(Geheimnis { version, schluessel, verbindung: verbindung.unwrap_or(ich), port, ich, musik, weit, takt, gruppen, host })
    })
}
pub fn mein_stand(version: i32, stumm: bool, aus: bool) -> (&'static str, Vec<u8>) {
    if version >= 21 { ("client_state", vec![stumm.into(), aus.into()]) } else { ("update_state", vec![aus.into()]) }
}

#[derive(Clone, Debug, PartialEq, Default)]
pub struct Mensch {
    pub uuid: u128,
    pub name: String,
    pub stumm: bool,
    /// Hears and says nothing: turned off, or not connected.
    pub aus: bool,
    /// Not connected to the voice chat at all.
    pub fort: bool,
    pub gruppe: Option<u128>,
    /// Their number on the relay.
    pub nr: u16,
}
pub fn mensch(version: i32, l: &mut Leser) -> Option<Mensch> {
    if version >= 21 {
        let f = l.byte()?;
        let (uuid, name) = (l.uuid()?, l.text(1000)?);
        let gruppe = if f & 0x20 != 0 { Some(l.uuid()?) } else { None };
        return Some(Mensch { uuid, name, stumm: f & 3 != 0, aus: f & 0x1C != 0, fort: f & 0x10 != 0, gruppe, nr: 0 });
    }
    let (aus, fort) = (l.ja()?, l.ja()?);
    let (uuid, name) = (l.uuid()?, l.text(1000)?);
    let gruppe = if l.ja()? { Some(l.uuid()?) } else { None };
    Some(Mensch { uuid, name, stumm: false, aus: aus || fort, fort, gruppe, nr: 0 })
}
/// The whole list, or with `einer` a single one. It can come before the server has said for sure
/// which protocol it speaks, so the layout that uses every byte counts; `version` breaks a tie.
pub fn menschen(version: i32, b: &[u8], einer: bool) -> Option<Vec<Mensch>> {
    let lies = |version| {
        let mut l = Leser(b);
        let n = if einer { 1 } else { l.i32()? };
        let alle: Vec<_> = (0..n).map(|_| mensch(version, &mut l)).collect::<Option<_>>()?;
        Some((alle, l.0.is_empty()))
    };
    let (erst, zweit) = (lies(version), lies(if version >= 21 { 20 } else { 21 }));
    let ganz = |l: &Option<(_, bool)>| l.as_ref().is_some_and(|l| l.1);
    if !ganz(&erst) && ganz(&zweit) { zweit } else { erst }.map(|l| l.0)
}
#[derive(Clone, Debug, PartialEq)]
pub struct Gruppe {
    pub id: u128,
    pub name: String,
    pub schloss: bool,
    pub versteckt: bool,
    /// 0 normal, 1 open, 2 isolated.
    pub art: u8,
}
pub fn gruppe(b: &[u8]) -> Option<Gruppe> {
    let mut l = Leser(b);
    let (id, name, schloss) = (l.uuid()?, l.text(1000)?, l.ja()?);
    l.ja()?;
    // Older servers have no hidden groups.
    let versteckt = l.0.len() > 2 && l.ja()?;
    let art = i16::from_be_bytes(l.feld()?).clamp(0, 2) as u8;
    Some(Gruppe { id, name, schloss, versteckt, art })
}
/// The group this player is in now, and whether the password was wrong.
pub fn beigetreten(b: &[u8]) -> Option<(Option<u128>, bool)> {
    let mut l = Leser(b);
    let g = if l.ja()? { Some(l.uuid()?) } else { None };
    Some((g, l.ja().unwrap_or(false)))
}
pub fn tritt_bei(id: u128, passwort: &str) -> Vec<u8> {
    Schreiber::default().roh(&id.to_be_bytes()).passwort(passwort).0
}
pub fn gruende(name: &str, passwort: &str, art: u8) -> Vec<u8> {
    Schreiber::default().stueck(name.as_bytes()).passwort(passwort).roh(&[0, art]).0
}

/// Where the voice server is: its own host if it names one, else the game server's.
pub fn adresse(host: &str, spiel: &str, port: u16) -> (String, u16) {
    let teile = |a: &str| -> (String, Option<u16>) {
        if let Some((h, rest)) = a.strip_prefix('[').and_then(|r| r.split_once(']')) {
            return (h.into(), rest.strip_prefix(':').and_then(|p| p.parse().ok()));
        }
        match a.rsplit_once(':') {
            Some((h, p)) if !h.contains(':') => (h.into(), p.parse().ok()),
            _ => (a.into(), None),
        }
    };
    let spiel = teile(spiel.trim()).0;
    match host.trim() {
        "" => (spiel, port),
        h if h.starts_with("rtc-") => (spiel, port),
        h if h.parse::<u16>().is_ok() => (spiel, h.parse().unwrap_or(port)),
        h => {
            let (h, p) = teile(h);
            (h, p.unwrap_or(port))
        }
    }
}

pub struct Schloss(Aes128Gcm);
impl Schloss {
    pub fn neu(schluessel: &[u8; 16]) -> Option<Self> {
        Some(Self(Aes128Gcm::new(schluessel.into())))
    }
    pub fn zu(&self, klar: &[u8]) -> Option<Vec<u8>> {
        let iv = Aes128Gcm::generate_nonce(&mut OsRng);
        Some([&iv[..], &self.0.encrypt(&iv, klar).ok()?].concat())
    }
    pub fn auf(&self, zu: &[u8]) -> Option<Vec<u8>> {
        let (iv, rest) = zu.split_at_checked(12)?;
        self.0.decrypt(Nonce::from_slice(iv), rest).ok()
    }
}
/// A packet to the voice server.
pub fn paket(s: &Schloss, von: u128, art: u8, inhalt: &[u8]) -> Option<Vec<u8>> {
    let zu = s.zu(&[&[art], inhalt].concat())?;
    Some(Schreiber(vec![0xFF]).roh(&von.to_be_bytes()).stueck(&zu).0)
}
pub const TON: u8 = 1;
pub const HALLO: u8 = 5;
pub const PING: u8 = 7;
pub const DA: u8 = 8;
pub const PRUEFE: u8 = 9;
pub fn ton(opus: &[u8], nr: i64, fluestern: bool) -> Vec<u8> {
    Schreiber::default().stueck(opus).roh(&nr.to_be_bytes()).roh(&[fluestern.into()]).0
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Woher {
    /// From where the player stands, silent beyond so many blocks.
    Nah(f64),
    Gruppe,
    Ort([f64; 3], f64),
}
#[derive(Debug, PartialEq)]
pub enum Antwort {
    Ton { kanal: u128, wer: u128, opus: Vec<u8>, nr: i64, woher: Woher },
    Hallo(Option<[u8; 16]>),
    Ping(Vec<u8>),
    Da,
    Geprueft,
}
pub fn lies(s: &Schloss, b: &[u8]) -> Option<Antwort> {
    let mut l = Leser(b);
    if l.byte()? != 0xFF {
        return None;
    }
    let klar = s.auf(l.stueck(2048)?)?;
    let mut l = Leser(&klar);
    Some(match l.byte()? {
        art @ 2..=4 => {
            let (kanal, wer) = (l.uuid()?, l.uuid()?);
            let ort = if art == 4 { [l.f64()?, l.f64()?, l.f64()?] } else { [0.0; 3] };
            let opus = l.stueck(1275)?.to_vec();
            let nr = l.i64()?;
            let woher = match art {
                2 => Woher::Nah(l.f32()?.into()),
                3 => Woher::Gruppe,
                _ => Woher::Ort(ort, l.f32()?.into()),
            };
            Antwort::Ton { kanal, wer, opus, nr, woher }
        }
        6 => Antwort::Hallo(l.feld()),
        7 => Antwort::Ping(l.nimm(24)?.to_vec()),
        8 => Antwort::Da,
        10 => Antwort::Geprueft,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geheimnis_beider_versionen() {
        for v in [21, 20] {
            let mut b = vec![7u8; 16];
            if v == 21 {
                b.extend(5u128.to_be_bytes());
            }
            b.extend(24454i32.to_be_bytes());
            b.extend(9u128.to_be_bytes());
            b.push(1);
            b.extend(1024i32.to_be_bytes());
            b.extend(48f64.to_be_bytes());
            b.extend(1000i32.to_be_bytes());
            b.push(1);
            b.extend(b"\x09voice.net");
            b.push(1);
            let g = geheimnis(&b).unwrap();
            assert_eq!((g.version, g.port, g.ich, g.verbindung, g.musik, g.weit, g.gruppen, &*g.host), (v, 24454, 9, if v == 21 { 5 } else { 9 }, true, 48.0, true, "voice.net"));
            (0..b.len()).for_each(|n| assert_eq!(geheimnis(&b[..n]), None));
        }
    }
    #[test]
    fn schloss_und_unsinn() {
        let s = Schloss::neu(&[3; 16]).unwrap();
        let zu = s.zu(b"hallo").unwrap();
        assert_eq!(s.auf(&zu).unwrap(), b"hallo");
        assert_eq!(Schloss::neu(&[4; 16]).unwrap().auf(&zu), None);
        for n in 0..zu.len() {
            assert_eq!(s.auf(&zu[..n]), None);
            let mut k = zu.clone();
            k[n] ^= 1;
            assert_eq!(s.auf(&k), None);
        }
        // Whatever a server sends inside, nothing breaks.
        let mut z = 1u32;
        for i in 0..20_000 {
            let b: Vec<u8> = (0..i % 90).map(|k| { z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); if k == 0 { (z >> 24) as u8 % 12 } else { (z >> 24) as u8 } }).collect();
            let _ = (lies(&s, &Schreiber(vec![0xFF]).stueck(&s.zu(&b).unwrap()).0), geheimnis(&b), menschen(20, &b, false), menschen(21, &b, true), gruppe(&b), beigetreten(&b));
        }
    }
    #[test]
    fn version_am_kanal() {
        assert_eq!(version_aus(b"a:b\0voicechat:client_state\0voicechat:secret"), Some(21));
        assert_eq!(version_aus(b"voicechat:update_state"), Some(20));
        assert_eq!(version_aus(b"minecraft:brand\0"), None);
    }
    #[test]
    fn adressen() {
        for (h, s, soll) in [
            ("", "mc.x.de:25565", ("mc.x.de", 1)), ("", "mc.x.de", ("mc.x.de", 1)), ("9", "mc.x.de", ("mc.x.de", 9)), ("v.de", "a", ("v.de", 1)),
            ("v.de:5", "a", ("v.de", 5)), ("[::1]:5", "a", ("::1", 5)), ("", "[::1]:25565", ("::1", 1)), ("", "::1", ("::1", 1)),
        ] {
            assert_eq!(adresse(h, s, 1), (soll.0.to_owned(), soll.1), "{h} {s}");
        }
    }
}
