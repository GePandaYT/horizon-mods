//! Everything the mod knows: the settings, who is there, and which way the voices go.
use crate::funk::{self, Auftrag, KONTO, Leitung, Neues, Ohr, Stand, sperre, versuche};
use crate::geraete::{Geraete, ICH, Mund, Regeln};
use crate::protokoll::{self as p, Geheimnis, Gruppe, Leser, Mensch, Woher};
use crate::sprache::t as tr;
use crate::ton::{self, Filter, Wunsch};
use crate::wache::schreibe;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{Arc, LazyLock, Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const VERMITTLER: &str = "wss://panda-voice.gepanda.workers.dev";

/// A player the game shows right now.
#[derive(Clone, Debug)]
pub struct Nahe {
    pub uuid: u128,
    pub ort: [f64; 3],
    pub skin: Option<String>,
}
#[derive(Default)]
pub struct Umgebung {
    pub da: Vec<Nahe>,
    /// The own eyes, and where they look.
    pub ich: Option<([f64; 3], f32)>,
    /// Voices the server never introduced, and the names the game knows for them.
    pub fremde: Vec<u128>,
    pub namen: HashMap<u128, String>,
    /// Looked at since it was last filled; once a tick is enough.
    pub alt: bool,
}
/// Filled by the hook in the game.
pub static UMGEBUNG: LazyLock<Mutex<Umgebung>> = LazyLock::new(Default::default);

#[derive(Debug)]
pub enum Weg {
    Nichts,
    /// Just arrived: the server may say by itself what it speaks.
    Warte { seit: Instant },
    /// Asked the server for its voice chat.
    Frage { seit: Instant, zweite: bool },
    Server(Geheimnis),
    /// The server has none.
    Keins { seit: Instant },
    Raum,
}
pub struct Stube {
    pub regeln: Regeln,
    pub ohne_server: bool,
    pub laut: BTreeMap<u128, (f32, bool)>,
    pub geaendert: bool,
    pub ohr: Arc<Ohr>,
    pub mund: Arc<Mund>,
    geraete: Option<Geraete>,
    pub leitung: Option<Leitung>,
    pub weg: Weg,
    pub server: Option<String>,
    /// The protocol each server spoke last time, and what this one says it speaks.
    pub versionen: BTreeMap<String, i32>,
    version: Option<i32>,
    /// Who is talking, worked out once a tick.
    pub redende: HashSet<u128>,
    /// Voices heard here whose owner the server never named: listed all the same.
    pub fremde: BTreeMap<u128, String>,
    /// The signs beside the names over the heads, worked out once a tick.
    schilder: HashMap<String, char>,
    ab: Instant,
    pub menschen: BTreeMap<u128, Mensch>,
    pub gruppen: BTreeMap<u128, Gruppe>,
    pub meine: Option<u128>,
    pub ich: u128,
    pub taub: bool,
    pub seite_offen: bool,
    gesagt: Option<(bool, bool)>,
    nah: (Vec<u16>, Instant),
    /// For the server, sent with the next tick.
    pub post: Vec<(&'static str, Vec<u8>)>,
    pub meldung: Option<(String, Instant)>,
}
static STUBE: LazyLock<Mutex<Stube>> = LazyLock::new(|| Mutex::new(Stube::neu()));
/// Saves the settings beside the game: its own way to write makes the frame wait for the disk.
pub fn sichere(text: String) {
    static ZULETZT: Mutex<String> = Mutex::new(String::new());
    let _ = std::thread::Builder::new().name("panda-voice-save".into()).spawn(move || {
        let mut z = sperre(&ZULETZT);
        let ordner = std::path::Path::new("horizon-mod-data/panda_voice");
        let neu = ordner.join("settings.new");
        if *z != text
            && std::fs::create_dir_all(ordner).and_then(|()| std::fs::write(&neu, &text)).and_then(|()| std::fs::rename(&neu, ordner.join("settings.txt"))).is_ok()
        {
            *z = text;
        }
    });
}
pub fn stube() -> MutexGuard<'static, Stube> {
    sperre(&STUBE)
}

impl Stube {
    pub fn neu() -> Self {
        let regeln = Regeln {
            wunsch: Wunsch { filter: Filter::Leicht, auto: true, mehr: 0.0 },
            taste: true, schwelle: -45.0, stumm: false, laut: 1.0, test: false, musik: true, ein: None, aus: None,
        };
        let mund = Mund {
            regeln: Mutex::new(regeln.clone()), auf: AtomicBool::new(false), fluestern: AtomicBool::new(false), sendet: AtomicBool::new(false),
            pegel: funk::Zahl::default(), ziel: Mutex::new(None), fehler: Mutex::new(None),
        };
        mund.pegel.setze(-90.0);
        Self {
            regeln, ohne_server: true, laut: BTreeMap::new(), geaendert: false, ohr: Arc::default(), mund: Arc::new(mund), geraete: None, leitung: None,
            weg: Weg::Nichts, server: None, versionen: BTreeMap::new(), version: None, redende: HashSet::new(), fremde: BTreeMap::new(), schilder: HashMap::new(), ab: Instant::now(), menschen: BTreeMap::new(), gruppen: BTreeMap::new(), meine: None, ich: 0, taub: false,
            seite_offen: false, gesagt: None, nah: (Vec::new(), Instant::now()), post: Vec::new(), meldung: None,
        }
    }

    pub fn schreibe(&self) -> String {
        let r = &self.regeln;
        let mut t = format!(
            "mic={}\nspeaker={}\nkey={}\nthreshold={}\ngain={}\nauto={}\nfilter={}\nvolume={}\nrelay={}\n",
            r.ein.as_deref().unwrap_or(""), r.aus.as_deref().unwrap_or(""), r.taste, r.schwelle, r.wunsch.mehr, r.wunsch.auto, r.wunsch.filter as u8, r.laut, self.ohne_server
        );
        for (u, (l, s)) in self.laut.iter().filter(|(_, v)| **v != (1.0, false)) {
            t.push_str(&format!("player={u:032x} {l} {s}\n"));
        }
        for (s, v) in &self.versionen {
            t.push_str(&format!("server={v} {s}\n"));
        }
        t
    }
    pub fn lies(&mut self, text: &str) {
        for (k, w) in text.lines().filter_map(|z| z.split_once('=')) {
            let zahl = |a: f32, b: f32| w.parse::<f32>().ok().filter(|z| z.is_finite()).map(|z| z.clamp(a, b));
            let name = || Some(w.to_owned()).filter(|w| !w.is_empty());
            let r = &mut self.regeln;
            match k {
                "mic" => r.ein = name(),
                "speaker" => r.aus = name(),
                "key" => r.taste = w == "true",
                "threshold" => r.schwelle = zahl(-70.0, -10.0).unwrap_or(r.schwelle),
                "gain" => r.wunsch.mehr = zahl(-12.0, 18.0).unwrap_or(0.0),
                "auto" => r.wunsch.auto = w == "true",
                "filter" => r.wunsch.filter = [Filter::Aus, Filter::Leicht, Filter::Stark][w.parse().unwrap_or(1usize).min(2)],
                "volume" => r.laut = zahl(0.0, 2.0).unwrap_or(1.0),
                "relay" => self.ohne_server = w == "true",
                "server" => {
                    if let Some((v @ ("20" | "21"), s)) = w.split_once(' ') {
                        self.versionen.insert(s.to_owned(), if v == "20" { 20 } else { 21 });
                    }
                }
                "player" => {
                    let mut t = w.split(' ');
                    if let (Some(Ok(u)), Some(Ok(l)), Some(s)) = (t.next().map(|u| u128::from_str_radix(u, 16)), t.next().map(str::parse::<f32>), t.next())
                        && l.is_finite()
                    {
                        self.laut.insert(u, (l.clamp(0.0, 2.0), s == "true"));
                    }
                }
                _ => {}
            }
        }
    }
    pub fn melde(&mut self, t: &str) {
        self.meldung = Some((t.to_owned(), Instant::now()));
    }

    fn leer(&mut self) {
        self.trenne();
        self.menschen.clear();
        self.gruppen.clear();
        self.fremde.clear();
        self.meine = None;
        self.post.clear();
    }
    /// Lets go of the connection, but not of what is known about the others.
    fn trenne(&mut self) {
        self.leitung = None;
        *sperre(&self.mund.ziel) = None;
        sperre(&self.ohr.sprecher).clear();
        self.gesagt = None;
        self.nah.0.clear();
    }
    /// Once a tick. `server` is the address of the server played on, if it is another computer.
    pub fn tick(&mut self, server: Option<String>, jetzt: Instant) {
        if server != self.server {
            self.leer();
            self.version = server.as_ref().and_then(|s| self.versionen.get(s).copied());
            self.server = server;
            self.weg = Weg::Nichts;
        }
        if self.server.is_some() {
            self.handschlag(jetzt);
        }
        self.neuigkeiten();
        self.stelle();
        self.schilder = self.menschen.values().filter_map(|m| Some((m.name.clone(), self.zeichen_von(m)?))).collect();
        // The devices are open only while there is something to say or to set.
        let brauche = self.leitung.is_some() || self.seite_offen;
        if brauche && self.geraete.is_none() {
            self.geraete = Some(Geraete::an(self.mund.clone(), self.ohr.clone()));
        } else if !brauche && self.geraete.take().is_some() {
            self.mund.pegel.setze(-90.0);
        }
        self.regeln.test &= self.seite_offen;
        self.regeln.musik = match &self.weg { Weg::Server(g) => g.musik, _ => true };
        let mut r = self.regeln.clone();
        r.stumm |= self.taub;
        if let Some(mut m) = versuche(&self.mund.regeln) {
            *m = r;
        }
        self.ohr.taub.store(self.taub && !self.regeln.test, Relaxed);
    }
    fn frage(&mut self, version: i32) {
        schreibe(&format!("asked the server for voice chat, protocol {version}"));
        self.post.push(("voicechat:request_secret", version.to_be_bytes().to_vec()));
    }
    fn handschlag(&mut self, jetzt: Instant) {
        let alt = |t: Instant, s: u64| jetzt.saturating_duration_since(t) > Duration::from_secs(s);
        let da = self.leitung.as_ref().is_some_and(|l| l.stand() == Stand::Da);
        if da {
            self.ab = jetzt;
        }
        match self.weg {
            Weg::Nichts => {
                self.post.push(("minecraft:register", p::anmeldung()));
                self.weg = Weg::Warte { seit: jetzt };
            }
            // Asking with the wrong protocol makes the server complain in the chat.
            Weg::Warte { seit } if alt(seit, 1) || self.version.is_some() => {
                self.frage(self.version.unwrap_or(21));
                self.weg = Weg::Frage { seit: jetzt, zweite: false };
            }
            Weg::Frage { seit, zweite: false } if alt(seit, 3) => {
                self.frage(41 - self.version.unwrap_or(21));
                self.weg = Weg::Frage { seit, zweite: true };
            }
            Weg::Frage { seit, .. } if alt(seit, 8) => {
                schreibe("the server didn't answer");
                self.weg = Weg::Keins { seit: jetzt };
            }
            // Behind a proxy the server can change without the game leaving: ask again now and then.
            Weg::Server(_) if !da && alt(self.ab, 15) => {
                self.leer();
                self.ab = jetzt;
                self.weg = Weg::Nichts;
            }
            Weg::Keins { .. } if self.ohne_server => {
                let konto = sperre(&KONTO).clone();
                if let (Some(k), Some(s)) = (konto, self.server.clone()) {
                    self.leer_fuer_raum(k.uuid);
                    let l = funk::raum(VERMITTLER.into(), funk::raum_nr(&s), k, self.ohr.clone());
                    *sperre(&self.mund.ziel) = Some(l.an.clone());
                    self.leitung = Some(l);
                    self.ab = jetzt;
                    self.weg = Weg::Raum;
                }
            }
            Weg::Raum if !self.ohne_server => {
                self.leer();
                self.weg = Weg::Keins { seit: jetzt };
            }
            // Try the relay again half a minute after it was lost.
            Weg::Raum if self.leitung.as_ref().is_none_or(|l| l.stand() == Stand::Weg) && alt(self.ab, 30) => {
                self.leer();
                self.weg = Weg::Nichts;
            }
            _ => {}
        }
    }
    fn leer_fuer_raum(&mut self, ich: u128) {
        self.leer();
        self.ich = ich;
    }
    /// A message of the server on one of Simple Voice Chat's channels.
    pub fn botschaft(&mut self, kanal: &str, b: &[u8]) {
        if kanal == "secret" {
            let (Some(g), Some(s)) = (p::geheimnis(b), self.server.clone()) else {
                return schreibe(&format!("the server's key was not understood, {} bytes", b.len()));
            };
            // The server names the people and the groups before it hands out the key: keep those.
            if matches!(self.weg, Weg::Raum) {
                self.leer();
            }
            self.trenne();
            schreibe(&format!("the server's key came, protocol {}; {} people and {} groups known", g.version, self.menschen.len(), self.gruppen.len()));
            if self.versionen.insert(s.clone(), g.version) != Some(g.version) {
                self.geaendert = true;
            }
            self.version = Some(g.version);
            let (host, port) = p::adresse(&g.host, &s, g.port);
            let l = funk::server(g.clone(), host, port, self.ohr.clone());
            *sperre(&self.mund.ziel) = Some(l.an.clone());
            self.leitung = Some(l);
            self.ich = g.ich;
            self.ab = Instant::now();
            self.weg = Weg::Server(g);
            return;
        }
        let v = match &self.weg { Weg::Server(g) => g.version, _ => self.version.unwrap_or(21) };
        if matches!(self.weg, Weg::Raum) {
            // The relay is in use. Only the full list says that the server has a voice chat after all.
            if kanal != "states" {
                return;
            }
            self.leer();
            self.weg = Weg::Frage { seit: Instant::now(), zweite: true };
        }
        match kanal {
            // The first thing a voice server sends, so whatever was known before is over.
            "states" => {
                let m = p::menschen(v, b, false);
                schreibe(&format!("the server's list came, {} bytes, {:?} people", b.len(), m.as_ref().map(Vec::len)));
                if let Some(m) = m {
                    self.menschen = m.into_iter().map(|m| (m.uuid, m)).collect();
                    self.gruppen.clear();
                }
            }
            "state" => {
                for m in p::menschen(v, b, true).unwrap_or_default() {
                    self.menschen.insert(m.uuid, m);
                }
            }
            "remove_state" => {
                Leser(b).uuid().map(|u| self.menschen.remove(&u));
            }
            "add_group" => {
                if let Some(g) = p::gruppe(b) {
                    self.gruppen.insert(g.id, g);
                }
            }
            "remove_group" => {
                Leser(b).uuid().map(|u| self.gruppen.remove(&u));
            }
            "joined_group" => {
                if let Some((g, falsch)) = p::beigetreten(b) {
                    self.meine = g;
                    if falsch {
                        self.melde(tr("Falsches Passwort.", "Wrong password."));
                    }
                }
            }
            _ => {}
        }
    }
    /// What the relay had to say.
    fn neuigkeiten(&mut self) {
        let Some(l) = &self.leitung else { return };
        let neues = std::mem::take(&mut *sperre(&l.neues));
        if neues.is_empty() {
            return;
        }
        for n in neues {
            match n {
                Neues::Alle(_, l) => {
                    self.menschen = l.into_iter().map(|(m, g)| { if let Some(g) = g { self.gruppen.insert(g.id, g); } (m.uuid, m) }).collect();
                    // The relay knows this connection's state only once told.
                    self.gesagt = None;
                    self.nah.0.clear();
                }
                Neues::Mensch(m, g) => {
                    if let Some(g) = g {
                        self.gruppen.insert(g.id, g);
                    }
                    if m.uuid == self.ich {
                        self.meine = m.gruppe;
                    } else {
                        self.menschen.insert(m.uuid, m);
                    }
                }
                Neues::Weg(nr) => self.menschen.retain(|_, m| m.nr != nr),
                Neues::Nein(w) => {
                    let t = match w.as_str() {
                        "password" => tr("Falsches Passwort.", "Wrong password."),
                        "gone" => tr("Die Gruppe gibt es nicht mehr.", "That group is gone."),
                        "full" => tr("Hier reden schon zu viele.", "Too many are talking here already."),
                        "elsewhere" => tr("Du bist woanders schon verbunden.", "You are connected from somewhere else."),
                        "proof" | "account" => tr("Dein Minecraft-Konto ließ sich nicht bestätigen.", "Your Minecraft account couldn't be confirmed."),
                        "offline" | "quota" | "late" | "" | "bye" | "error" => tr("Der Vermittler ist gerade nicht erreichbar.", "The relay can't be reached right now."),
                        // Mojang's answer, already a sentence.
                        w => w,
                    }
                    .to_owned();
                    self.melde(&t);
                }
            }
        }
        // A group lives as long as someone is in it.
        let (menschen, meine) = (&self.menschen, self.meine);
        self.gruppen.retain(|id, _| Some(*id) == meine || menschen.values().any(|m| m.gruppe == Some(*id)));
    }
    /// How loud each voice is, and who is to hear the own one.
    fn stelle(&mut self) {
        let mut u = sperre(&UMGEBUNG);
        u.alt = true;
        let relais = matches!(self.weg, Weg::Raum);
        let server_weit = match &self.weg { Weg::Server(g) => g.weit, _ => funk::WEIT };
        // While the speakers are being fed, the last places stand a tick longer.
        let Some(mut s) = versuche(&self.ohr.sprecher) else { return };
        s.retain(|_, s| !s.stimme.still() || s.zuletzt.elapsed() < Duration::from_secs(10));
        for s in s.values_mut() {
            let (l, still) = self.laut.get(&s.wer).copied().unwrap_or((1.0, false));
            let l = if still { 0.0 } else { l };
            let r = match (s.woher, u.ich) {
                (Woher::Gruppe, _) => [1.0; 2],
                (Woher::Ort(o, weit), Some((ich, yaw))) => ton::raum(ich, yaw, o, weit),
                (Woher::Nah(weit), Some((ich, yaw))) => match u.da.iter().find(|n| n.uuid == s.wer) {
                    Some(n) => ton::raum(ich, yaw, n.ort, if weit > 0.0 { weit } else { server_weit }),
                    // The voice server says they are near although the game doesn't show them. The
                    // relay has nobody who could know that better than the game.
                    None if relais => [0.0; 2],
                    None => [0.4; 2],
                },
                _ => [0.0; 2],
            };
            s.laut = r.map(|r| r * l);
        }
        // Who is heard without having been named can still be made louder or silenced.
        u.fremde.clear();
        for wer in s.iter().filter(|(k, s)| **k != ICH && !self.menschen.contains_key(&s.wer) && s.wer != self.ich).map(|(_, s)| s.wer) {
            let name = u.namen.get(&wer).cloned();
            if name.is_none() {
                u.fremde.push(wer);
            }
            let da = self.fremde.entry(wer).or_default();
            if let Some(n) = name {
                *da = n;
            }
        }
        self.fremde.retain(|wer, _| !self.menschen.contains_key(wer));
        self.redende = s.values().filter(|s| s.zuletzt.elapsed() < Duration::from_millis(300) && s.laut != [0.0; 2]).map(|s| s.wer).collect();
        drop(s);
        let Some(l) = self.leitung.as_ref().filter(|l| l.stand() == Stand::Da) else { return };
        let stand = (self.regeln.stumm || self.taub, self.taub);
        if self.gesagt != Some(stand) {
            self.gesagt = Some(stand);
            if let Weg::Server(g) = &self.weg {
                let (k, b) = p::mein_stand(g.version, stand.0, stand.1);
                self.post.push((if k == "client_state" { "voicechat:client_state" } else { "voicechat:update_state" }, b));
            } else {
                let _ = l.an.send(Auftrag::Sage(format!("{{\"t\":\"state\",\"m\":{},\"d\":{}}}", stand.0, stand.1)));
            }
        }
        if let (true, Some((ich, _))) = (relais, u.ich) {
            let weit = if self.mund.fluestern.load(Relaxed) { funk::WEIT / 4.0 } else { funk::WEIT };
            let mut nah: Vec<u16> = u.da.iter().filter(|n| fern(ich, n.ort) < weit).filter_map(|n| Some(self.menschen.get(&n.uuid)?.nr)).collect();
            nah.sort_unstable();
            if nah != self.nah.0 && self.nah.1.elapsed() > Duration::from_millis(400) {
                let _ = l.an.send(Auftrag::Sage(format!("{{\"t\":\"near\",\"ids\":{nah:?}}}")));
                self.nah = (nah, Instant::now());
            }
        }
    }

    /// The server told which channels it listens to.
    pub fn kanaele(&mut self, b: &[u8]) {
        if let Some(v) = p::version_aus(b) {
            self.version = Some(v);
        }
    }
    /// The sign beside a player's name: talking, or everything turned off.
    pub fn zeichen(&self, name: &str) -> Option<char> {
        self.schilder.get(name).copied()
    }
    fn zeichen_von(&self, m: &Mensch) -> Option<char> {
        if self.redet(m.uuid) { Some('\u{E001}') } else { (m.aus && !m.fort).then_some('\u{E002}') }
    }

    // What the page does.
    pub fn tritt_bei(&mut self, id: u128, passwort: &str) {
        if matches!(self.weg, Weg::Server(_)) {
            self.post.push(("voicechat:set_group", p::tritt_bei(id, passwort)));
        } else {
            self.sage(format!("{{\"t\":\"join\",\"id\":\"{id:032x}\",\"pw\":{}}}", wort(passwort)));
        }
    }
    pub fn gruende(&mut self, name: &str, passwort: &str, art: u8) {
        if matches!(self.weg, Weg::Server(_)) {
            self.post.push(("voicechat:create_group", p::gruende(name, passwort, art)));
        } else {
            self.sage(format!("{{\"t\":\"create\",\"name\":{},\"pw\":{},\"k\":{art}}}", wort(name), wort(passwort)));
        }
    }
    pub fn verlasse(&mut self) {
        if matches!(self.weg, Weg::Server(_)) {
            self.post.push(("voicechat:leave_group", Vec::new()));
        } else {
            self.sage("{\"t\":\"leave\"}".into());
        }
    }
    fn sage(&self, t: String) {
        if let Some(l) = &self.leitung {
            let _ = l.an.send(Auftrag::Sage(t));
        }
    }
    pub fn verbunden(&self) -> bool {
        self.leitung.as_ref().is_some_and(|l| l.stand() == Stand::Da)
    }
    pub fn gruppen_an(&self) -> bool {
        self.verbunden() && match &self.weg { Weg::Server(g) => g.gruppen, Weg::Raum => true, _ => false }
    }
    pub fn redet(&self, wer: u128) -> bool {
        if wer == self.ich {
            return self.mund.sendet.load(Relaxed);
        }
        self.redende.contains(&wer)
    }
    /// The others: who is near first, by distance, then by name; who has no voice chat comes last.
    pub fn andere(&self) -> Vec<(Mensch, Option<f64>)> {
        let u = sperre(&UMGEBUNG);
        let orte: HashMap<u128, f64> = u.ich.map_or_else(HashMap::new, |(ich, _)| u.da.iter().map(|n| (n.uuid, fern(ich, n.ort))).collect());
        let fremd = self.fremde.iter().map(|(uuid, n)| Mensch {
            uuid: *uuid,
            name: if n.is_empty() { tr("Unbekannte Stimme", "Unknown voice").to_owned() } else { n.clone() },
            ..Mensch::default()
        });
        let mut l: Vec<_> = self.menschen.values().cloned().chain(fremd).filter(|m| m.uuid != self.ich).map(|m| { let f = orte.get(&m.uuid).copied(); (m, f) }).collect();
        l.sort_by(|(a, x), (b, y)| a.fort.cmp(&b.fort).then_with(|| x.unwrap_or(f64::MAX).total_cmp(&y.unwrap_or(f64::MAX))).then_with(|| a.name.to_lowercase().cmp(&b.name.to_lowercase())));
        l
    }
    pub fn stand_text(&self) -> (&'static str, bool) {
        if let Some(f) = *sperre(&self.mund.fehler) {
            return (if f == "mic" { tr("Kein Mikrofon gefunden", "No microphone found") } else { tr("Kein Lautsprecher gefunden", "No speakers found") }, false);
        }
        match &self.weg {
            _ if self.server.is_none() => (tr("Geh auf einen Server, um zu reden", "Join a server to talk"), false),
            Weg::Server(_) if self.verbunden() => (tr("Verbunden über den Server", "Connected through the server"), true),
            Weg::Raum if self.verbunden() => (tr("Verbunden ohne Server-Mod", "Connected without a server mod"), true),
            Weg::Raum if self.leitung.as_ref().is_some_and(|l| l.stand() == Stand::Weg) => (tr("Vermittler nicht erreichbar", "Relay can't be reached"), false),
            Weg::Keins { .. } => (tr("Dieser Server hat keinen Voice-Chat", "This server has no voice chat"), false),
            _ => (tr("Verbindet …", "Connecting…"), false),
        }
    }
}
fn fern(a: [f64; 3], b: [f64; 3]) -> f64 {
    (0..3).map(|i| (a[i] - b[i]).powi(2)).sum::<f64>().sqrt()
}
/// A string as JSON has it.
fn wort(t: &str) -> String {
    let mut a = String::from("\"");
    for c in t.chars() {
        match c {
            '"' | '\\' => a.extend(['\\', c]),
            c if c < ' ' => {}
            c => a.push(c),
        }
    }
    a + "\""
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::geraete::{Sprechweg, mische};

    #[test]
    fn einstellungen_bleiben() {
        let mut a = Stube::neu();
        a.lies("mic=Rode = Caster\ngain=5\nfilter=2\nkey=false\nvolume=nan\nthreshold=-500\nplayer=00000000000000000000000000000007 0.5 true\nplayer=x\nmist\nfilter=2\n");
        assert_eq!((a.regeln.ein.as_deref(), a.regeln.wunsch.mehr, a.regeln.wunsch.filter, a.regeln.taste, a.regeln.laut, a.regeln.schwelle), (Some("Rode = Caster"), 5.0, Filter::Stark, false, 1.0, -70.0));
        let mut b = Stube::neu();
        b.lies(&a.schreibe());
        assert_eq!(a.schreibe(), b.schreibe());
        assert_eq!(b.laut[&7], (0.5, true));
        assert_eq!(wort("a\"\\\n§"), "\"a\\\"\\\\§\"");
    }
    #[test]
    fn fragt_beide_versionen_und_gibt_dann_auf() {
        let mut s = Stube::neu();
        s.ohne_server = false;
        let t = Instant::now();
        s.tick(Some("a".into()), t);
        assert_eq!(s.post.len(), 1, "waits a moment for the server to speak");
        s.tick(Some("a".into()), t + Duration::from_secs(2));
        assert_eq!(s.post.last().unwrap(), &("voicechat:request_secret", vec![0, 0, 0, 21]));
        s.tick(Some("a".into()), t + Duration::from_secs(6));
        assert_eq!(s.post.last().unwrap().1, [0, 0, 0, 20]);
        s.tick(Some("a".into()), t + Duration::from_secs(11));
        assert!(matches!(s.weg, Weg::Keins { .. }));
        s.tick(None, t + Duration::from_secs(12));
        assert!(matches!(s.weg, Weg::Nichts) && s.post.is_empty());
        // A server that says what it speaks, or did before, is asked right the first time.
        s.versionen.insert("b".into(), 20);
        for name in ["b", "c"] {
            s.tick(Some(name.into()), t);
            s.kanaele(b"voicechat:update_state");
            s.tick(Some(name.into()), t);
            assert_eq!(s.post.last().unwrap(), &("voicechat:request_secret", vec![0, 0, 0, 20]));
        }
    }
    /// The order servers keep: the people, the groups, and only then the key.
    #[test]
    fn die_liste_kommt_vor_dem_schluessel() {
        for v in [20, 21] {
            let mut s = Stube::neu();
            s.tick(Some("a".into()), Instant::now());
            let mut wer = |uuid: u128, name: &str, gruppe: Option<u128>| {
                let mut b = if v == 21 { vec![if gruppe.is_some() { 0x20 } else { 0 }] } else { vec![0, 0] };
                b.extend(uuid.to_be_bytes());
                b.push(name.len() as u8);
                b.extend(name.as_bytes());
                if v == 20 {
                    b.push(gruppe.is_some().into());
                }
                b.extend(gruppe.map(u128::to_be_bytes).into_iter().flatten());
                b
            };
            s.botschaft("states", &[&2i32.to_be_bytes()[..], &wer(1, "Mia", None), &wer(2, "Alex", Some(7))].concat());
            s.botschaft("add_group", &[&7u128.to_be_bytes()[..], b"\x03Abc", &[0, 0, 0, 0, 0]].concat());
            let mut g = vec![7u8; 16];
            g.extend((v == 21).then_some(5u128.to_be_bytes()).into_iter().flatten());
            g.extend(1i32.to_be_bytes());
            g.extend(1u128.to_be_bytes());
            g.push(0);
            g.extend(1024i32.to_be_bytes());
            g.extend(48f64.to_be_bytes());
            g.extend(1000i32.to_be_bytes());
            g.extend(b"\x01\x09127.0.0.1\x01");
            s.botschaft("secret", &g);
            assert!(matches!(&s.weg, Weg::Server(g) if g.version == v));
            assert_eq!(s.andere().iter().map(|(m, _)| (&*m.name, m.gruppe)).collect::<Vec<_>>(), [("Alex", Some(7))]);
            assert_eq!(s.gruppen[&7].name, "Abc");
            s.botschaft("state", &wer(3, "Steve", None));
            // One who is heard but was never named can be set as well, by the name the game knows.
            s.ohr.hoere(4, 4, Woher::Gruppe, 0, vec![1]);
            s.stelle();
            assert_eq!(s.andere().len(), 3);
            sperre(&UMGEBUNG).namen.insert(4, "Kiki".into());
            s.stelle();
            assert_eq!(s.andere().iter().map(|(m, _)| m.name.clone()).collect::<Vec<_>>(), ["Alex", "Kiki", "Steve"]);
        }
    }
    /// The whole way: a microphone's frames through filter, gate and Opus to a pair of ears.
    #[test]
    fn mikro_test_man_hoert_sich() {
        let s = Stube::neu();
        sperre(&s.mund.regeln).test = true;
        let mut w = Sprechweg::neu();
        let mut laut = 0f32;
        for i in 0..200 {
            let mut t: Vec<f32> = (0..960).map(|k| ((i * 960 + k) as f32 * 0.03).sin() * 0.1).collect();
            w.frame(&s.mund, &s.ohr, &mut t);
            sperre(&s.ohr.sprecher).values_mut().for_each(|s| s.laut = [1.0, 0.5]);
            let [l, r] = mische(&s.ohr, 1.0);
            if i > 100 {
                laut = laut.max(ton::rms(&l));
                assert!(ton::rms(&r) < ton::rms(&l) * 0.6 + 1e-4);
            }
        }
        assert!(laut > 0.01, "{laut}");
        assert!(sperre(&s.ohr.sprecher).contains_key(&ICH));
        // Muted, nothing leaves, whatever is held.
        let (tx, rx) = std::sync::mpsc::channel();
        *sperre(&s.mund.ziel) = Some(tx);
        let r = |stumm| { let mut r = sperre(&s.mund.regeln); (r.test, r.stumm) = (false, stumm) };
        r(true);
        s.mund.auf.store(true, Relaxed);
        let mut rede = |n: usize| (0..n).for_each(|_| w.frame(&s.mund, &s.ohr, &mut [0.1; 960]));
        rede(20);
        assert!(rx.try_iter().all(|a| matches!(a, Auftrag::Ton(p) if p.opus.is_empty())));
        r(false);
        rede(10);
        s.mund.auf.store(false, Relaxed);
        rede(20);
        let alle: Vec<_> = rx.try_iter().map(|a| if let Auftrag::Ton(p) = a { (p.nr, p.opus.is_empty()) } else { panic!() }).collect();
        assert!(alle.len() > 12 && alle.len() < 22, "{}", alle.len());
        assert!(alle.windows(2).all(|w| w[1].0 == w[0].0 + 1), "no gap in the numbers");
        assert!(alle.last().unwrap().1 && alle.iter().filter(|a| a.1).count() == 1, "ends once");
    }
}
