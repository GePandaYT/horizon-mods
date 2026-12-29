//! The player's own cape, and the capes seen on others. There is no server: a cape travels inside
//! its wearer's skin ([`crate::versteck`]), which Mojang hands to everyone anyway.
use crate::bild::{Stueck, Umhang};
use crate::sprache::t as tr;
use crate::versteck;
use std::any::Any;
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::{Arc, LazyLock, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant, SystemTime};

const ORDNER: &str = "config/cape_club";
/// Capes remembered from other players.
const GEMERKT: usize = 300;

pub type Sitzung = Arc<dyn Any + Send + Sync>;
/// What only the game can do.
pub struct Bruecke {
    /// The account's skin as Mojang has it now, and whether its arms are slim.
    pub skin_holen: fn(&Sitzung) -> Result<(Vec<u8>, bool), String>,
    pub skin_setzen: fn(&Sitzung, &[u8], bool) -> Result<(), String>,
    pub png: fn(&[u8]) -> Option<(u32, u32, Vec<u8>)>,
    /// An old 64x32 skin in today's 64x64 form.
    pub neue_form: fn(u32, u32, &[u8]) -> Option<Vec<u8>>,
}
#[derive(Clone)]
pub struct Konto {
    pub name: String,
    pub uuid: u128,
    pub sitzung: Sitzung,
}
pub static BRUECKE: OnceLock<Bruecke> = OnceLock::new();
pub fn verbinde(b: Bruecke) {
    let _ = BRUECKE.set(b);
}
pub fn verbunden() -> bool {
    BRUECKE.get().is_some()
}

/// How long a cape's pictures stay in memory after they were last needed.
const RUHE: Duration = Duration::from_secs(15);
enum Offen {
    Zu,
    Laedt,
    Da(Arc<Umhang>, Instant),
    Kaputt,
}
/// A cape in the small form it is kept in. Its pictures are a hundred to a thousand times that, so
/// they are unpacked, beside the game, only while something needs them.
#[derive(Clone)]
pub struct Cape {
    pub id: String,
    pub gepackt: Arc<[u8]>,
    /// Finer than the game's own capes.
    pub foto: bool,
    /// How many pictures, and how many milliseconds each one shows.
    pub bilder: usize,
    ms: u16,
    offen: Arc<Mutex<Offen>>,
}
impl Cape {
    /// One from outside: unpacked right away, to see that it is whole.
    pub fn neu(gepackt: Vec<u8>) -> Option<Self> {
        let umhang = Arc::new(versteck::entpacke(&gepackt)?);
        Self::mit(gepackt, Offen::Da(umhang, Instant::now()))
    }
    /// One from the own folder.
    fn zu(gepackt: Vec<u8>) -> Option<Self> {
        Self::mit(gepackt, Offen::Zu)
    }
    fn mit(gepackt: Vec<u8>, offen: Offen) -> Option<Self> {
        let (foto, bilder, ms) = versteck::kopf(&gepackt)?;
        let h = |start: u64| gepackt.iter().fold(start, |h, b| (h ^ u64::from(*b)).wrapping_mul(0x0000_0100_0000_01B3));
        let id = format!("{:016x}{:016x}", h(0xCBF2_9CE4_8422_2325), h(0x9E37_79B9_7F4A_7C15));
        Some(Self { id, gepackt: gepackt.into(), foto, bilder, ms, offen: Arc::new(Mutex::new(offen)) })
    }
    /// Which picture shows after this many milliseconds. Everyone counts from the same start.
    fn nummer(&self, seit: u128) -> usize {
        (seit / u128::from(self.ms) % self.bilder as u128) as usize
    }
    fn stand(&self) -> MutexGuard<'_, Offen> {
        self.offen.lock().unwrap_or_else(PoisonError::into_inner)
    }
    /// The pictures; `None` until they are unpacked, which this asks for.
    fn umhang(&self) -> Option<Arc<Umhang>> {
        let mut offen = self.stand();
        match &mut *offen {
            Offen::Da(u, zuletzt) => {
                *zuletzt = Instant::now();
                return Some(Arc::clone(u));
            }
            Offen::Laedt | Offen::Kaputt => return None,
            Offen::Zu => *offen = Offen::Laedt,
        }
        drop(offen);
        let c = self.clone();
        faden(move || {
            let neu = versteck::entpacke(&c.gepackt).map_or(Offen::Kaputt, |u| Offen::Da(Arc::new(u), Instant::now()));
            *c.stand() = neu;
        });
        None
    }
    fn ruhe(&self) {
        let mut offen = self.stand();
        if matches!(&*offen, Offen::Da(_, zuletzt) if zuletzt.elapsed() > RUHE) {
            *offen = Offen::Zu;
        }
    }
}
/// A cape seen on someone.
#[derive(Clone)]
pub struct Gesehen {
    pub cape: Cape,
    pub von: String,
    pub sterne: u8,
    pub weg: bool,
}
impl Gesehen {
    fn datei(&self) -> PathBuf {
        PathBuf::from(format!("{ORDNER}/gesehen/{}.cape", self.cape.id))
    }
    fn speichere(&self) {
        let von = self.von.as_bytes();
        let b = [&[self.sterne, u8::from(self.weg), von.len() as u8], von, &self.cape.gepackt].concat();
        let _ = std::fs::create_dir_all(format!("{ORDNER}/gesehen"));
        let _ = std::fs::write(self.datei(), b);
    }
    fn lies(b: &[u8]) -> Option<Self> {
        let (kopf, b) = b.split_at_checked(3)?;
        let (von, b) = b.split_at_checked(usize::from(kopf[2]))?;
        Some(Self { cape: Cape::zu(b.to_vec())?, von: String::from_utf8(von.to_vec()).ok()?, sterne: kopf[0].min(5), weg: kopf[1] == 1 })
    }
}
/// A player in view: the number the game gives them, who it is, which skin, and the name.
pub struct Spieler {
    pub nr: u32,
    pub uuid: u128,
    pub skin: Option<String>,
    pub name: Option<String>,
}

