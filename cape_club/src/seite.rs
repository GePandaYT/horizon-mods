//! The screen: the player's own cape, and the capes seen on others. Black glass, white type.
use crate::klub::{Klub, Wunsch};
use crate::liste::{Eintrag, Sicht};
use crate::male::{Weise, rund, umhang};
use crate::sprache::t as tr;
use mod_api::{CursorShape, DrawContext, FocusKind};
use std::path::PathBuf;
use std::time::Instant;

type R = [f32; 4];
fn drin(r: R, p: [f32; 2]) -> bool {
    p[0] >= r[0] && p[1] >= r[1] && p[0] < r[0] + r[2] && p[1] < r[1] + r[3]
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Ort {
    Mein,
    Alle,
    Gesehen,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Tat {
    Geh(Ort),
    Blaettere(i32),
    Sieh(usize),
    Zurueck,
    Sterne(u8),
    Nimm,
    BlendeAus,
    Sicht,
    Ausstellen,
    Melde,
    Loesche,
    Behalte,
    Verwirf,
    Sperre,
    Discord,
    Datei,
    Zeigen,
    FuerAlle,
    Raus,
    Zu,
}
#[derive(Clone, Copy, Debug, PartialEq)]
enum Art {
    /// White, the one thing to do here.
    Haupt,
    Leise,
    Reiter(bool),
    Karte,
    Schalter(bool),
    Stern(bool),
}
struct Knopf {
    r: R,
    tat: Tat,
    text: &'static str,
    art: Art,
    an: bool,
}

pub struct Seite {
    ort: Ort,
    blatt: usize,
    sicht: Sicht,
    sieht: Option<String>,
    /// Changing the skin and hiding a cape take a second click.
    sicher: Option<Tat>,
    start: Instant,
    groesse: [f32; 2],
    pub zu: bool,
    /// The Discord link is in the clipboard, which only the click itself may read.
    pub will_link: bool,
}
impl Default for Seite {
    fn default() -> Self {
        Self { ort: Ort::Mein, blatt: 0, sicht: Sicht::Beliebt, sieht: None, sicher: None, start: Instant::now(), groesse: [427.0, 240.0], zu: false, will_link: false }
    }
}
const JE: usize = 10;
const WEISS: u32 = 0xFFFF_FFFF;
const GRAU: u32 = 0xFF9A_9A9E;
const GRUEN: u32 = 0xFF9B_E8A8;
const GELB: u32 = 0xFFFF_D04A;

impl Seite {
    pub fn oeffne(&mut self, k: &mut Klub) {
        self.sieht = None;
        self.sicher = None;
        if self.ort == Ort::Alle {
            k.hole_liste(self.sicht, self.blatt);
        }
    }
    fn auf_blatt(&self, k: &Klub) -> Vec<String> {
        if self.ort == Ort::Alle {
            return k.liste.capes.iter().map(|e| e.cape.id.clone()).collect();
        }
        k.getroffen().iter().skip(self.blatt * JE).take(JE).map(|g| g.cape.id.clone()).collect()
    }
    /// Capes whose pictures this page needs.
    pub fn sichtbar(&self, k: &Klub) -> Vec<(String, Wunsch)> {
        match (self.ort, &self.sieht) {
            (Ort::Mein, _) => k.eigener.iter().map(|c| (c.id.clone(), Wunsch::Ganz)).collect(),
            (_, Some(id)) => vec![(id.clone(), Wunsch::Ganz)],
            _ => self.auf_blatt(k).into_iter().map(|id| (id, Wunsch::Klein)).collect(),
        }
    }

    fn rahmen(&self) -> R {
        let [w, h] = self.groesse;
        let (b, hh) = ((w - 16.0).min(380.0), (h - 16.0).min(224.0));
        [((w - b) / 2.0).floor(), ((h - hh) / 2.0).floor(), b, hh]
    }

    /// Everything that can be clicked, the one source for drawing and clicking.
    fn knoepfe(&self, k: &Klub) -> Vec<Knopf> {
        let [x, y, b, h] = self.rahmen();
        let mut alle = Vec::new();
        let mut dazu = |r: R, tat: Tat, text: &'static str, art: Art, an: bool| {
            let sicher = self.sicher == Some(tat);
            alle.push(Knopf { r, tat, text: if sicher { tr("Sicher? Nochmal klicken", "Sure? Click again") } else { text }, art, an });
        };
        dazu([x + 12.0, y + 8.0, 70.0, 18.0], Tat::Geh(Ort::Mein), tr("Mein Cape", "My cape"), Art::Reiter(self.ort == Ort::Mein), true);
        dazu([x + 86.0, y + 8.0, 70.0, 18.0], Tat::Geh(Ort::Alle), tr("Alle Capes", "All capes"), Art::Reiter(self.ort == Ort::Alle), true);
        dazu([x + 160.0, y + 8.0, 70.0, 18.0], Tat::Geh(Ort::Gesehen), tr("Getroffen", "Met"), Art::Reiter(self.ort == Ort::Gesehen), true);
        dazu([x + b - 26.0, y + 8.0, 16.0, 16.0], Tat::Zu, "x", Art::Leise, true);
        let frei = !k.arbeitet;
        let (rx, rb) = (x + 128.0, b - 142.0);
        if self.ort == Ort::Mein {
            let da = k.eigener.is_some();
            dazu([rx, y + 40.0, rb, 20.0], Tat::Datei, tr("Bild aussuchen", "Choose a picture"), if da { Art::Leise } else { Art::Haupt }, frei);
            dazu([rx, y + 66.0, rb, 18.0], Tat::Zeigen, tr("Bei mir anzeigen", "Show it to me"), Art::Schalter(k.an), da);
            dazu([rx, y + 90.0, rb, 20.0], Tat::FuerAlle, tr("Für alle anziehen", "Wear it for everyone"), Art::Haupt, frei && da && k.konto.is_some());
            dazu([rx, y + 114.0, rb, 20.0], Tat::Raus, tr("Für alle ausziehen", "Take it off for everyone"), Art::Leise, frei && k.konto.is_some());
            dazu([rx, y + 138.0, rb, 20.0], Tat::Ausstellen, tr("In die öffentliche Liste", "Add to the public list"), Art::Leise, frei && da && k.konto.is_some() && k.liste.da());
            return alle;
        }
        let unten = y + h - 26.0;
        if self.ort == Ort::Alle {
            if let Some(e) = self.gesehen(k) {
                let meins = k.konto.as_ref().is_some_and(|i| format!("{:032x}", i.uuid) == e.besitzer);
                dazu([x + 12.0, unten, 60.0, 18.0], Tat::Zurueck, tr("Zurück", "Back"), Art::Leise, true);
                if self.sicht == Sicht::Wartet {
                    dazu([rx, y + 96.0, rb, 20.0], Tat::Behalte, tr("In die Liste lassen", "Let it on the list"), Art::Haupt, frei);
                    dazu([rx, y + 120.0, rb, 20.0], Tat::Verwirf, tr("Löschen", "Delete"), Art::Leise, frei);
                    dazu([rx, y + 144.0, rb, 20.0], Tat::Sperre, tr("Spieler sperren", "Ban the player"), Art::Leise, frei);
                    return alle;
                }
                // Nobody rates their own, so there are no stars to click then.
                for s in 1..=5u8 {
                    if !meins {
                        dazu([rx + f32::from(s - 1) * 18.0, y + 70.0, 17.0, 17.0], Tat::Sterne(s), "★", Art::Stern(e.stimmen > 0 && e.sterne + 0.5 >= f64::from(s)), frei && k.konto.is_some());
                    }
                }
                dazu([rx, y + 96.0, rb, 20.0], Tat::Nimm, tr("Selbst anziehen", "Wear it myself"), Art::Haupt, frei);
                let (tat, text) = if meins {
                    (Tat::Loesche, tr("Aus der Liste nehmen", "Take off the list"))
                } else if k.ist_chef() {
                    (Tat::Verwirf, tr("Löschen", "Delete"))
                } else { (Tat::Melde, tr("Melden", "Report")) };
                dazu([rx, y + 120.0, rb, 20.0], tat, text, Art::Leise, frei && k.konto.is_some());
                return alle;
            }
            for i in 0..k.liste.capes.len().min(JE) {
                dazu(karte(self.rahmen(), i), Tat::Sieh(i), "", Art::Karte, true);
            }
            if k.liste.da() {
                let sicht = match self.sicht {
                    Sicht::Beliebt => tr("Beliebteste", "Most liked"),
                    Sicht::Neu => tr("Neueste", "Newest"),
                    Sicht::Wartet => tr("Zu prüfen", "To check"),
                };
                dazu([x + b - 112.0, unten, 76.0, 18.0], Tat::Sicht, sicht, Art::Leise, !k.liste.laedt);
                if self.sicht == Sicht::Wartet {
                    dazu([x + b - 202.0, unten, 86.0, 18.0], Tat::Discord, tr("Discord verbinden", "Connect Discord"), Art::Leise, frei);
                }
                dazu([x + 12.0, unten, 20.0, 18.0], Tat::Blaettere(-1), "<", Art::Leise, self.blatt > 0 && !k.liste.laedt);
                dazu([x + b - 32.0, unten, 20.0, 18.0], Tat::Blaettere(1), ">", Art::Leise, k.liste.mehr && !k.liste.laedt);
            }
            return alle;
        }
        if let Some(g) = self.sieht.as_ref().and_then(|id| k.gesehen.iter().find(|g| g.cape.id == *id && !g.weg)) {
            for s in 1..=5u8 {
                dazu([rx + f32::from(s - 1) * 18.0, y + 70.0, 17.0, 17.0], Tat::Sterne(s), "★", Art::Stern(s <= g.sterne), true);
            }
            dazu([rx, y + 96.0, rb, 20.0], Tat::Nimm, tr("Selbst anziehen", "Wear it myself"), Art::Haupt, frei);
            dazu([rx, y + 120.0, rb, 20.0], Tat::BlendeAus, tr("Ausblenden", "Hide"), Art::Leise, true);
            dazu([x + 12.0, unten, 60.0, 18.0], Tat::Zurueck, tr("Zurück", "Back"), Art::Leise, true);
            return alle;
        }
        let zahl = k.zahl_getroffen();
        for i in 0..zahl.saturating_sub(self.blatt * JE).min(JE) {
            dazu(karte(self.rahmen(), i), Tat::Sieh(i), "", Art::Karte, true);
        }
        if zahl > JE {
            dazu([x + 12.0, unten, 20.0, 18.0], Tat::Blaettere(-1), "<", Art::Leise, self.blatt > 0);
            dazu([x + b - 32.0, unten, 20.0, 18.0], Tat::Blaettere(1), ">", Art::Leise, (self.blatt + 1) * JE < zahl);
        }
        alle
    }

    fn gesehen<'a>(&self, k: &'a Klub) -> Option<&'a Eintrag> {
        let id = self.sieht.as_ref()?;
        k.liste.capes.iter().find(|e| e.cape.id == *id)
    }

    pub fn klick(&mut self, k: &mut Klub, maus: [f32; 2]) -> bool {
        let Some(tat) = self.knoepfe(k).into_iter().find(|n| n.an && drin(n.r, maus)).map(|n| n.tat) else {
            self.sicher = None;
            return false;
        };
        if matches!(tat, Tat::BlendeAus | Tat::FuerAlle | Tat::Raus | Tat::Ausstellen | Tat::Melde | Tat::Loesche | Tat::Verwirf | Tat::Sperre) && self.sicher != Some(tat) {
            self.sicher = Some(tat);
            return true;
        }
        self.sicher = None;
        let gesehen = self.sieht.clone().unwrap_or_default();
        let nr = self.gesehen(k).map(|e| e.nr.clone()).unwrap_or_default();
        match tat {
            Tat::Geh(ort) => {
                self.ort = ort;
                self.blatt = 0;
                self.sieht = None;
                if ort == Ort::Alle {
                    k.hole_liste(self.sicht, 0);
                }
            }
            Tat::Blaettere(um) => {
                self.blaettere(k, um);
            }
            Tat::Sieh(i) => self.sieht = self.auf_blatt(k).get(i).cloned(),
            Tat::Zurueck => self.sieht = None,
            Tat::Sterne(s) if self.ort == Ort::Alle => k.bewerte_liste(&nr, s),
            Tat::Sterne(s) => k.bewerte(&gesehen, s),
            Tat::Sicht => {
                self.sicht = match self.sicht {
                    Sicht::Beliebt => Sicht::Neu,
                    Sicht::Neu if k.ist_chef() => Sicht::Wartet,
                    _ => Sicht::Beliebt,
                };
                self.blatt = 0;
                k.hole_liste(self.sicht, 0);
            }
            Tat::Behalte | Tat::Verwirf | Tat::Sperre => {
                k.entscheide(&nr, match tat { Tat::Behalte => "keep", Tat::Sperre => "ban", _ => "delete" });
                self.sieht = None;
            }
            Tat::Discord => self.will_link = true,
            Tat::Ausstellen => k.stelle_aus(),
            Tat::Melde => k.melde(&nr),
            Tat::Loesche => {
                k.loesche(&nr);
                self.sieht = None;
            }
            Tat::Nimm => {
                k.nimm(&gesehen);
                self.ort = Ort::Mein;
                self.sieht = None;
            }
            Tat::BlendeAus => {
                k.blende_aus(&gesehen);
                self.sieht = None;
            }
            Tat::Datei => k.frage_datei(),
            Tat::Zeigen => {
                k.an = !k.an;
                k.merke();
            }
            Tat::FuerAlle => k.in_den_skin(true),
            Tat::Raus => k.in_den_skin(false),
            Tat::Zu => self.zu = true,
        }
        true
    }
    pub fn blaettere(&mut self, k: &mut Klub, um: i32) -> bool {
        let neu = self.blatt.saturating_add_signed(um as isize);
        if self.ort == Ort::Alle && self.sieht.is_none() && !k.liste.laedt && neu != self.blatt && (um < 0 || k.liste.mehr) {
            k.hole_liste(self.sicht, neu);
        } else if self.ort != Ort::Gesehen || self.sieht.is_some() || neu == self.blatt || neu * JE >= k.zahl_getroffen() {
            return false;
        }
        self.blatt = neu;
        true
    }
    pub fn zurueck(&mut self) -> bool {
        self.sieht.take().is_some()
    }
    pub fn abgelegt(&mut self, k: &mut Klub, pfad: PathBuf) {
        self.ort = Ort::Mein;
        self.sieht = None;
        k.nimm_datei(pfad);
    }

    pub fn zeichne(&mut self, draw: &mut dyn DrawContext, k: &mut Klub, maus: [f32; 2], jetzt: Instant) {
        self.groesse = draw.size();
        while self.ort == Ort::Gesehen && self.blatt > 0 && self.blatt * JE >= k.zahl_getroffen() {
            self.blatt -= 1;
        }
        let t = jetzt.saturating_duration_since(self.start).as_secs_f32();
        let [x, y, b, h] = self.rahmen();
        draw.fill([0.0, 0.0, self.groesse[0], self.groesse[1]], 0x4000_0000);
        draw.blur_region([x, y, b, h], 6.0, Some(14.0));
        rund(draw, [x, y, b, h], 6.0, 0xA800_0000);
        draw.fill([x + 12.0, y + 28.0, b - 24.0, 1.0], 0x20FF_FFFF);
        let getroffen = if self.ort == Ort::Gesehen { k.getroffen() } else { Vec::new() };
        for n in self.knoepfe(k) {
            let hell = n.an && drin(n.r, maus);
            if n.an {
                draw.focus_target(n.r, FocusKind::Row);
            }
            if hell {
                draw.request_cursor(CursorShape::PointingHand);
            }
            let [kx, ky, kb, kh] = n.r;
            let mitte = ky + (kh - 8.0) / 2.0;
            match n.art {
                Art::Haupt => {
                    rund(draw, n.r, 3.0, if !n.an { 0x18FF_FFFF } else if hell { WEISS } else { 0xE8FF_FFFF });
                    zentriert(draw, n.text, [kx, mitte, kb], if n.an { 0xFF0A_0A0C } else { 0xFF6A_6A70 }, false);
                }
                Art::Leise => {
                    rund(draw, n.r, 3.0, if hell { 0x38FF_FFFF } else { 0x16FF_FFFF });
                    zentriert(draw, n.text, [kx, mitte, kb], if n.an { WEISS } else { 0xFF6A_6A70 }, false);
                }
                Art::Reiter(da) => {
                    zentriert(draw, n.text, [kx, mitte, kb], if da || hell { WEISS } else { GRAU }, false);
                    if da {
                        draw.fill([kx + 6.0, y + 27.0, kb - 12.0, 2.0], WEISS);
                    }
                }
                Art::Schalter(an) => {
                    draw.text(n.text, [kx + 2.0, mitte], if n.an { WEISS } else { 0xFF6A_6A70 }, false);
                    let s = [kx + kb - 26.0, ky + 3.0, 24.0, 12.0];
                    rund(draw, s, 5.0, if an && n.an { 0xFFFF_FFFF } else { 0x38FF_FFFF });
                    let px = if an { s[0] + 13.0 } else { s[0] + 1.0 };
                    rund(draw, [px, s[1] + 1.0, 10.0, 10.0], 4.0, if an && n.an { 0xFF0A_0A0C } else { 0xFFC8_C8CC });
                }
                Art::Stern(voll) => {
                    draw.text_scaled(n.text, [kx, ky], if voll { GELB } else if hell { 0xC0FF_FFFF } else { 0x48FF_FFFF }, false, 1.9);
                }
                Art::Karte => {
                    let Tat::Sieh(i) = n.tat else { continue };
                    let (cape, von, stern) = if self.ort == Ort::Alle {
                        let Some(e) = k.liste.capes.get(i) else { continue };
                        (&e.cape, e.von.as_str(), if e.stimmen > 0 { format!("★ {:.1} ({})", e.sterne, e.stimmen) } else { String::new() })
                    } else {
                        let Some(g) = getroffen.get(self.blatt * JE + i) else { continue };
                        (&g.cape, g.von.as_str(), "★".repeat(usize::from(g.sterne)))
                    };
                    rund(draw, n.r, 4.0, if hell { 0x30FF_FFFF } else { 0x12FF_FFFF });
                    let hoch = kh - 26.0;
                    umhang(draw, &cape.id, Weise::von(cape, Weise::Klein), [kx + (kb - hoch * 0.625) / 2.0, ky + 5.0], hoch, if hell { t } else { 0.0 });
                    zentriert(draw, if von.is_empty() { "?" } else { von }, [kx, ky + kh - 18.0, kb], WEISS, false);
                    zentriert(draw, &stern, [kx, ky + kh - 9.0, kb], GELB, false);
                }
            }
        }
        let rx = x + 128.0;
        match (self.ort, &self.sieht) {
            (Ort::Mein, _) => {
                let hoch = (h - 60.0).min(152.0);
                if let Some(c) = &k.eigener {
                    umhang(draw, &c.id, Weise::von(c, Weise::Fein), [x + 18.0, y + 40.0], hoch, t);
                } else {
                    rund(draw, [x + 18.0, y + 40.0, hoch * 0.625, hoch], 4.0, 0x12FF_FFFF);
                    zentriert(draw, "+", [x + 18.0, y + 36.0 + hoch / 2.0, hoch * 0.625], GRAU, false);
                }
                let was = k.eigener.as_ref().map(|c| match (c.foto, c.bilder) {
                    (true, 1) => tr("Foto", "Photo").to_owned(),
                    (false, 1) => tr("Pixel-Cape", "Pixel cape").to_owned(),
                    (_, n) => format!("{}, {n} {}", tr("Animiert", "Animated"), tr("Bilder", "frames")),
                });
                let text = tr("PNG, JPG oder GIF, geht auch per Ziehen ins Fenster.", "PNG, JPG or GIF; dropping it on the window works too.");
                // The one thing that is easy to get wrong: a cape on oneself alone.
                let stand = k.fuer_alle().map(|da| {
                    if da { (tr("Andere sehen dieses Cape.", "Others see this cape."), GRUEN) } else { (tr("Andere sehen es noch nicht.", "Others don't see it yet."), GELB) }
                });
                let zeilen = stand.map(|(t, f)| (t.to_owned(), f)).into_iter().chain(was.into_iter().chain(absatz(draw, text, b - 142.0)).map(|z| (z, GRAU)));
                for (i, (z, farbe)) in zeilen.take(((h - 182.0) / 10.0).max(1.0) as usize).enumerate() {
                    draw.text(&z, [rx, y + 164.0 + 10.0 * i as f32], farbe, false);
                }
            }
            (Ort::Alle, Some(_)) => {
                if let Some(e) = self.gesehen(k) {
                    umhang(draw, &e.cape.id, Weise::von(&e.cape, Weise::Fein), [x + 18.0, y + 40.0], (h - 76.0).min(152.0), t);
                    draw.text_scaled(&e.von, [rx, y + 41.0], WEISS, false, 1.5);
                    if self.sicht == Sicht::Wartet {
                        for (i, z) in absatz(draw, &e.warum, b - 142.0).iter().take(3).enumerate() {
                            draw.text(z, [rx, y + 58.0 + 10.0 * i as f32], GELB, false);
                        }
                        return self.zeile(draw, k, jetzt);
                    }
                    let stand = if e.stimmen == 0 { tr("Noch nicht bewertet", "Not rated yet").to_owned() } else { format!("{:.1} · {} {}", e.sterne, e.stimmen, tr("Bewertungen", "ratings")) };
                    draw.text(&stand, [rx, y + 58.0], GRAU, false);
                    if k.konto.as_ref().is_some_and(|i| format!("{:032x}", i.uuid) == e.besitzer) {
                        for (i, z) in absatz(draw, tr("Das ist deins. Sterne geben können nur andere.", "This one is yours. Only others can give it stars."), b - 142.0).iter().enumerate() {
                            draw.text(z, [rx, y + 72.0 + 10.0 * i as f32], GRAU, false);
                        }
                    }
                }
            }
            (Ort::Alle, None) if k.liste.capes.is_empty() => {
                let text = if !k.liste.da() {
                    tr("Die öffentliche Liste ist noch nicht eingerichtet.", "The public list isn't set up yet.")
                } else if k.liste.laedt {
                    tr("Lädt …", "Loading…")
                } else if self.sicht == Sicht::Wartet {
                    tr("Alles geprüft.", "Nothing to check.")
                } else {
                    tr("Hier ist noch nichts. Stell das erste Cape hinein!", "Nothing here yet. Add the first cape!")
                };
                zentriert(draw, text, [x, y + h / 2.0 - 4.0, b], GRAU, false);
            }
            (Ort::Alle, None) => {}
            (_, Some(id)) => {
                if let Some(g) = k.gesehen.iter().find(|g| g.cape.id == *id) {
                    umhang(draw, id, Weise::von(&g.cape, Weise::Fein), [x + 18.0, y + 40.0], (h - 76.0).min(152.0), t);
                    draw.text_scaled(if g.von.is_empty() { "?" } else { &g.von }, [rx, y + 41.0], WEISS, false, 1.5);
                    draw.text(tr("Deine Bewertung", "Your rating"), [rx, y + 58.0], GRAU, false);
                }
            }
            _ if k.zahl_getroffen() == 0 => {
                let text = tr(
                    "Hier sammeln sich die Capes von allen Spielern mit dieser Mod, denen du begegnest.",
                    "The capes of every player with this mod you meet gather here.",
                );
                for (i, z) in absatz(draw, text, b - 90.0).iter().enumerate() {
                    zentriert(draw, z, [x, y + h / 2.0 - 8.0 + 11.0 * i as f32, b], GRAU, false);
                }
            }
            _ => {}
        }
        self.zeile(draw, k, jetzt);
    }

    /// What just happened, or that something is happening.
    fn zeile(&self, draw: &mut dyn DrawContext, k: &Klub, jetzt: Instant) {
        let [x, y, b, h] = self.rahmen();
        let zeile = if k.arbeitet {
            Some((tr("Moment …", "One moment…").to_owned(), GRAU))
        } else {
            let m = k.meldung.as_ref().filter(|m| jetzt.saturating_duration_since(m.2).as_secs() < 8);
            m.map(|(text, schlecht, _)| (text.clone(), if *schlecht { 0xFFFF_8A80 } else { WEISS }))
        };
        if let Some((text, farbe)) = zeile {
            // Beside the buttons down there.
            let (ab, rest) = if self.ort == Ort::Mein { (12.0, 24.0) } else if self.ort == Ort::Alle && self.sieht.is_none() { (36.0, if self.sicht == Sicht::Wartet { 242.0 } else { 152.0 }) } else { (78.0, 90.0) };
            zentriert(draw, &text, [x + ab, y + h - 15.0, b - rest], farbe, false);
        }
    }
}

