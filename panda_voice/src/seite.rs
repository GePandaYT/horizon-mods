//! The screen: people, groups and settings on black glass.
use crate::geraete;
use crate::sprache::t as tr;
use crate::stube::{Stube, UMGEBUNG, Weg};
use crate::funk::sperre;
use crate::ton::Filter;
use mod_api::{CursorShape, DrawContext, FocusKind};
use std::sync::Mutex;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Instant;

type R = [f32; 4];
fn drin(r: R, p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] < r[0] + r[2] && p[1] < r[1] + r[3]
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Ort {
    Leute,
    Gruppen,
    Neu,
    Passwort(u128),
    Regler,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Schieber {
    Mensch(u128),
    Schwelle,
    Mikro,
    Alle,
}
impl Schieber {
    fn grenzen(self) -> [f32; 2] {
        match self {
            Self::Schwelle => [-70.0, -10.0],
            Self::Mikro => [-12.0, 18.0],
            _ => [0.0, 2.0],
        }
    }
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tat {
    Geh(Ort),
    Zu,
    Ziehe(Schieber),
    Still(u128),
    Beitreten(u128),
    Verlassen,
    Feld(usize),
    GruppenArt(u8),
    Fertig,
    Geraet(usize, i32),
    Taste(bool),
    Filter(u8),
    Auto,
    Ohne,
    Test,
    Stumm,
    Taub,
}
#[derive(Clone, Debug, PartialEq)]
enum Art {
    Haupt,
    Leise,
    Reiter(bool),
    /// One of several to choose from.
    Wahl(bool),
    Schalter(bool),
    Schieber(f32, String),
    Feld(bool),
    Zeile,
}
struct Teil {
    r: R,
    tat: Tat,
    text: String,
    art: Art,
    an: bool,
}

pub struct Seite {
    pub ort: Ort,
    ab: usize,
    felder: [String; 2],
    feld: usize,
    art: u8,
    ziehe: Option<(Schieber, R)>,
    groesse: [f32; 2],
    start: Instant,
    pub zu: bool,
}
impl Default for Seite {
    fn default() -> Self {
        Self { ort: Ort::Leute, ab: 0, felder: Default::default(), feld: 0, art: 0, ziehe: None, groesse: [427.0, 240.0], start: Instant::now(), zu: false }
    }
}
const WEISS: u32 = 0xFFFF_FFFF;
const GRAU: u32 = 0xFF9A_9A9E;
const MATT: u32 = 0xFF6A_6A70;
const GRUEN: u32 = 0xFF9B_E8A8;
const ROT: u32 = 0xFFFF_8A80;
const HOCH: f32 = 22.0;
/// The devices' names, asked for beside the game.
static NAMEN: Mutex<[Vec<String>; 2]> = Mutex::new([Vec::new(), Vec::new()]);
const LAENGE: [usize; 2] = [24, 32];

impl Seite {
    pub fn oeffne(&mut self) {
        self.ziehe = None;
        self.ab = 0;
        if matches!(self.ort, Ort::Neu | Ort::Passwort(_)) {
            self.ort = Ort::Gruppen;
        }
        let _ = std::thread::Builder::new().name("panda-voice-names".into()).spawn(|| {
            let n = geraete::namen();
            *sperre(&NAMEN) = n;
        });
    }
    fn rahmen(&self) -> R {
        let [w, h] = self.groesse;
        let (b, hh) = ((w - 16.0).min(360.0), (h - 16.0).min(224.0));
        [((w - b) / 2.0).floor(), ((h - hh) / 2.0).floor(), b, hh]
    }
    /// How many rows of people or groups fit.
    fn zeilen(&self, von: f32) -> usize {
        ((self.rahmen()[3] - von - 32.0) / HOCH).max(1.0) as usize
    }
    fn leute(&self, s: &Stube) -> Vec<(crate::protokoll::Mensch, Option<f64>)> {
        let mut l = s.andere();
        if self.ort == Ort::Gruppen {
            l.retain(|(m, _)| m.gruppe.is_some() && m.gruppe == s.meine);
        }
        l
    }
    fn gruppen(&self, s: &Stube) -> Vec<crate::protokoll::Gruppe> {
        let mut g: Vec<_> = s.gruppen.values().filter(|g| !g.versteckt).cloned().collect();
        g.sort_by_key(|g| g.name.to_lowercase());
        g
    }
    fn liste_ab(&self, s: &Stube) -> Option<(f32, usize)> {
        match self.ort {
            Ort::Leute => Some((34.0, self.leute(s).len())),
            Ort::Gruppen if s.meine.is_some() => Some((50.0, self.leute(s).len())),
            Ort::Gruppen => Some((34.0, self.gruppen(s).len())),
            _ => None,
        }
    }

    /// Everything that can be clicked, the one source for drawing and clicking.
    fn teile(&self, s: &Stube) -> Vec<Teil> {
        let [x, y, b, h] = self.rahmen();
        let mut alle = Vec::new();
        let mut dazu = |r: R, tat: Tat, text: &str, art: Art, an: bool| alle.push(Teil { r, tat, text: text.to_owned(), art, an });
        let in_gruppen = matches!(self.ort, Ort::Gruppen | Ort::Neu | Ort::Passwort(_));
        dazu([x + 12.0, y + 8.0, 70.0, 18.0], Tat::Geh(Ort::Leute), tr("Leute", "People"), Art::Reiter(self.ort == Ort::Leute), true);
        dazu([x + 86.0, y + 8.0, 70.0, 18.0], Tat::Geh(Ort::Gruppen), tr("Gruppen", "Groups"), Art::Reiter(in_gruppen), true);
        dazu([x + 160.0, y + 8.0, 76.0, 18.0], Tat::Geh(Ort::Regler), tr("Einstellungen", "Settings"), Art::Reiter(self.ort == Ort::Regler), true);
        dazu([x + b - 26.0, y + 8.0, 16.0, 16.0], Tat::Zu, "x", Art::Leise, true);
        let unten = y + h - 26.0;
        let stumm = s.regeln.stumm;
        dazu([x + b - 82.0, unten, 70.0, 18.0], Tat::Taub, if s.taub { tr("Ton ist aus", "Sound is off") } else { tr("Ton an", "Sound on") }, if s.taub { Art::Haupt } else { Art::Leise }, true);
        dazu([x + b - 156.0, unten, 70.0, 18.0], Tat::Stumm, if stumm { tr("Mikro ist aus", "Mic is off") } else { tr("Mikro an", "Mic on") }, if stumm { Art::Haupt } else { Art::Leise }, true);
        let innen = b - 24.0;
        let gruppe = self.ort == Ort::Gruppen && s.meine.is_some();
        if self.ort == Ort::Leute || gruppe {
            let von = if gruppe { 50.0 } else { 34.0 };
            for (i, (m, _)) in self.leute(s).iter().skip(self.ab).take(self.zeilen(von)).enumerate() {
                let zy = y + von + i as f32 * HOCH;
                let (l, still) = s.laut.get(&m.uuid).copied().unwrap_or((1.0, false));
                dazu([x + b - 176.0, zy + 3.0, 98.0, 14.0], Tat::Ziehe(Schieber::Mensch(m.uuid)), "", Art::Schieber(l / 2.0, if still { "–".into() } else { format!("{:.0}%", l * 100.0) }), !still);
                dazu([x + b - 72.0, zy + 2.0, 60.0, 16.0], Tat::Still(m.uuid), if still { tr("Stumm", "Muted") } else { tr("Hörbar", "Audible") }, if still { Art::Haupt } else { Art::Leise }, true);
            }
        }
        match self.ort {
            Ort::Gruppen if gruppe => dazu([x + b - 92.0, y + 31.0, 80.0, 16.0], Tat::Verlassen, tr("Verlassen", "Leave"), Art::Leise, true),
            Ort::Gruppen => {
                for (i, g) in self.gruppen(s).iter().skip(self.ab).take(self.zeilen(34.0)).enumerate() {
                    dazu([x + 12.0, y + 34.0 + i as f32 * HOCH, innen, HOCH - 2.0], Tat::Beitreten(g.id), &g.name, Art::Zeile, s.gruppen_an());
                }
                dazu([x + 12.0, unten, 84.0, 18.0], Tat::Geh(Ort::Neu), tr("Neue Gruppe", "New group"), Art::Haupt, s.gruppen_an());
            }
            Ort::Neu => {
                dazu([x + 100.0, y + 40.0, b - 112.0, 16.0], Tat::Feld(0), &self.felder[0], Art::Feld(self.feld == 0), true);
                dazu([x + 100.0, y + 62.0, b - 112.0, 16.0], Tat::Feld(1), &self.felder[1], Art::Feld(self.feld == 1), true);
                let je = (b - 112.0) / 3.0;
                for (i, t) in [tr("Normal", "Normal"), tr("Offen", "Open"), tr("Unter uns", "Isolated")].into_iter().enumerate() {
                    dazu([x + 100.0 + i as f32 * je, y + 84.0, je - 2.0, 16.0], Tat::GruppenArt(i as u8), t, Art::Wahl(self.art == i as u8), true);
                }
                dazu([x + 100.0, y + 134.0, b - 112.0, 20.0], Tat::Fertig, tr("Gruppe erstellen", "Create group"), Art::Haupt, !self.felder[0].trim().is_empty() && s.gruppen_an());
                dazu([x + 12.0, unten, 60.0, 18.0], Tat::Geh(Ort::Gruppen), tr("Zurück", "Back"), Art::Leise, true);
            }
            Ort::Passwort(_) => {
                dazu([x + 100.0, y + 62.0, b - 112.0, 16.0], Tat::Feld(1), &self.felder[1], Art::Feld(true), true);
                dazu([x + 100.0, y + 90.0, b - 112.0, 20.0], Tat::Fertig, tr("Beitreten", "Join"), Art::Haupt, !self.felder[1].is_empty());
                dazu([x + 12.0, unten, 60.0, 18.0], Tat::Geh(Ort::Gruppen), tr("Zurück", "Back"), Art::Leise, true);
            }
            Ort::Regler => {
                let r = &s.regeln;
                let (rx, rb) = (x + 130.0, b - 142.0);
                let zeile = |i: usize| y + 33.0 + i as f32 * 18.0;
                for (i, _) in [&r.ein, &r.aus].into_iter().enumerate() {
                    dazu([rx, zeile(i), 16.0, 16.0], Tat::Geraet(i, -1), "<", Art::Leise, true);
                    dazu([rx + rb - 16.0, zeile(i), 16.0, 16.0], Tat::Geraet(i, 1), ">", Art::Leise, true);
                }
                let h2 = rb / 2.0;
                dazu([rx, zeile(2), h2 - 1.0, 16.0], Tat::Taste(true), tr("Mit Taste", "Push to talk"), Art::Wahl(r.taste), true);
                dazu([rx + h2 + 1.0, zeile(2), h2 - 1.0, 16.0], Tat::Taste(false), tr("Automatisch", "Voice activated"), Art::Wahl(!r.taste), true);
                let schieber = |art: Schieber, w: f32, t: String| { let [a, b] = art.grenzen(); (Tat::Ziehe(art), Art::Schieber((w - a) / (b - a), t)) };
                let (tat, art) = schieber(Schieber::Schwelle, r.schwelle, format!("{:.0} dB", r.schwelle));
                dazu([rx, zeile(3) + 1.0, rb, 14.0], tat, "", art, !r.taste);
                let (tat, art) = schieber(Schieber::Mikro, r.wunsch.mehr, format!("{:+.0} dB", r.wunsch.mehr));
                dazu([rx, zeile(4) + 1.0, rb, 14.0], tat, "", art, true);
                let h3 = rb / 3.0;
                for (i, t) in [tr("Aus", "Off"), tr("Leicht", "Light"), tr("Stark", "Strong")].into_iter().enumerate() {
                    dazu([rx + i as f32 * h3, zeile(5), h3 - 2.0, 16.0], Tat::Filter(i as u8), t, Art::Wahl(r.wunsch.filter as usize == i), true);
                }
                dazu([rx, zeile(6), rb, 16.0], Tat::Auto, "", Art::Schalter(r.wunsch.auto), true);
                let (tat, art) = schieber(Schieber::Alle, r.laut, format!("{:.0}%", r.laut * 100.0));
                dazu([rx, zeile(7) + 1.0, rb, 14.0], tat, "", art, true);
                dazu([rx, zeile(8), rb, 16.0], Tat::Ohne, "", Art::Schalter(s.ohne_server), true);
                dazu([x + 12.0, unten, 120.0, 18.0], Tat::Test, if r.test { tr("Test beenden", "Stop the test") } else { tr("Mikro testen", "Test the microphone") }, if r.test { Art::Haupt } else { Art::Leise }, true);
            }
            Ort::Leute => {}
        }
        alle
    }

    pub fn klick(&mut self, s: &mut Stube, maus: [f32; 2]) -> bool {
        let Some((tat, r)) = self.teile(s).into_iter().find(|t| t.an && drin(t.r, maus)).map(|t| (t.tat, t.r)) else { return false };
        match tat {
            Tat::Geh(o) => {
                if o == Ort::Neu {
                    self.felder = Default::default();
                    self.feld = 0;
                }
                self.ort = o;
                self.ab = 0;
            }
            Tat::Zu => self.zu = true,
            Tat::Ziehe(art) => {
                self.ziehe = Some((art, r));
                self.schiebe(s, maus);
            }
            Tat::Still(u) => {
                let e = s.laut.entry(u).or_insert((1.0, false));
                e.1 = !e.1;
            }
            Tat::Beitreten(id) => {
                if s.gruppen.get(&id).is_some_and(|g| g.schloss) {
                    self.felder[1].clear();
                    self.feld = 1;
                    self.ort = Ort::Passwort(id);
                } else {
                    s.tritt_bei(id, "");
                    self.ab = 0;
                }
            }
            Tat::Verlassen => s.verlasse(),
            Tat::Feld(i) => self.feld = i,
            Tat::GruppenArt(a) => self.art = a,
            Tat::Fertig => self.fertig(s),
            Tat::Geraet(i, um) => {
                let n = sperre(&NAMEN);
                let jetzt = if i == 0 { &mut s.regeln.ein } else { &mut s.regeln.aus };
                // The system's own choice first, then every device.
                let k = jetzt.as_ref().and_then(|j| n[i].iter().position(|n| n == j)).map_or(0, |k| k as i32 + 1);
                let neu = (k + um).rem_euclid(n[i].len() as i32 + 1);
                *jetzt = (neu > 0).then(|| n[i][neu as usize - 1].clone());
            }
            Tat::Taste(t) => s.regeln.taste = t,
            Tat::Filter(f) => s.regeln.wunsch.filter = [Filter::Aus, Filter::Leicht, Filter::Stark][usize::from(f)],
            Tat::Auto => s.regeln.wunsch.auto = !s.regeln.wunsch.auto,
            Tat::Ohne => s.ohne_server = !s.ohne_server,
            Tat::Test => s.regeln.test = !s.regeln.test,
            Tat::Stumm => s.regeln.stumm = !s.regeln.stumm,
            Tat::Taub => s.taub = !s.taub,
        }
        s.geaendert = true;
        true
    }
    fn fertig(&mut self, s: &mut Stube) {
        if !s.gruppen_an() {
            return;
        }
        match self.ort {
            Ort::Neu if !self.felder[0].trim().is_empty() => s.gruende(self.felder[0].trim(), &self.felder[1], self.art),
            Ort::Passwort(id) if !self.felder[1].is_empty() => s.tritt_bei(id, &self.felder[1]),
            _ => return,
        }
        self.felder = Default::default();
        self.ort = Ort::Gruppen;
        self.ab = 0;
    }
    pub fn schiebe(&mut self, s: &mut Stube, maus: [f32; 2]) -> bool {
        let Some((art, r)) = self.ziehe else { return false };
        let f = ((maus[0] - r[0] - 3.0) / (bahn(r) - 6.0)).clamp(0.0, 1.0);
        let [a, b] = art.grenzen();
        let w = a + (b - a) * f;
        let fein = |s: f32| (w / s).round() * s;
        match art {
            // It snaps to the middle, so that "as it is" is easy to find again.
            Schieber::Mensch(u) => s.laut.entry(u).or_insert((1.0, false)).0 = if (w - 1.0).abs() < 0.06 { 1.0 } else { fein(0.05) },
            Schieber::Alle => s.regeln.laut = if (w - 1.0).abs() < 0.06 { 1.0 } else { fein(0.05) },
            Schieber::Schwelle => s.regeln.schwelle = fein(1.0),
            Schieber::Mikro => s.regeln.wunsch.mehr = fein(1.0),
        }
        s.geaendert = true;
        true
    }
    pub fn los(&mut self) -> bool {
        self.ziehe.take().is_some()
    }
    pub fn zieht(&self) -> bool {
        self.ziehe.is_some()
    }
    pub fn rolle(&mut self, s: &Stube, um: i32) {
        if let Some((von, n)) = self.liste_ab(s) {
            self.ab = self.ab.saturating_add_signed(um as isize).min(n.saturating_sub(self.zeilen(von)));
        }
    }
    pub fn tippt(&self) -> bool {
        matches!(self.ort, Ort::Neu | Ort::Passwort(_))
    }
    pub fn zeichen(&mut self, c: char) {
        let tippt = self.tippt();
        let f = &mut self.felder[self.feld];
        if tippt && !c.is_control() && c != '§' && f.chars().count() < LAENGE[self.feld] {
            f.push(c);
        }
    }
    /// Whether the key was used.
    pub fn taste(&mut self, s: &mut Stube, name: &str) -> bool {
        if !self.tippt() {
            return false;
        }
        match name {
            "key.keyboard.backspace" => drop(self.felder[self.feld].pop()),
            "key.keyboard.tab" if self.ort == Ort::Neu => self.feld = 1 - self.feld,
            "key.keyboard.enter" | "key.keyboard.keypad.enter" => self.fertig(s),
            "key.keyboard.escape" => self.ort = Ort::Gruppen,
            _ => {}
        }
        // While typing, no key means anything else.
        true
    }

    pub fn zeichne(&mut self, draw: &mut dyn DrawContext, s: &Stube, maus: [f32; 2]) {
        self.groesse = draw.size();
        self.rolle(s, 0);
        let [x, y, b, h] = self.rahmen();
        draw.fill([0.0, 0.0, self.groesse[0], self.groesse[1]], 0x4000_0000);
        rund(draw, [x, y, b, h], 6.0, 0xD80A_0A0C);
        draw.fill([x + 12.0, y + 28.0, b - 24.0, 1.0], 0x20FF_FFFF);
        let gruppe = self.ort == Ort::Gruppen && s.meine.is_some();
        match self.ort {
            _ if self.ort == Ort::Leute || gruppe => {
                if gruppe {
                    let g = s.meine.and_then(|m| s.gruppen.get(&m));
                    draw.text(g.map_or("?", |g| &g.name), [x + 14.0, y + 35.0], WEISS, false);
                }
                let von = if gruppe { 50.0 } else { 34.0 };
                let leute = self.leute(s);
                for (i, (m, fern)) in leute.iter().skip(self.ab).take(self.zeilen(von)).enumerate() {
                    let zy = y + von + i as f32 * HOCH;
                    let redet = s.redet(m.uuid);
                    if redet {
                        rund(draw, [x + 12.0, zy, 16.0, 16.0], 3.0, GRUEN);
                    }
                    kopf(draw, m.uuid, &m.name, [x + 13.0, zy + 1.0, 14.0]);
                    links(draw, &m.name, [x + 33.0, zy, b - 216.0], if redet { GRUEN } else if m.fort { GRAU } else { WEISS });
                    let t = if m.fort {
                        tr("Hat keinen Voice-Chat", "Has no voice chat").to_owned()
                    } else if m.aus {
                        tr("Voice-Chat aus", "Voice chat off").to_owned()
                    } else if m.stumm {
                        tr("Mikro aus", "Mic off").to_owned()
                    } else {
                        fern.map_or_else(String::new, |f| format!("{f:.0} {}", tr("Blöcke", "blocks")))
                    };
                    links(draw, &t, [x + 33.0, zy + 9.0, b - 216.0], GRAU);
                }
                if leute.is_empty() {
                    let t = match (&s.weg, gruppe) {
                        (_, true) => tr("Du bist allein in dieser Gruppe.", "You are alone in this group."),
                        (Weg::Raum, _) => tr("Noch niemand mit dieser Mod hier. Sag deinen Freunden Bescheid!", "Nobody with this mod here yet. Tell your friends!"),
                        _ => tr("Hier stehen alle, mit denen du reden kannst.", "Everyone you can talk to is listed here."),
                    };
                    self.mitte(draw, t);
                }
                self.leiste(draw, leute.len(), von);
            }
            Ort::Gruppen => {
                let n = self.gruppen(s).len();
                if n == 0 {
                    self.mitte(draw, if s.gruppen_an() || !s.verbunden() {
                        tr("In einer Gruppe hört ihr euch überall, egal wie weit weg. Ohne Gruppe redest du mit allen in deiner Nähe.", "In a group you hear each other everywhere, however far apart. Without one you talk to everyone near you.")
                    } else {
                        tr("Dieser Server erlaubt keine Gruppen.", "This server doesn't allow groups.")
                    });
                }
                self.leiste(draw, n, 34.0);
            }
            Ort::Neu => {
                for (i, t) in [tr("Name", "Name"), tr("Passwort", "Password"), tr("Wer hört wen", "Who hears whom")].into_iter().enumerate() {
                    draw.text(t, [x + 14.0, y + 44.0 + 22.0 * i as f32], GRAU, false);
                }
                let t = match self.art {
                    0 => tr("Ihr hört auch Leute in eurer Nähe, die hören euch nicht.", "You also hear people near you; they don't hear you."),
                    1 => tr("Ihr und die Leute in eurer Nähe hört euch gegenseitig.", "You and people near you hear each other."),
                    _ => tr("Ihr hört nur euch und niemand sonst hört euch.", "You hear only each other, and nobody else hears you."),
                };
                for (i, z) in absatz(draw, t, b - 114.0).iter().enumerate() {
                    draw.text(z, [x + 100.0, y + 106.0 + 10.0 * i as f32], GRAU, false);
                }
            }
            Ort::Passwort(id) => {
                draw.text(s.gruppen.get(&id).map_or("", |g| &g.name), [x + 14.0, y + 40.0], WEISS, false);
                draw.text(tr("Passwort", "Password"), [x + 14.0, y + 66.0], GRAU, false);
            }
            Ort::Regler => {
                let namen = [
                    tr("Mikrofon", "Microphone"), tr("Lautsprecher", "Speakers"), tr("Sprechen", "Talking"), tr("Reagiert ab", "Reacts from"), tr("Mikro lauter", "Mic boost"),
                    tr("Rauschfilter", "Noise filter"), tr("Lautstärke angleichen", "Even out loudness"), tr("Alle anderen", "Everyone else"), tr("Auch ohne Server-Mod", "Without a server mod"),
                ];
                for (i, t) in namen.into_iter().enumerate() {
                    draw.text(t, [x + 14.0, y + 37.0 + 18.0 * i as f32], WEISS, false);
                }
                for (i, g) in [&s.regeln.ein, &s.regeln.aus].into_iter().enumerate() {
                    zentriert(draw, g.as_deref().unwrap_or(tr("Wie in Windows eingestellt", "System default")), [x + 148.0, y + 37.0 + 18.0 * i as f32, b - 178.0], WEISS);
                }
            }
            Ort::Leute => {}
        }
        for t in self.teile(s) {
            let hell = t.an && drin(t.r, maus);
            if t.an {
                draw.focus_target(t.r, FocusKind::Row);
            }
            if hell {
                draw.request_cursor(CursorShape::PointingHand);
            }
            let [kx, ky, kb, kh] = t.r;
            let mitte = ky + (kh - 8.0) / 2.0;
            let farbe = if t.an { WEISS } else { MATT };
            match &t.art {
                Art::Haupt => {
                    rund(draw, t.r, 3.0, if !t.an { 0x18FF_FFFF } else if hell { WEISS } else { 0xE8FF_FFFF });
                    zentriert(draw, &t.text, [kx, mitte, kb], if t.an { 0xFF0A_0A0C } else { MATT });
                }
                Art::Leise => {
                    rund(draw, t.r, 3.0, if hell { 0x38FF_FFFF } else { 0x16FF_FFFF });
                    zentriert(draw, &t.text, [kx, mitte, kb], farbe);
                }
                Art::Wahl(da) => {
                    rund(draw, t.r, 3.0, if *da { 0xE8FF_FFFF } else if hell { 0x38FF_FFFF } else { 0x16FF_FFFF });
                    zentriert(draw, &t.text, [kx, mitte, kb], if *da { 0xFF0A_0A0C } else { WEISS });
                }
                Art::Reiter(da) => {
                    zentriert(draw, &t.text, [kx, mitte, kb], if *da || hell { WEISS } else { GRAU });
                    if *da {
                        draw.fill([kx + 6.0, y + 27.0, kb - 12.0, 2.0], WEISS);
                    }
                }
                Art::Schalter(an) => {
                    let r = [kx + kb - 26.0, ky + 2.0, 24.0, 12.0];
                    rund(draw, r, 5.0, if *an { WEISS } else if hell { 0x50FF_FFFF } else { 0x38FF_FFFF });
                    rund(draw, [if *an { r[0] + 13.0 } else { r[0] + 1.0 }, r[1] + 1.0, 10.0, 10.0], 4.0, if *an { 0xFF0A_0A0C } else { 0xFFC8_C8CC });
                }
                Art::Schieber(f, text) => {
                    let lang = bahn(t.r);
                    let my = ky + kh / 2.0;
                    draw.fill([kx, my - 1.0, lang, 2.0], 0x38FF_FFFF);
                    let bis = 3.0 + (lang - 6.0) * f.clamp(0.0, 1.0);
                    if t.tat == Tat::Ziehe(Schieber::Schwelle) {
                        // What the microphone hears right now, against the mark.
                        let p = s.mund.pegel.lies();
                        let v = ((p + 70.0) / 60.0).clamp(0.0, 1.0);
                        draw.fill([kx, my - 2.0, lang * v, 4.0], if t.an && p > s.regeln.schwelle || !t.an { GRUEN } else { GRAU });
                    } else {
                        draw.fill([kx, my - 1.0, bis, 2.0], if t.an { WEISS } else { MATT });
                    }
                    if t.an {
                        rund(draw, [(kx + bis - 3.0).round(), my - 5.0, 6.0, 10.0], 2.0, WEISS);
                    }
                    draw.text(text, [kx + lang + 5.0, mitte], if t.an { WEISS } else { MATT }, false);
                }
                Art::Feld(da) => {
                    rund(draw, t.r, 3.0, if *da { 0x30FF_FFFF } else { 0x16FF_FFFF });
                    let mut z = if t.tat == Tat::Feld(1) { "•".repeat(t.text.chars().count()) } else { t.text.clone() };
                    let leer = z.is_empty();
                    if *da && self.start.elapsed().as_millis() / 500 % 2 == 0 {
                        z.push('_');
                    }
                    if leer && !da && t.tat == Tat::Feld(1) {
                        links(draw, tr("Ohne: jeder kann rein", "Without: anyone can join"), [kx + 5.0, mitte, kb - 8.0], MATT);
                    }
                    links(draw, &z, [kx + 5.0, mitte, kb - 8.0], WEISS);
                }
                Art::Zeile => {
                    rund(draw, t.r, 3.0, if hell { 0x30FF_FFFF } else { 0x12FF_FFFF });
                    let Tat::Beitreten(id) = t.tat else { continue };
                    let n = s.menschen.values().filter(|m| m.gruppe == Some(id)).count();
                    links(draw, &t.text, [kx + 6.0, mitte, kb - 130.0], farbe);
                    let g = &s.gruppen[&id];
                    let mut r = format!("{n} {}", if n == 1 { tr("Person", "person") } else { tr("Leute", "people") });
                    if g.schloss {
                        r = format!("{}, {r}", tr("mit Passwort", "password"));
                    }
                    let w = draw.text_width(&r);
                    draw.text(&r, [(kx + kb - 6.0 - w).round(), mitte], GRAU, false);
                }
            }
        }
        // Whether it works, or what just happened.
        let (text, farbe) = match s.meldung.as_ref().filter(|m| m.1.elapsed().as_secs() < 6) {
            Some(m) => (m.0.as_str(), ROT),
            None => { let (t, gut) = s.stand_text(); (t, if gut { GRUEN } else { GRAU }) }
        };
        let ab = match self.ort { Ort::Leute => 14.0, Ort::Regler => 138.0, _ if gruppe => 14.0, Ort::Gruppen => 102.0, _ => 78.0 };
        links(draw, text, [x + ab, y + h - 21.0, b - 160.0 - ab], farbe);
    }
    fn mitte(&self, draw: &mut dyn DrawContext, t: &str) {
        let [x, y, b, h] = self.rahmen();
        for (i, z) in absatz(draw, t, b - 90.0).iter().enumerate() {
            zentriert(draw, z, [x, y + h / 2.0 - 14.0 + 11.0 * i as f32, b], GRAU);
        }
    }
    fn leiste(&self, draw: &mut dyn DrawContext, n: usize, von: f32) {
        let [x, y, b, _] = self.rahmen();
        let z = self.zeilen(von);
        if n > z {
            let ganz = z as f32 * HOCH - 4.0;
            draw.fill([x + b - 7.0, y + von, 2.0, ganz], 0x18FF_FFFF);
            draw.fill([x + b - 7.0, y + von + ganz * self.ab as f32 / n as f32, 2.0, ganz * z as f32 / n as f32], 0x90FF_FFFF);
        }
    }
}
/// The part of a slider that slides; the rest is for its number.
fn bahn(r: R) -> f32 {
    r[2] - 34.0
}

/// In the game: right of the hotbar what the own microphone does, top left who is talking.
pub fn anzeige(draw: &mut dyn DrawContext, s: &Stube) {
    if s.leitung.is_none() {
        return;
    }
    let [w, h] = draw.size();
    let da = s.verbunden();
    let (bild, farbe, zu) = if s.taub {
        (&HOERER, ROT, true)
    } else if s.regeln.stumm {
        (&MIKRO, ROT, true)
    } else if s.mund.sendet.load(Relaxed) {
        (&MIKRO, GRUEN, false)
    } else {
        (&MIKRO, if da { 0x90FF_FFFF } else { 0x40FF_FFFF }, false)
    };
    let [x, y] = [(w / 2.0 + 122.0).min(w - 20.0).floor(), h - 19.0];
    rund(draw, [x, y, 16.0, 16.0], 4.0, 0x9000_0000);
    pixel(draw, bild, [x + 3.0, y + 3.0], farbe);
    if zu {
        (0..12).for_each(|i| draw.fill([x + 2.0 + i as f32, y + 2.0 + i as f32, 1.5, 1.5], WEISS));
    }
    let mut n = 0;
    for m in s.menschen.values().filter(|m| m.uuid != s.ich && s.redet(m.uuid)).take(6) {
        let y = 4.0 + n as f32 * 18.0;
        let b = draw.text_width(&m.name) + 26.0;
        rund(draw, [4.0, y, b, 16.0], 4.0, 0x9000_0000);
        kopf(draw, m.uuid, &m.name, [6.0, y + 2.0, 12.0]);
        draw.text(&m.name, [22.0, y + 4.0], if m.gruppe.is_some() && m.gruppe == s.meine { GRUEN } else { WEISS }, false);
        n += 1;
    }
}
/// Ten by ten dots.
const MIKRO: [&str; 10] = ["...####...", "...####...", "...####...", ".#.####.#.", ".#.####.#.", ".#..##..#.", "..#....#..", "...####...", "....##....", "..######.."];
const HOERER: [&str; 10] = ["..######..", ".#......#.", "#........#", "#........#", "##......##", "###....###", "###....###", "###....###", "##......##", ".........."];
fn pixel(draw: &mut dyn DrawContext, bild: &[&str; 10], [x, y]: [f32; 2], farbe: u32) {
    for (j, z) in bild.iter().enumerate() {
        let mut ab = 0;
        for teil in z.split_inclusive('.') {
            let n = teil.trim_end_matches('.').len();
            if n > 0 {
                draw.fill([x + ab as f32, y + j as f32, n as f32, 1.0], farbe);
            }
            ab += teil.len();
        }
    }
}
/// A player's face from their skin; their first letter where the game has none.
fn kopf(draw: &mut dyn DrawContext, wer: u128, name: &str, [x, y, g]: [f32; 3]) {
    let skin = sperre(&UMGEBUNG).da.iter().find(|n| n.uuid == wer).and_then(|n| n.skin.clone());
    if let Some(k) = skin
        && draw.sprite(&k, [8.0, 8.0, 8.0, 8.0], [x, y, g, g], None)
    {
        draw.sprite(&k, [40.0, 8.0, 8.0, 8.0], [x, y, g, g], None);
        return;
    }
    draw.fill([x, y, g, g], 0xFF2C_2C32);
    let t: String = name.chars().take(1).flat_map(char::to_uppercase).collect();
    zentriert(draw, &t, [x, y + (g - 8.0) / 2.0, g + 1.0], WEISS);
}
/// A filled rectangle with round corners.
fn rund(draw: &mut dyn DrawContext, [x, y, b, h]: R, ecke: f32, farbe: u32) {
    for i in 0..ecke as i32 {
        let d = ecke - i as f32 - 0.5;
        let ein = (ecke - (ecke * ecke - d * d).max(0.0).sqrt()).round();
        draw.fill([x + ein, y + i as f32, b - 2.0 * ein, 1.0], farbe);
        draw.fill([x + ein, y + h - 1.0 - i as f32, b - 2.0 * ein, 1.0], farbe);
    }
    draw.fill([x, y + ecke, b, h - 2.0 * ecke], farbe);
}
fn kurz(draw: &dyn DrawContext, text: &str, b: f32) -> String {
    let mut t = text.to_owned();
    while draw.text_width(&t) > b && t.chars().count() > 2 {
        t.truncate(t.char_indices().rev().nth(usize::from(t.ends_with('…'))).map_or(0, |c| c.0));
        t.push('…');
    }
    t
}
fn links(draw: &mut dyn DrawContext, text: &str, [x, y, b]: [f32; 3], farbe: u32) {
    let t = kurz(draw, text, b);
    draw.text(&t, [x, y.floor()], farbe, false);
}
fn zentriert(draw: &mut dyn DrawContext, text: &str, [x, y, b]: [f32; 3], farbe: u32) {
    let t = kurz(draw, text, b - 2.0);
    let w = draw.text_width(&t);
    draw.text(&t, [(x + (b - w) / 2.0).round(), y.floor()], farbe, false);
}
fn absatz(draw: &dyn DrawContext, text: &str, b: f32) -> Vec<String> {
    let mut zeilen = vec![String::new()];
    for wort in text.split(' ') {
        let letzte = zeilen.last().cloned().unwrap_or_default();
        let probe = if letzte.is_empty() { wort.to_owned() } else { format!("{letzte} {wort}") };
        if draw.text_width(&probe) > b && !letzte.is_empty() {
            zeilen.push(wort.to_owned());
        } else if let Some(l) = zeilen.last_mut() {
            *l = probe;
        }
    }
    zeilen
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::protokoll::{Gruppe, Mensch};

    fn voll() -> Stube {
        let mut s = Stube::neu();
        for i in 1..=30u128 {
            s.menschen.insert(i, Mensch { uuid: i, name: format!("Spieler{i}"), gruppe: (i < 4).then_some(9), ..Default::default() });
        }
        s.gruppen.insert(9, Gruppe { id: 9, name: "Pandas".into(), schloss: true, versteckt: false, art: 0 });
        s
    }
    #[test]
    fn alles_liegt_im_fenster_und_nichts_uebereinander() {
        for groesse in [[427.0, 240.0], [320.0, 240.0], [640.0, 360.0], [960.0, 540.0]] {
            for ort in [Ort::Leute, Ort::Gruppen, Ort::Neu, Ort::Passwort(9), Ort::Regler] {
                for meine in [None, Some(9)] {
                    let mut s = voll();
                    s.meine = meine;
                    let seite = Seite { ort, groesse, ..Default::default() };
                    let ([x, y, b, h], t) = (seite.rahmen(), seite.teile(&s));
                    for (i, a) in t.iter().enumerate() {
                        let r = a.r;
                        assert!(r[0] >= x && r[1] >= y && r[0] + r[2] <= x + b && r[1] + r[3] <= y + h, "{groesse:?} {ort:?} {:?}", a.tat);
                        for c in &t[i + 1..] {
                            let q = c.r;
                            assert!(r[0] + r[2] <= q[0] || q[0] + q[2] <= r[0] || r[1] + r[3] <= q[1] || q[1] + q[3] <= r[1], "{groesse:?} {ort:?}: {:?} {:?}", a.tat, c.tat);
                        }
                    }
                }
            }
        }
    }
    #[test]
    fn schieben_tippen_blaettern() {
        let mut s = voll();
        let mut p = Seite::default();
        let r = p.teile(&s).into_iter().find(|t| matches!(t.tat, Tat::Ziehe(_))).unwrap();
        let Tat::Ziehe(Schieber::Mensch(wer)) = r.tat else { panic!() };
        assert!(p.klick(&mut s, [r.r[0] + 1.0, r.r[1] + 5.0]));
        assert_eq!(s.laut[&wer].0, 0.0);
        p.schiebe(&mut s, [9999.0, 0.0]);
        assert_eq!(s.laut[&wer].0, 2.0);
        assert!(p.los() && !p.schiebe(&mut s, [0.0, 0.0]));
        p.rolle(&s, 999);
        assert_eq!(p.ab, 30 - p.zeilen(34.0));
        s.menschen.clear();
        p.rolle(&s, 0);
        assert_eq!(p.ab, 0);
        p.ort = Ort::Neu;
        "Pän§da\n".chars().for_each(|c| p.zeichen(c));
        assert!(p.taste(&mut s, "key.keyboard.backspace"));
        assert_eq!(p.felder[0], "Pänd");
        (0..99).for_each(|_| p.zeichen('x'));
        assert_eq!(p.felder[0].chars().count(), 24);
    }
}