/// Who wears what at the moment.
#[derive(Default)]
pub struct Getragen {
    /// The player's number, whether it is oneself, and the picture's place; in order.
    pub wer: Vec<(u32, bool, String)>,
    /// Everything that has to stay in the game's texture sheet for it.
    pub orte: Vec<String>,
}
/// Worked out some twenty times a second; in the pictures between, it just stays on.
static GETRAGEN: Mutex<Option<(Instant, Arc<Getragen>)>> = Mutex::new(None);
fn anprobe() -> MutexGuard<'static, Option<(Instant, Arc<Getragen>)>> {
    GETRAGEN.lock().unwrap_or_else(PoisonError::into_inner)
}
/// `None` when it is time to work it out again, and then to [`trage`] it.
pub fn getragen() -> Option<Arc<Getragen>> {
    anprobe().as_ref().filter(|g| g.0.elapsed() < Duration::from_millis(40)).map(|g| Arc::clone(&g.1))
}
pub fn trage(mut neu: Getragen) -> Arc<Getragen> {
    neu.wer.sort();
    let neu = Arc::new(neu);
    *anprobe() = Some((Instant::now(), Arc::clone(&neu)));
    neu
}

#[derive(Default)]
pub struct Klub {
    pub andere: bool,
    pub konto: Option<Konto>,
    // <nur Cape Club>
    pub liste: crate::liste::Liste,
    // </nur Cape Club>
    pub eigener: Option<Cape>,
    /// The own cape shows in this game, also before others can see it.
    pub an: bool,
    pub gesehen: Vec<Gesehen>,
    /// What was found in each skin already looked at.
    skins: HashMap<String, Option<String>>,
    // <nur Cape Club>
    /// The skin others see on this player.
    mein_skin: Option<String>,
    // </nur Cape Club>
    geladen: bool,
    /// When the file with the own cape was last written, and when that was last looked at.
    stand: Option<SystemTime>,
    geschaut: Option<Instant>,
    /// What this game last put in the skin; `None` when it hasn't changed it.
    pub im_skin: Option<Option<Vec<u8>>>,
    /// The picture last put in each place of the sheet.
    gezeigt: HashMap<String, usize>,
    pub arbeitet: bool,
    pub meldung: Option<(String, bool, Instant)>,
}

