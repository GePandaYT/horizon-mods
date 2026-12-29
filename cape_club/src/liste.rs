//! The public list: capes players have put there, with everyone's ratings. It only keeps the
//! small form of a cape, who added it, and the stars. Wearing a cape needs none of this.
use crate::json::{Json, base64, von_base64};
use crate::klub::{Cape, Klub, Konto, Sitzung, faden, klub};
use crate::sprache::t as tr;
use std::sync::{Arc, OnceLock};

/// What only the game can do for the list.
pub struct Bruecke {
    /// Asks an address; with a text it is a POST. `Err` when nothing answered.
    pub http: fn(&str, Option<&str>, Option<&str>) -> Result<(u16, Vec<u8>), String>,
    /// Proves whose account this is: JSON fields, signed over this message.
    pub ausweis: fn(&Sitzung, &str) -> Result<String, String>,
}
static BRUECKE: OnceLock<Bruecke> = OnceLock::new();
pub fn verbinde(b: Bruecke) {
    let _ = BRUECKE.set(b);
}

/// Where the list lives, unless the settings name another place.
pub const SERVER: &str = "https://cape-club.gepanda.workers.dev";

/// Which capes of the list to show, and in what order.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Sicht {
    #[default]
    Beliebt,
    Neu,
    /// Those waiting for a decision; only for who looks after the list.
    Wartet,
}
/// A cape in the list.
#[derive(Clone)]
pub struct Eintrag {
    /// Its number in the list; `cape.id` is the one in this game.
    pub nr: String,
    pub von: String,
    pub besitzer: String,
    pub sterne: f64,
    pub stimmen: u32,
    /// Why it waits for a decision.
    pub warum: String,
    pub cape: Cape,
}
impl Eintrag {
    fn lies(j: &Json) -> Option<Self> {
        let nr = j.feld("id").wort().to_owned();
        let gut = nr.len() == 32 && nr.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b));
        gut.then_some(())?;
        Some(Self {
            nr,
            von: j.feld("by").wort().chars().take(16).collect(),
            besitzer: j.feld("owner").wort().to_owned(),
            sterne: j.feld("stars").zahl().clamp(0.0, 5.0),
            stimmen: j.feld("votes").zahl() as u32,
            warum: j.feld("why").wort().chars().take(160).collect(),
            cape: Cape::neu(von_base64(j.feld("data").wort())?)?,
        })
    }
}
#[derive(Default)]
pub struct Liste {
    server: String,
    /// Signed in as this account.
    token: Option<(u128, String)>,
    pub capes: Vec<Eintrag>,
    pub mehr: bool,
    /// Who looks after the list, as the list says. It checks that itself for everything it allows.
    pub chef: String,
    pub laedt: bool,
    /// Counts requests, so a late answer to an old one is dropped.
    frage: u64,
}
impl Liste {
    pub fn da(&self) -> bool {
        !self.server.is_empty()
    }
    pub fn stelle_ein(&mut self, server: &str) {
        let neu = adresse(if server.trim().is_empty() { SERVER } else { server }).unwrap_or_default();
        if neu != self.server {
            *self = Self { server: neu, frage: self.frage + 1, ..Self::default() };
        }
    }
}

/// Only `https://host[:port]`, or this computer for trying things out.
pub fn adresse(t: &str) -> Option<String> {
    let t = t.trim().trim_end_matches('/');
    let (hier, rest) = match (t.strip_prefix("https://"), t.strip_prefix("http://")) {
        (Some(r), _) => (false, r),
        (_, Some(r)) => (true, r),
        _ => return None,
    };
    let gut = !rest.is_empty() && rest.bytes().all(|b| b.is_ascii_alphanumeric() || b"-.:".contains(&b));
    let name = rest.split(':').next().unwrap_or("");
    (gut && (!hier || matches!(name, "localhost" | "127.0.0.1"))).then(|| t.to_ascii_lowercase())
}

