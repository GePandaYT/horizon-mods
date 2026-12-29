//! Just enough JSON for the list's answers.
#[derive(Clone, Debug, PartialEq)]
pub enum Json {
    Nichts,
    Ja(bool),
    Zahl(f64),
    Wort(String),
    Liste(Vec<Json>),
    Karte(Vec<(String, Json)>),
}
impl Json {
    pub fn lies(b: &[u8]) -> Option<Self> {
        let mut rest = std::str::from_utf8(b).ok()?;
        let w = wert(&mut rest, 0)?;
        rest.trim_start().is_empty().then_some(w)
    }
    pub fn feld(&self, name: &str) -> &Json {
        match self {
            Json::Karte(k) => k.iter().find(|(n, _)| n == name).map_or(&Json::Nichts, |(_, w)| w),
            _ => &Json::Nichts,
        }
    }
    pub fn wort(&self) -> &str {
        if let Json::Wort(t) = self { t } else { "" }
    }
    pub fn zahl(&self) -> f64 {
        if let Json::Zahl(z) = self { *z } else { 0.0 }
    }
}
fn ist(s: &mut &str, was: &str) -> bool {
    *s = s.trim_start();
    s.strip_prefix(was).map(|r| *s = r).is_some()
}
fn wert(s: &mut &str, tief: usize) -> Option<Json> {
    if tief > 16 {
        return None;
    }
    for (w, j) in [("null", Json::Nichts), ("true", Json::Ja(true)), ("false", Json::Ja(false))] {
        if ist(s, w) {
            return Some(j);
        }
    }
    if ist(s, "\"") {
        return wort(s).map(Json::Wort);
    }
    if ist(s, "[") {
        let mut l = Vec::new();
        while !(l.is_empty() && ist(s, "]")) {
            l.push(wert(s, tief + 1)?);
            if ist(s, "]") {
                break;
            }
            ist(s, ",").then_some(())?;
        }
        return Some(Json::Liste(l));
    }
    if ist(s, "{") {
        let mut k = Vec::new();
        while !(k.is_empty() && ist(s, "}")) {
            ist(s, "\"").then_some(())?;
            let name = wort(s)?;
            ist(s, ":").then_some(())?;
            k.push((name, wert(s, tief + 1)?));
            if ist(s, "}") {
                break;
            }
            ist(s, ",").then_some(())?;
        }
        return Some(Json::Karte(k));
    }
    let n = s.find(|c: char| !(c.is_ascii_digit() || "+-.eE".contains(c))).unwrap_or(s.len());
    let (z, rest) = s.split_at(n);
    *s = rest;
    z.parse().ok().map(Json::Zahl)
}
/// The rest of a string, after its first quote.
fn wort(s: &mut &str) -> Option<String> {
    let mut aus = String::new();
    let mut c = s.chars();
    loop {
        match c.next()? {
            '"' => {
                *s = c.as_str();
                return Some(aus);
            }
            '\\' => match c.next()? {
                'n' => aus.push('\n'),
                't' => aus.push('\t'),
                'r' => aus.push('\r'),
                'u' => {
                    let mut n = 0;
                    for _ in 0..4 {
                        n = n * 16 + c.next()?.to_digit(16)?;
                    }
                    // Names here are plain letters; halves of rarer signs aren't worth more.
                    aus.push(char::from_u32(n).unwrap_or('\u{FFFD}'));
                }
                x => aus.push(x),
            },
            x => aus.push(x),
        }
    }
}
const ZEICHEN: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
pub fn base64(daten: &[u8]) -> String {
    let mut aus = String::with_capacity(daten.len().div_ceil(3) * 4);
    for d in daten.chunks(3) {
        let n = u32::from(d[0]) << 16 | u32::from(*d.get(1).unwrap_or(&0)) << 8 | u32::from(*d.get(2).unwrap_or(&0));
        for i in 0..4 {
            aus.push(if i <= d.len() { char::from(ZEICHEN[(n >> (18 - 6 * i) & 63) as usize]) } else { '=' });
        }
    }
    aus
}
pub fn von_base64(t: &str) -> Option<Vec<u8>> {
    let mut aus = Vec::with_capacity(t.len() / 4 * 3);
    let (mut n, mut bits) = (0u32, 0);
    for c in t.trim_end_matches('=').bytes() {
        n = n << 6 | ZEICHEN.iter().position(|z| *z == c)? as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            aus.push((n >> bits) as u8);
            n &= (1 << bits) - 1;
        }
    }
    Some(aus)
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn lesen_und_schreiben() {
        let w = Json::lies(br#" {"a":[1,-2.5e1,{"b":null}, []],"t":"\u00e4\"x\n","j":true, "k":{}} "#).unwrap();
        assert_eq!((w.feld("t").wort(), w.feld("j")), ("ä\"x\n", &Json::Ja(true)));
        assert_eq!(*w.feld("a"), Json::Liste(vec![Json::Zahl(1.0), Json::Zahl(-25.0), Json::Karte(vec![("b".into(), Json::Nichts)]), Json::Liste(vec![])]));
        for kaputt in ["", "{", "[1,]", "\"a", "{\"a\"1}", "[1] x", "tru", "\"\\u12"] {
            assert_eq!(Json::lies(kaputt.as_bytes()), None, "{kaputt}");
        }
        assert!(Json::lies("[".repeat(5000).as_bytes()).is_none());
        for n in 0..9u8 {
            let b: Vec<u8> = (0..n).map(|i| i.wrapping_mul(77).wrapping_add(200)).collect();
            assert_eq!(von_base64(&base64(&b)), Some(b));
        }
        assert_eq!(base64(b"Ma"), "TWE=");
    }
}