static KLUB: LazyLock<Mutex<Klub>> = LazyLock::new(Default::default);
pub fn klub() -> MutexGuard<'static, Klub> {
    KLUB.lock().unwrap_or_else(PoisonError::into_inner)
}
pub fn faden(f: impl FnOnce() + Send + 'static) {
    let _ = std::thread::Builder::new().name("cape-club".into()).spawn(f);
}

/// Where a piece of a cape lies in the game's texture sheet.
pub fn ort(id: &str, was: Stueck) -> String {
    match was {
        // The game gives names under `capes/` a cape's half of the place.
        Stueck::Grund => format!("capes/cape_club_{id}"),
        Stueck::Kachel(k) => format!("skins/cape_club_{id}_{k}"),
        Stueck::Vorschau => format!("skins/cape_club_{id}_v"),
    }
}
/// Where the six tiles lie that go with a cape drawn from `grund`, if it is a photo of ours.
pub fn kacheln<T>(grund: &str, platz: impl Fn(&str) -> Option<T>) -> Option<[T; 6]> {
    let mut name = ort(grund.strip_prefix("capes/cape_club_")?, Stueck::Kachel(0));
    let mut alle = Vec::with_capacity(6);
    for k in ['0', '1', '2', '3', '4', '5'] {
        name.pop();
        name.push(k);
        alle.push(platz(&name)?);
    }
    alle.try_into().ok()
}
/// A piece the game has to have ready, and which picture of the cape it shows now.
pub struct Ablage {
    pub ort: String,
    was: Stueck,
    cape: Cape,
    nr: usize,
}
impl Ablage {
    /// `None` while it is still being unpacked.
    pub fn rgba(&self) -> Option<Vec<u8>> {
        Some(self.cape.umhang()?.stueck(self.nr, self.was))
    }
}
/// What of a cape is wanted.
#[derive(Clone, Copy, PartialEq)]
pub enum Wunsch {
    Ganz,
    Klein,
}

impl Klub {
    pub fn sage(&mut self, text: impl Into<String>, schlecht: bool) {
        self.meldung = Some((text.into(), schlecht, Instant::now()));
    }
    fn lade(&mut self) {
        if std::mem::replace(&mut self.geladen, true) {
            return;
        }
        self.frische_auf();
        faden(|| {
            let Ok(dateien) = std::fs::read_dir(format!("{ORDNER}/gesehen")) else { return };
            for d in dateien.flatten().take(GEMERKT) {
                if let Some(g) = std::fs::read(d.path()).ok().and_then(|b| Gesehen::lies(&b)) {
                    let mut k = klub();
                    if !k.gesehen.iter().any(|h| h.cape.id == g.cape.id) {
                        k.gesehen.push(g);
                    }
                }
            }
        });
    }
    /// The own cape can also be changed by the main menu (Better Menu keeps it in the same file).
    fn frische_auf(&mut self) {
        if self.geschaut.is_some_and(|g| g.elapsed() < Duration::from_secs(1)) {
            return;
        }
        self.geschaut = Some(Instant::now());
        self.alle().for_each(Cape::ruhe);
        let datei = format!("{ORDNER}/eigen.cape");
        let Some(stand) = std::fs::metadata(&datei).and_then(|m| m.modified()).ok() else { return };
        if self.stand.replace(stand) != Some(stand)
            && let Ok(b) = std::fs::read(&datei)
            && let Some((an, b)) = b.split_first()
        {
            self.an = *an == 1;
            if self.eigener.as_ref().is_none_or(|e| *e.gepackt != *b) {
                self.eigener = Cape::neu(b.to_vec()).or_else(|| self.eigener.take());
            }
        }
    }
    /// What the menu needs before it shows anything.
    pub fn bereite_vor(&mut self) {
        self.lade();
        self.frische_auf();
    }
    pub fn merke(&mut self) {
        if let Some(c) = &self.eigener {
            let _ = std::fs::create_dir_all(ORDNER);
            let _ = std::fs::write(format!("{ORDNER}/eigen.cape"), [&[u8::from(self.an)], &*c.gepackt].concat());
            self.stand = std::fs::metadata(format!("{ORDNER}/eigen.cape")).and_then(|m| m.modified()).ok();
        }
    }
    fn alle(&self) -> impl Iterator<Item = &Cape> {
        let alle = self.eigener.iter().chain(self.gesehen.iter().map(|g| &g.cape));
        // <nur Cape Club>
        let alle = alle.chain(self.liste.capes.iter().map(|e| &e.cape));
        // </nur Cape Club>
        alle
    }
    fn cape(&self, id: &str) -> Option<&Cape> {
        self.alle().find(|c| c.id == id)
    }