fn satz(code: &str, status: u16) -> String {
    match code {
        "sign_in" | "too_late" | "not_confirmed" => tr("Die Anmeldung hat nicht geklappt. Versuch es nochmal.", "Signing in failed. Try again.").into(),
        "banned" => tr("Du bist für die Liste gesperrt.", "You are banned from the list.").into(),
        "exists" => tr("Dieses Cape ist schon in der Liste.", "This cape is in the list already.").into(),
        "too_many" => tr("Genug Capes für heute.", "That's enough capes for today.").into(),
        "refused" => tr("Abgelehnt: Dieses Bild passt nicht in die Liste.", "Refused: this picture doesn't belong on the list.").into(),
        "bad_link" => tr("Das ist kein gültiger Discord-Webhook.", "That isn't a working Discord webhook.").into(),
        "own_cape" => tr("Dein eigenes Cape kannst du nicht bewerten.", "You can't rate your own cape.").into(),
        "gone" => tr("Dieses Cape gibt es nicht mehr.", "This cape is gone.").into(),
        _ => format!("{} ({status})", tr("Die Liste lehnt das ab", "The list refused")),
    }
}
/// One request; anything but a 2xx is an error to show.
fn json(url: &str, token: Option<&str>, text: Option<&str>) -> Result<Json, (u16, String)> {
    let b = BRUECKE.get().ok_or((0, String::new()))?;
    let (status, inhalt) = (b.http)(url, token, text)
        .map_err(|_| (0, tr("Die öffentliche Liste antwortet nicht.", "The public list doesn't answer.").to_owned()))?;
    let j = Json::lies(&inhalt);
    if (200..300).contains(&status) {
        return j.ok_or((0, tr("Unter der Adresse ist keine Cape-Liste.", "There is no cape list at that address.").into()));
    }
    let code = j.map(|j| j.feld("error").wort().to_owned()).unwrap_or_default();
    Err((status, satz(&code, status)))
}

/// Signs in with what Mojang has signed for this account. The message names this one list and is
/// good once, so the proof can't be used anywhere else.
fn melde_an(server: &str, konto: &Konto) -> Result<String, String> {
    let b = BRUECKE.get().ok_or_else(String::new)?;
    let url = format!("{server}/v1/sign-in");
    let aufgabe = json(&url, None, Some("{}")).map_err(|e| e.1)?.feld("challenge").wort().to_owned();
    if aufgabe.len() != 64 || !aufgabe.bytes().all(|c| c.is_ascii_hexdigit()) {
        return Err(satz("", 0));
    }
    let host = server.split("//").nth(1).unwrap_or("");
    let ausweis = (b.ausweis)(&konto.sitzung, &format!("cape_club|{host}|{aufgabe}"))?;
    let ja = json(&url, None, Some(&format!("{{\"challenge\":\"{aufgabe}\",{ausweis}}}"))).map_err(|e| e.1)?;
    let token = ja.feld("token").wort();
    if token.len() == 64 && token.bytes().all(|c| c.is_ascii_hexdigit()) { Ok(token.to_owned()) } else { Err(satz("sign_in", 0)) }
}
/// A request in the player's name; signs in first if that is needed.
fn als_ich(pfad: &str, text: &str) -> Result<Json, String> {
    let (server, konto, token) = {
        let k = klub();
        (k.liste.server.clone(), k.konto.clone(), k.liste.token.clone())
    };
    let konto = konto.ok_or(tr("Dafür musst du mit deinem Minecraft-Konto angemeldet sein.", "You have to be signed in to Minecraft for that."))?;
    let mut token = token.filter(|t| t.0 == konto.uuid).map(|t| t.1);
    for versuch in 0..2 {
        let schluessel = match token.take() {
            Some(t) => t,
            None => {
                let t = melde_an(&server, &konto)?;
                klub().liste.token = Some((konto.uuid, t.clone()));
                t
            }
        };
        match json(&format!("{server}{pfad}"), Some(&schluessel), Some(text)) {
            Err((401, _)) if versuch == 0 => klub().liste.token = None,
            r => return r.map_err(|e| e.1),
        }
    }
    Err(satz("sign_in", 401))
}