/// The place of a card on the page.
fn karte([x, y, b, h]: R, i: usize) -> R {
    let (zb, zh) = ((b - 20.0) / 5.0, (h - 64.0) / 2.0);
    [x + 12.0 + (i % 5) as f32 * zb, y + 34.0 + (i / 5) as f32 * zh, zb - 4.0, zh - 4.0]
}
/// Centred, and cut off where it doesn't fit.
fn zentriert(draw: &mut dyn DrawContext, text: &str, [x, y, b]: [f32; 3], farbe: u32, schatten: bool) {
    let mut t = text.to_owned();
    while draw.text_width(&t) > b - 2.0 && t.chars().count() > 2 {
        t.truncate(t.char_indices().rev().nth(usize::from(t.ends_with('…'))).map_or(0, |c| c.0));
        t.push('…');
    }
    let w = draw.text_width(&t);
    draw.text(&t, [(x + (b - w) / 2.0).round(), y.floor()], farbe, schatten);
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
    #[test]
    fn knoepfe_liegen_im_fenster_und_nicht_uebereinander() {
        let mut k = Klub::default();
        k.liste.stelle_ein("http://localhost:1");
        let bild = crate::bild::Bild { klein: vec![9; crate::bild::GROSS], fein: None };
        let cape = crate::klub::Cape::neu(crate::versteck::packe(&crate::bild::Umhang::neu(vec![bild], 100).unwrap()).unwrap()).unwrap();
        k.liste.capes = vec![Eintrag { nr: String::new(), von: String::new(), besitzer: String::new(), sterne: 0.0, stimmen: 0, warum: String::new(), cape: cape.clone() }];
        for groesse in [[320.0, 240.0], [427.0, 240.0], [640.0, 360.0], [960.0, 540.0]] {
            for (ort, sicht, offen) in [
                (Ort::Mein, Sicht::Beliebt, false), (Ort::Gesehen, Sicht::Beliebt, false), (Ort::Alle, Sicht::Neu, false),
                (Ort::Alle, Sicht::Neu, true), (Ort::Alle, Sicht::Wartet, false), (Ort::Alle, Sicht::Wartet, true),
            ] {
                let s = Seite { ort, sicht, groesse, sieht: offen.then(|| cape.id.clone()), ..Default::default() };
                let (alle, f) = (s.knoepfe(&k), s.rahmen());
                for (i, a) in alle.iter().enumerate() {
                    assert!(a.r[0] >= f[0] && a.r[1] >= f[1] && a.r[0] + a.r[2] <= f[0] + f[2] && a.r[1] + a.r[3] <= f[1] + f[3], "{:?} {groesse:?}", a.tat);
                    for b in &alle[i + 1..] {
                        assert!(a.r[0] + a.r[2] <= b.r[0] || b.r[0] + b.r[2] <= a.r[0] || a.r[1] + a.r[3] <= b.r[1] || b.r[1] + b.r[3] <= a.r[1], "{:?} auf {:?} bei {groesse:?}", a.tat, b.tat);
                    }
                }
            }
        }
    }
}