    /// Who gets which cape. `pixel` reads a skin the game has loaded.
    pub fn verteile(&mut self, ich: u128, alle: &[Spieler], pixel: &dyn Fn(&str) -> Option<Vec<u8>>) -> Vec<(u128, String)> {
        self.bereite_vor();
        let mut aus = Vec::new();
        for s in alle {
            let Some(skin) = s.skin.as_deref().filter(|_| self.andere || s.uuid == ich) else { continue };
            // <nur Cape Club>
            if s.uuid == ich && self.mein_skin.as_deref() != Some(skin) {
                self.mein_skin = Some(skin.to_owned());
            }
            // </nur Cape Club>
            if !self.skins.contains_key(skin) {
                let Some(p) = pixel(skin) else { continue };
                if self.skins.len() > 5000 {
                    self.skins.clear();
                }
                // Looked at once; the cape itself is unpacked beside the game.
                self.skins.insert(skin.to_owned(), None);
                if let Some(b) = versteck::lies(&p) {
                    let (skin, von, eigen) = (skin.to_owned(), s.name.clone().unwrap_or_default(), s.uuid == ich);
                    faden(move || {
                        if let Some(c) = Cape::neu(b) {
                            klub().finde(skin, c, von, eigen);
                        }
                    });
                }
            }
            if s.uuid == ich && self.an && self.eigener.is_some() {
                continue;
            }
            if let Some(Some(id)) = self.skins.get(skin)
                && !self.gesehen.iter().any(|g| g.weg && g.cape.id == *id)
                && self.cape(id).is_some()
            {
                aus.push((s.uuid, id.clone()));
            }
        }
        if self.an
            && let Some(c) = &self.eigener
        {
            aus.push((ich, c.id.clone()));
        }
        aus
    }
    // <nur Cape Club>
    /// Whether the own cape is in the skin everyone gets; `None` while that isn't known.
    pub fn fuer_alle(&self) -> Option<bool> {
        let c = self.eigener.as_ref()?;
        match &self.im_skin {
            Some(da) => Some(da.as_deref() == Some(&*c.gepackt)),
            None => self.skins.get(self.mein_skin.as_ref()?).map(|da| da.as_ref() == Some(&c.id)),
        }
    }
    // </nur Cape Club>
    fn finde(&mut self, skin: String, c: Cape, von: String, eigen: bool) {
        self.skins.insert(skin, Some(c.id.clone()));
        if eigen && self.eigener.is_some() || self.eigener.as_ref().is_some_and(|e| e.id == c.id) || self.gesehen.iter().any(|g| g.cape.id == c.id) {
            return;
        }
        if eigen {
            // Put on with another computer.
            self.eigener = Some(c);
            self.an = true;
            self.merke();
            return;
        }
        if self.gesehen.len() >= GEMERKT
            && let Some(n) = self.gesehen.iter().position(|g| g.sterne == 0 && !g.weg)
        {
            let _ = std::fs::remove_file(self.gesehen.remove(n).datei());
        }
        let g = Gesehen { cape: c, von: von.chars().take(16).collect(), sterne: 0, weg: false };
        g.speichere();
        self.gesehen.push(g);
    }