impl Klub {
    /// Whether this player looks after the list.
    pub fn ist_chef(&self) -> bool {
        self.konto.as_ref().is_some_and(|i| format!("{:032x}", i.uuid) == self.liste.chef)
    }
    pub fn hole_liste(&mut self, sicht: Sicht, blatt: usize) {
        self.liste.frage += 1;
        self.liste.mehr = false;
        self.liste.capes.clear();
        if !self.liste.da() {
            return;
        }
        self.liste.laedt = true;
        let nr = self.liste.frage;
        let url = format!("{}/v1/capes?sort={}&page={blatt}", self.liste.server, if sicht == Sicht::Neu { "new" } else { "top" });
        faden(move || {
            let r = if sicht == Sicht::Wartet {
                als_ich("/v1/admin/waiting", &format!("{{\"page\":{blatt}}}"))
            } else {
                json(&url, None, None).map_err(|e| e.1)
            };
            // Unpacked here, beside the game.
            let r = r.map(|j| {
                let capes: Vec<Eintrag> = if let Json::Liste(l) = j.feld("capes") { l.iter().take(10).filter_map(Eintrag::lies).collect() } else { Vec::new() };
                (capes, *j.feld("more") == Json::Ja(true), j.feld("admin").wort().to_owned())
            });
            let mut k = klub();
            if k.liste.frage != nr {
                return;
            }
            k.liste.laedt = false;
            match r {
                Ok((capes, mehr, chef)) => (k.liste.capes, k.liste.mehr, k.liste.chef) = (capes, mehr, chef),
                Err(e) => k.sage(e, true),
            }
        });
    }
    /// Runs one change at the list; `danach` gets the answer and what to say.
    fn aendere_liste(&mut self, pfad: String, text: String, danach: impl FnOnce(&mut Klub, Json) -> &'static str + Send + 'static) {
        self.tue(move || {
            let j = als_ich(&pfad, &text)?;
            Ok(Some(danach(&mut klub(), j).to_owned()))
        });
    }
    /// Adds the own cape for everyone to find.
    pub fn stelle_aus(&mut self) {
        let Some(gepackt) = self.eigener.as_ref().map(|c| Arc::clone(&c.gepackt)) else { return };
        self.tue(move || {
            let klein = crate::versteck::entpacke(&gepackt).ok_or_else(String::new)?.winzig();
            let j = als_ich("/v1/capes", &format!("{{\"data\":\"{}\",\"small\":\"{}\"}}", base64(&gepackt), base64(&klein)))?;
            Ok(Some(
                if *j.feld("waiting") == Json::Ja(true) {
                    tr("Dein Cape wird noch angesehen, dann kommt es in die Liste.", "Someone looks at your cape first, then it joins the list.")
                } else {
                    tr("Dein Cape ist jetzt in der öffentlichen Liste.", "Your cape is in the public list now.")
                }
                .to_owned(),
            ))
        });
    }
    pub fn bewerte_liste(&mut self, nr: &str, sterne: u8) {
        self.aendere_liste(format!("/v1/capes/{nr}/rate"), format!("{{\"stars\":{sterne}}}"), |k, j| {
            if let Some(neu) = Eintrag::lies(&j)
                && let Some(e) = k.liste.capes.iter_mut().find(|e| e.nr == neu.nr)
            {
                *e = neu;
            }
            tr("Danke für die Bewertung!", "Thanks for rating!")
        });
    }
    pub fn melde(&mut self, nr: &str) {
        self.aendere_liste(format!("/v1/capes/{nr}/report"), "{}".into(), |_, _| tr("Gemeldet. Danke!", "Reported. Thanks!"));
    }
    /// For who looks after the list: `keep`, `delete` or `ban` (its owner, with all their capes).
    pub fn entscheide(&mut self, nr: &str, was: &'static str) {
        let weg = nr.to_owned();
        self.aendere_liste(format!("/v1/capes/{nr}/decide"), format!("{{\"action\":\"{was}\"}}"), move |k, _| {
            let von = k.liste.capes.iter().find(|e| e.nr == weg).map(|e| e.besitzer.clone());
            k.liste.capes.retain(|e| e.nr != weg && (was != "ban" || Some(&e.besitzer) != von.as_ref()));
            match was {
                "keep" => tr("Bleibt in der Liste.", "Stays on the list."),
                "ban" => tr("Spieler gesperrt.", "Player banned."),
                _ => tr("Gelöscht.", "Deleted."),
            }
        });
    }
    /// Where the list sends its messages: a Discord webhook, from the clipboard.
    pub fn verbinde_discord(&mut self, link: &str) {
        let link = link.trim();
        if !link.starts_with("https://") || !link.contains("/api/webhooks/") || link.bytes().any(|b| b <= b' ' || b"\"\\".contains(&b)) {
            return self.sage(tr("Kopier zuerst deinen Discord-Webhook-Link, dann klick hier.", "Copy your Discord webhook link first, then click here."), true);
        }
        self.aendere_liste("/v1/admin/discord".into(), format!("{{\"url\":\"{link}\"}}"), |_, _| tr("Verbunden! Schau in Discord.", "Connected! Look at Discord."));
    }
    pub fn loesche(&mut self, nr: &str) {
        let weg = nr.to_owned();
        self.aendere_liste(format!("/v1/capes/{nr}/delete"), "{}".into(), move |k, _| {
            k.liste.capes.retain(|e| e.nr != weg);
            tr("Aus der Liste genommen.", "Taken off the list.")
        });
    }
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use crate::klub::tests::warte;
    use std::io::{Read, Write};