    /// The pieces the game must have for these capes, `platz` at most. Those that show another
    /// picture than last time come with `true`.
    pub fn ablagen(&mut self, wer: &[(String, Wunsch)], platz: usize) -> Vec<(Ablage, bool)> {
        let seit = SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map_or(0, |d| d.as_millis());
        let mut aus: Vec<(Ablage, bool)> = Vec::new();
        for (id, wunsch) in wer {
            let Some(cape) = self.cape(id).cloned() else { continue };
            let nr = cape.nummer(seit);
            let was: Vec<Stueck> = match (cape.foto, wunsch) {
                (true, Wunsch::Klein) => vec![Stueck::Vorschau],
                (true, Wunsch::Ganz) => std::iter::once(Stueck::Grund).chain((0..6).map(Stueck::Kachel)).collect(),
                _ => vec![Stueck::Grund],
            };
            for (n, was) in was.into_iter().enumerate() {
                let ort = ort(id, was);
                if aus.iter().any(|a| a.0.ort == ort) {
                    continue;
                }
                // Too many at once: the coarse picture still, the fine one for the first few.
                if aus.len() >= platz && n > 0 {
                    break;
                }
                let anders = self.gezeigt.get(&ort) != Some(&nr) && cape.umhang().is_some();
                if anders {
                    self.gezeigt.insert(ort.clone(), nr);
                }
                aus.push((Ablage { ort, was, cape: cape.clone(), nr }, anders));
            }
        }
        if self.gezeigt.len() > 4000 {
            self.gezeigt.clear();
        }
        aus
    }

    pub fn zahl_getroffen(&self) -> usize {
        self.gesehen.iter().filter(|g| !g.weg).count()
    }
    pub fn getroffen(&self) -> Vec<&Gesehen> {
        let mut l: Vec<_> = self.gesehen.iter().filter(|g| !g.weg).collect();
        l.sort_by_cached_key(|g| (5 - g.sterne, g.von.to_lowercase(), &g.cape.id));
        l
    }
    // <nur Cape Club>
    fn aendere(&mut self, id: &str, f: impl FnOnce(&mut Gesehen)) {
        if let Some(g) = self.gesehen.iter_mut().find(|g| g.cape.id == id) {
            f(g);
            g.speichere();
        }
    }
    pub fn bewerte(&mut self, id: &str, sterne: u8) {
        // The same star again takes the rating back.
        self.aendere(id, |g| g.sterne = if g.sterne == sterne { 0 } else { sterne });
    }
    pub fn blende_aus(&mut self, id: &str) {
        self.aendere(id, |g| g.weg = true);
    }
    // </nur Cape Club>
    /// Someone else's cape becomes the player's own.
    pub fn nimm(&mut self, id: &str) {
        self.eigener = self.cape(id).cloned();
        self.an = true;
        self.merke();
    }

    /// Does something slow beside the game; only one such thing at a time.
    pub fn tue(&mut self, was: impl FnOnce() -> Result<Option<String>, String> + Send + 'static) {
        if std::mem::replace(&mut self.arbeitet, true) {
            return;
        }
        faden(move || {
            let r = was();
            let mut k = klub();
            k.arbeitet = false;
            match r {
                Ok(Some(t)) => k.sage(t, false),
                Ok(None) => {}
                Err(t) => k.sage(t, true),
            }
        });
    }
    pub fn nimm_datei(&mut self, pfad: PathBuf) {
        self.tue(move || lies_datei(&pfad));
    }
    pub fn frage_datei(&mut self) {
        self.tue(|| crate::datei::waehle_bild()?.map_or(Ok(None), |p| lies_datei(&p)));
    }
    /// Puts the own cape in the account's skin, or takes it out: then everyone with this mod sees
    /// it (or doesn't any more).
    pub fn in_den_skin(&mut self, hinein: bool) {
        let Some(konto) = self.konto.clone() else {
            return self.sage(tr("Dafür musst du mit deinem Minecraft-Konto angemeldet sein.", "You have to be signed in to Minecraft for that."), true);
        };
        let cape = if hinein { self.eigener.as_ref().map(|c| c.gepackt.clone()) } else { None };
        if hinein && cape.is_none() {
            return;
        }
        self.tue(move || {
            lade_hoch(&konto.sitzung, cape.as_deref())?;
            let mut k = klub();
            k.an = hinein;
            k.im_skin = Some(cape.map(|c| c.to_vec()));
            k.merke();
            Ok(Some(if hinein {
                tr("Fertig. Andere sehen es, sobald du neu auf den Server gehst.", "Done. Others see it once you rejoin the server.").into()
            } else {
                tr("Ausgezogen. Für andere gilt das, sobald du neu auf den Server gehst.", "Taken off; for others once you rejoin the server.").into()
            }))
        });
    }
}

fn lies_datei(pfad: &std::path::Path) -> Result<Option<String>, String> {
    let b = BRUECKE.get().ok_or_else(String::new)?;
    let zu_gross = || tr("Die Datei ist zu groß (höchstens 32 MB).", "The file is too big (32 MB at most).").to_owned();
    let nichts = || tr("Daraus wird kein Cape. Nimm ein PNG, JPG, WebP oder GIF.", "That can't become a cape. Use a PNG, JPG, WebP or GIF.").to_owned();
    if std::fs::metadata(pfad).map_err(|_| nichts())?.len() > 32 << 20 {
        return Err(zu_gross());
    }
    let datei = std::fs::read(pfad).map_err(|_| nichts())?;
    let umhang = Umhang::aus_datei(&datei, |d| (b.png)(d)).ok_or_else(nichts)?;
    // Through the small form once, so the player sees what the others will.
    let cape = versteck::packe(&umhang).and_then(Cape::neu).ok_or_else(nichts)?;
    let mut k = klub();
    k.eigener = Some(cape);
    k.an = true;
    k.merke();
    Ok(None)
}

fn lade_hoch(konto: &Sitzung, cape: Option<&[u8]>) -> Result<(), String> {
    let b = BRUECKE.get().ok_or_else(String::new)?;
    let hole = || -> Result<(Vec<u8>, Vec<u8>, bool), String> {
        let (png, schmal) = (b.skin_holen)(konto)?;
        let (w, h, p) = (b.png)(&png).ok_or(tr("Dein Skin lässt sich nicht lesen.", "Your skin can't be read."))?;
        let p = if (w, h) == (64, 64) { Some(p) } else { (b.neue_form)(w, h, &p) };
        Ok((png, p.ok_or(tr("Dein Skin hat eine Größe, die nicht geht.", "Your skin has a size that doesn't work."))?, schmal))
    };
    let (png, mut skin, schmal) = hole()?;
    if versteck::lies(&skin).is_none() {
        if cape.is_none() {
            return Ok(());
        }
        // The skin as it was, just in case.
        let _ = std::fs::create_dir_all(ORDNER);
        let _ = std::fs::write(format!("{ORDNER}/skin-vorher.png"), &png);
    }
    if !versteck::lege(&mut skin, cape) {
        return Err(tr("Das Cape passt nicht in den Skin.", "The cape doesn't fit in the skin.").into());
    }
    (b.skin_setzen)(konto, &versteck::png(64, 64, &skin), schmal)?;
    // Mojang saves the picture anew: did the cape come through?
    std::thread::sleep(Duration::from_millis(if cfg!(test) { 1 } else { 1500 }));
    if let (Some(c), Ok((_, da, _))) = (cape, hole())
        && versteck::lies(&da).as_deref() != Some(c)
    {
        return Err(tr("Der Skin ist oben, aber das Cape kam nicht mit an. Versuch es gleich nochmal.", "The skin is up, but the cape didn't come through. Try again in a moment.").into());
    }
    Ok(())
}