    #[test]
    fn nur_sichere_adressen() {
        assert_eq!(adresse(" https://Capes.Example.org/ ").as_deref(), Some("https://capes.example.org"));
        assert_eq!(adresse("http://localhost:8787").as_deref(), Some("http://localhost:8787"));
        for t in ["", "http://example.org", "ftp://x", "https://", "https://a/b", "https://a@b", "http://localhost.evil.org", "https://a?x"] {
            assert_eq!(adresse(t), None, "{t}");
        }
    }
    pub fn http(url: &str, token: Option<&str>, text: Option<&str>) -> Result<(u16, Vec<u8>), String> {
        let (host, pfad) = url.strip_prefix("http://").unwrap().split_once('/').unwrap();
        let mut s = std::net::TcpStream::connect(host).map_err(|e| e.to_string())?;
        let auth = token.map(|t| format!("Authorization: Bearer {t}\r\n")).unwrap_or_default();
        let (art, t) = text.map_or(("GET", ""), |t| ("POST", t));
        write!(s, "{art} /{pfad} HTTP/1.0\r\nHost: {host}\r\n{auth}Content-Length: {}\r\n\r\n{t}", t.len()).unwrap();
        let mut b = Vec::new();
        s.read_to_end(&mut b).unwrap();
        let kopf = b.windows(4).position(|w| w == b"\r\n\r\n").unwrap();
        Ok((std::str::from_utf8(&b[9..12]).unwrap().parse().unwrap(), b[kopf + 4..].to_vec()))
    }
    pub fn ausweis(s: &crate::klub::Sitzung, nachricht: &str) -> Result<String, String> {
        let name = s.downcast_ref::<String>().unwrap();
        let url = format!("{}/ausweis/{name}", std::env::var("MOJANG_TEST").unwrap());
        Ok(String::from_utf8(http(&url, None, Some(nachricht))?.1).unwrap())
    }
    /// Against the real server program, with a stand-in for Mojang (`pruefe.py` starts both).
    /// Called from the club's test, since they share one club.
    pub fn rundgang() {
        let Ok(server) = std::env::var("CAPE_CLUB_TEST") else { return };
        let konto = |n: &str, uuid| Some(Konto { name: n.into(), uuid, sitzung: Arc::new(n.to_owned()) });
        klub().liste.stelle_ein(&server);
        klub().konto = konto("Anna", 0xA11);
        let id = klub().eigener.as_ref().unwrap().id.clone();
        klub().stelle_aus();
        warte(|k| !k.arbeitet);
        assert!(!klub().meldung.as_ref().unwrap().1, "{}", klub().meldung.as_ref().unwrap().0);
        // Someone who never met Anna finds it.
        klub().konto = konto("Ben", 0xB3F);
        klub().hole_liste(Sicht::Beliebt, 0);
        warte(|k| k.liste.capes.len() == 1 && !k.liste.laedt);
        let e = klub().liste.capes[0].clone();
        assert_eq!((e.von.as_str(), &e.cape.id), ("Anna", &id));
        klub().bewerte_liste(&e.nr, 4);
        warte(|k| k.liste.capes[0].stimmen == 1);
        klub().loesche(&e.nr);
        warte(|k| !k.arbeitet);
        assert!(klub().meldung.as_ref().unwrap().1, "not Ben's to delete");
        // Ben looks after this list (`pruefe.py` says so), Anna doesn't.
        assert!(klub().ist_chef());
        klub().verbinde_discord("C:\\bild.png");
        assert!(klub().meldung.as_ref().unwrap().1 && !klub().arbeitet);
        klub().hole_liste(Sicht::Wartet, 0);
        warte(|k| !k.liste.laedt);
        assert!(klub().liste.capes.is_empty());
        klub().entscheide(&e.nr, "keep");
        warte(|k| !k.arbeitet);
        assert!(!klub().meldung.as_ref().unwrap().1);
        // A lost session is renewed by itself.
        klub().liste.token.as_mut().unwrap().1 = "0".repeat(64);
        klub().melde(&e.nr);
        warte(|k| !k.arbeitet);
        assert!(!klub().meldung.as_ref().unwrap().1);
        klub().konto = konto("Anna", 0xA11);
        assert!(!klub().ist_chef());
        klub().entscheide(&e.nr, "ban");
        warte(|k| !k.arbeitet);
        assert!(klub().meldung.as_ref().unwrap().1, "not Anna's to decide");
        klub().loesche(&e.nr);
        warte(|k| !k.arbeitet);
        assert!(!klub().meldung.as_ref().unwrap().1);
        klub().liste.stelle_ein("http://localhost:1");
        klub().hole_liste(Sicht::Neu, 0);
        warte(|k| !k.liste.laedt);
        assert!(klub().meldung.as_ref().unwrap().1);
    }
}