#[cfg(test)]
pub mod tests {
    use super::*;
    static MOJANG: Mutex<Vec<u8>> = Mutex::new(Vec::new());
    pub fn warte(bis: impl Fn(&Klub) -> bool) {
        for _ in 0..500 {
            if bis(&klub()) {
                return;
            }
            std::thread::sleep(Duration::from_millis(20));
        }
        panic!("{:?}", klub().meldung.as_ref().map(|m| &m.0));
    }
    fn als_raw(p: &[u8]) -> Vec<u8> {
        [b"roh", p].concat()
    }
    #[test]
    fn alle_zaehlen_gleich() {
        let bild = |v: u8| crate::bild::Bild { klein: vec![v; crate::bild::GROSS], fein: None };
        let c = Cape::neu(versteck::packe(&Umhang::neu(vec![bild(9), bild(99), bild(200)], 100).unwrap()).unwrap()).unwrap();
        assert_eq!([0, 99, 100, 299, 300].map(|t| c.nummer(t)), [0, 0, 1, 2, 0]);
        assert!(versteck::kopf(&[2, 13, 0, 0]).is_none() && versteck::kopf(&[1, 0, 0, 0]).is_none() && versteck::kopf(&[0]).is_none());
        assert_eq!(versteck::kopf(&[1, 2, 0, 0]), Some((false, 2, 50)));
    }
    /// One uploads, another one with this mod sees it, with nothing but the skin between them.
    #[test]
    fn vom_einen_zum_anderen() {
        let _ = std::fs::remove_dir_all(ORDNER);
        let alt: Vec<u8> = (0..64 * 64 * 4).map(|i| (i % 239) as u8).collect();
        *MOJANG.lock().unwrap() = als_raw(&alt);
        verbinde(Bruecke {
            skin_holen: |_| Ok((MOJANG.lock().unwrap().clone(), true)),
            skin_setzen: |_, png, schmal| {
                // The PNG ours writes holds the rows as they are.
                assert!(png.starts_with(b"\x89PNG") && schmal);
                let roh: Vec<u8> = png[33 + 8 + 2 + 5..][..64 * 257].chunks(257).flat_map(|z| z[1..].to_vec()).collect();
                *MOJANG.lock().unwrap() = als_raw(&roh);
                Ok(())
            },
            png: |b| match b.strip_prefix(b"roh") {
                Some(p) => Some((64, 64, p.to_vec())),
                None => Some((300, 200, (0..60000u32).flat_map(|i| [(i % 300 / 2) as u8, (i / 300) as u8, 80, 255]).collect())),
            },
            neue_form: |_, _, _| None,
        });
        crate::liste::verbinde(crate::liste::Bruecke { http: crate::liste::tests::http, ausweis: crate::liste::tests::ausweis });
        klub().lade();
        klub().konto = Some(Konto { name: "Anna".into(), uuid: 1, sitzung: Arc::new(()) });
        klub().andere = true;
        let pfad = std::env::temp_dir().join("cape_club_probe.png");
        std::fs::write(&pfad, b"x").unwrap();
        klub().nimm_datei(pfad);
        warte(|k| k.eigener.is_some() && !k.arbeitet);
        assert!(klub().eigener.as_ref().unwrap().foto);
        klub().in_den_skin(true);
        warte(|k| !k.arbeitet);
        assert!(!klub().meldung.as_ref().unwrap().1, "{}", klub().meldung.as_ref().unwrap().0);
        assert!(std::path::Path::new(ORDNER).join("skin-vorher.png").exists());

        // Someone else looks at that skin.
        let cape = klub().eigener.take().unwrap();
        klub().an = false;
        let spieler = || [Spieler { nr: 1, uuid: 5, skin: Some("skins/a".into()), name: Some("Anna".into()) }, Spieler { nr: 2, uuid: 9, skin: Some("skins/ohne".into()), name: None }];
        let pixel = |ort: &str| if ort == "skins/a" { MOJANG.lock().unwrap().strip_prefix(b"roh").map(<[u8]>::to_vec) } else { Some(vec![3; 16384]) };
        klub().verteile(9, &spieler(), &pixel);
        warte(|k| k.gesehen.len() == 1);
        assert_eq!(klub().verteile(9, &spieler(), &pixel), [(5, cape.id.clone())]);
        assert_eq!(klub().gesehen[0].von, "Anna");
        let id = cape.id.clone();
        let ganz = [(id.clone(), Wunsch::Ganz), (id.clone(), Wunsch::Klein)];
        let erst = klub().ablagen(&ganz, 50);
        assert_eq!(erst.len(), 8);
        assert!(erst.iter().all(|a| a.1 && a.0.rgba().unwrap().len() == 16384));
        assert!(klub().ablagen(&ganz, 50).iter().all(|a| !a.1), "nothing new to upload");
        assert_eq!(klub().ablagen(&ganz, 3).len(), 4, "the coarse ones always");
        // From the folder it comes packed, and is unpacked when it is wanted.
        {
            let mut k = klub();
            let g = Gesehen::lies(&std::fs::read(k.gesehen[0].datei()).unwrap()).unwrap();
            assert!(g.cape.id == id && g.cape.foto && g.cape.bilder == 1 && matches!(*g.cape.stand(), Offen::Zu));
            k.gesehen[0] = g;
            k.gezeigt.clear();
            assert!(k.ablagen(&ganz, 50).iter().all(|a| !a.1 && a.0.rgba().is_none()));
        }
        warte(|k| k.gesehen[0].cape.umhang().is_some());
        assert!(klub().ablagen(&ganz, 50).iter().all(|a| a.1));
        // What others see: nothing is known of the own skin yet, then that the cape is in it.
        {
            let mut k = klub();
            (k.im_skin, k.eigener, k.an) = (None, Some(cape.clone()), true);
            k.mein_skin = None;
            assert_eq!(k.fuer_alle(), None);
            let ich = [Spieler { nr: 1, uuid: 7, skin: Some("skins/a".into()), name: None }];
            assert_eq!(k.verteile(7, &ich, &pixel), [(7, id.clone())]);
            assert_eq!(k.fuer_alle(), Some(true));
            let ohne = [Spieler { nr: 1, uuid: 7, skin: Some("skins/ohne".into()), name: None }];
            k.verteile(7, &ohne, &pixel);
            assert_eq!(k.fuer_alle(), Some(false));
            (k.eigener, k.an, k.im_skin) = (None, false, None);
        }
        klub().bewerte(&id, 4);
        assert_eq!(Gesehen::lies(&std::fs::read(klub().gesehen[0].datei()).unwrap()).unwrap().sterne, 4);
        klub().blende_aus(&id);
        assert!(klub().verteile(9, &spieler(), &pixel).is_empty() && klub().getroffen().is_empty());
        klub().in_den_skin(false);
        warte(|k| !k.arbeitet);
        assert!(versteck::lies(&pixel("skins/a").unwrap()).is_none());
        assert_eq!(pixel("skins/a").unwrap()[(20 * 64 + 20) * 4..][..4], alt[(20 * 64 + 20) * 4..][..4]);
        klub().eigener = Some(cape);
        crate::liste::tests::rundgang();
        let _ = std::fs::remove_dir_all("config");
    }
}
