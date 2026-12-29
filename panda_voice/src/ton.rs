//! Sound without devices: what happens to the microphone before it is sent, and to the voices of
//! others before they are heard. Everything runs at 48 kHz in frames of 20 ms.
use nnnoiseless::DenoiseState;
use rusty_opus::{Application, OpusDecoder, OpusEncoder};
use std::collections::{BTreeMap, VecDeque};
use std::f32::consts::PI;

pub const RATE: usize = 48_000;
pub const FRAME: usize = 960;

pub fn db(faktor: f32) -> f32 {
    20.0 * faktor.max(1e-6).log10()
}
pub fn faktor(db: f32) -> f32 {
    10f32.powf(db / 20.0)
}
pub fn rms(t: &[f32]) -> f32 {
    (t.iter().map(|s| s * s).sum::<f32>() / t.len().max(1) as f32).sqrt()
}

/// Changes the sample rate with a windowed sinc, so that nothing above the lower rate's range
/// folds back into the voice as hiss.
pub struct Umrechner {
    schritt: f64,
    ort: f64,
    alt: Vec<f32>,
    /// The filter at `TEILE` places between two samples.
    tafel: Vec<[f32; 2 * HALB]>,
}
const HALB: usize = 16;
const TEILE: usize = 256;
impl Umrechner {
    pub fn neu(von: u32, nach: u32) -> Self {
        let grenze = (f64::from(nach) / f64::from(von)).min(1.0) as f32 * 0.94;
        let tafel = (0..=TEILE)
            .map(|t| {
                let bruch = t as f32 / TEILE as f32;
                let mut f: [f32; 2 * HALB] = std::array::from_fn(|i| {
                    let x = i as f32 - (HALB as f32 - 1.0) - bruch;
                    let sinc = if x.abs() < 1e-5 { grenze } else { (PI * x * grenze).sin() / (PI * x) };
                    let w = (x / HALB as f32).clamp(-1.0, 1.0);
                    sinc * (0.42 + 0.5 * (PI * w).cos() + 0.08 * (2.0 * PI * w).cos())
                });
                let summe: f32 = f.iter().sum();
                f.iter_mut().for_each(|v| *v /= summe);
                f
            })
            .collect();
        Self { schritt: f64::from(von) / f64::from(nach), ort: 0.0, alt: vec![0.0; 2 * HALB], tafel }
    }
    pub fn rechne(&mut self, ein: &[f32], aus: &mut Vec<f32>) {
        if self.schritt == 1.0 {
            return aus.extend_from_slice(ein);
        }
        self.alt.extend_from_slice(ein);
        while self.ort as usize + 2 * HALB <= self.alt.len() {
            let i = self.ort as usize;
            let t = (self.ort - i as f64) as f32 * TEILE as f32;
            let (a, b) = (&self.tafel[t as usize], &self.tafel[(t as usize + 1).min(TEILE)]);
            let m = t.fract();
            aus.push(self.alt[i..i + 2 * HALB].iter().zip(a.iter().zip(b)).map(|(s, (a, b))| s * (a + (b - a) * m)).sum());
            self.ort += self.schritt;
        }
        let weg = (self.ort as usize).min(self.alt.len());
        self.alt.drain(..weg);
        self.ort -= weg as f64;
    }
}

/// Many interfaces offer a stereo pair with the voice on one side only; averaging would halve it.
#[derive(Default)]
pub struct Mono {
    kraft: Vec<f32>,
}
impl Mono {
    pub fn mische(&mut self, ein: &[f32], kanaele: usize, aus: &mut Vec<f32>) {
        let k = kanaele.max(1);
        if k == 1 {
            return aus.extend_from_slice(ein);
        }
        self.kraft.resize(k, 0.0);
        for bild in ein.chunks_exact(k) {
            for (e, s) in self.kraft.iter_mut().zip(bild) {
                *e += (s * s - *e) * 0.0005;
            }
        }
        let laut = self.kraft.iter().copied().fold(0.0, f32::max);
        let dabei: Vec<bool> = self.kraft.iter().map(|e| *e >= laut * 0.1).collect();
        let zahl = dabei.iter().filter(|d| **d).count().max(1) as f32;
        aus.extend(ein.chunks_exact(k).map(|b| b.iter().zip(&dabei).filter(|(_, d)| **d).map(|(s, _)| s).sum::<f32>() / zahl));
    }
}

/// Takes the rumble of desks, fans and breath away.
struct Hochpass {
    a: [f32; 2],
    b: [f32; 3],
    z: [f32; 2],
}
impl Hochpass {
    fn neu(hz: f32) -> Self {
        let w = 2.0 * PI * hz / RATE as f32;
        let (alpha, cos) = (w.sin() / (2.0 * std::f32::consts::FRAC_1_SQRT_2), w.cos());
        let a0 = 1.0 + alpha;
        Self { a: [-2.0 * cos / a0, (1.0 - alpha) / a0], b: [(1.0 + cos) / 2.0 / a0, -(1.0 + cos) / a0, (1.0 + cos) / 2.0 / a0], z: [0.0; 2] }
    }
    fn tu(&mut self, s: f32) -> f32 {
        let y = self.b[0] * s + self.z[0];
        self.z[0] = self.b[1] * s - self.a[0] * y + self.z[1];
        self.z[1] = self.b[2] * s - self.a[1] * y;
        y
    }
}

/// Holds peaks below full scale. It looks 5 ms ahead, so nothing is ever cut off hard.
struct Begrenzer {
    vor: VecDeque<f32>,
    g: f32,
}
const VORAUS: usize = 240;
const DECKE: f32 = 0.89;
impl Begrenzer {
    fn neu() -> Self {
        Self { vor: vec![0.0; VORAUS].into(), g: 1.0 }
    }
    fn tu(&mut self, t: &mut [f32]) {
        // The peak of every stretch ahead, from the back.
        let alle: Vec<f32> = self.vor.iter().copied().chain(t.iter().copied()).collect();
        let mut fenster: VecDeque<usize> = VecDeque::new();
        for (i, s) in alle.iter().enumerate() {
            while fenster.back().is_some_and(|j| alle[*j].abs() <= s.abs()) {
                fenster.pop_back();
            }
            fenster.push_back(i);
            if i < VORAUS {
                continue;
            }
            let n = i - VORAUS;
            while fenster.front().is_some_and(|j| *j < n) {
                fenster.pop_front();
            }
            let ziel = (DECKE / alle[fenster[0]].abs().max(DECKE)).min(1.0);
            self.g += (ziel - self.g) * if ziel < self.g { 0.03 } else { 0.0003 };
            t[n] = (alle[n] * self.g).clamp(-0.99, 0.99);
        }
        self.vor = alle[alle.len() - VORAUS..].iter().copied().collect();
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Filter {
    Aus,
    Leicht,
    Stark,
}
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wunsch {
    pub filter: Filter,
    /// Brings quiet and loud microphones to the same loudness.
    pub auto: bool,
    /// On top of that, in dB.
    pub mehr: f32,
}
/// What one frame of the microphone turned out to be.
#[derive(Clone, Copy, Debug, Default)]
pub struct Mess {
    /// Loudness in dB below full scale, as it is sent.
    pub pegel: f32,
    /// How surely someone speaks, 0 to 1.
    pub stimme: f32,
}
/// How loud a voice should be on average, in dB below full scale.
const ZIEL: f32 = -21.0;

pub struct Mikro {
    hoch: Hochpass,
    rausch: Box<DenoiseState<'static>>,
    trocken: VecDeque<f32>,
    auto: f32,
    g: f32,
    grenze: Begrenzer,
}
impl Mikro {
    pub fn neu() -> Self {
        // The filter answers half a frame late; the untouched sound waits as long.
        Self { hoch: Hochpass::neu(75.0), rausch: DenoiseState::new(), trocken: vec![0.0; 480].into(), auto: 0.0, g: 1.0, grenze: Begrenzer::neu() }
    }
    pub fn tu(&mut self, t: &mut [f32], w: Wunsch) -> Mess {
        let mut stimme = 0f32;
        for teil in t.chunks_exact_mut(480) {
            let ein: Vec<f32> = teil.iter().map(|s| self.hoch.tu(*s) * 32768.0).collect();
            let mut aus = [0f32; 480];
            // Run even when not wanted, as it also tells speech from typing.
            stimme = stimme.max(self.rausch.process_frame(&mut aus, &ein));
            self.trocken.extend(&ein);
            // A little of the room stays in: without it voices sound as if under water.
            let nass = match w.filter {
                Filter::Aus => 0.0,
                Filter::Leicht => 0.85,
                Filter::Stark => 1.0,
            };
            for (s, n) in teil.iter_mut().zip(aus) {
                let r = self.trocken.pop_front().unwrap_or(0.0);
                *s = (r + (n - r) * nass) / 32768.0;
            }
        }
        let vorher = db(rms(t));
        if !w.auto {
            self.auto = 0.0;
        } else if stimme > 0.7 && vorher > -60.0 {
            // Down quickly, up slowly, and never so far that a silent room gets loud.
            let fehlt = (ZIEL - vorher).clamp(-20.0, 24.0) - self.auto;
            self.auto += fehlt * if fehlt < 0.0 { 0.08 } else { 0.03 };
        }
        let ziel = faktor(self.auto + w.mehr);
        let ab = self.g;
        for (i, s) in t.iter_mut().enumerate() {
            *s *= ab + (ziel - ab) * (i + 1) as f32 / FRAME as f32;
        }
        self.g = ziel;
        self.grenze.tu(t);
        Mess { pegel: db(rms(t)), stimme }
    }
}

/// Whether this frame is someone speaking, not just any noise.
pub fn spricht(m: Mess, schwelle: f32) -> bool {
    m.stimme > 0.6 && m.pegel > schwelle
}
/// Decides what is sent. The voice waits here for two frames, so that a word keeps its beginning
/// although key and detection notice it a moment late, and stays open over the gaps between words.
#[derive(Default)]
pub struct Tor {
    offen: u32,
    vor: VecDeque<Vec<f32>>,
}
const VORLAUF: usize = 2;
impl Tor {
    /// The frame whose turn it is, and whether it is to be sent. `nach` frames follow the last one.
    pub fn tu(&mut self, t: &[f32], auf: bool, nach: u32) -> (Option<Vec<f32>>, bool) {
        self.offen = if auf { nach } else { self.offen.saturating_sub(1) };
        self.vor.push_back(t.to_vec());
        let raus = if self.vor.len() > VORLAUF { self.vor.pop_front() } else { None };
        (raus, self.offen > 0)
    }
}

/// Smooths the first and the last frame of a stretch, which would click otherwise.
pub fn blende(t: &mut [f32], auf: bool) {
    let n = t.len();
    for i in 0..240 {
        let g = i as f32 / 240.0;
        t[if auf { i } else { n - 1 - i }] *= g;
    }
}

pub struct Packer {
    e: OpusEncoder,
    puffer: Vec<u8>,
}
impl Packer {
    pub fn neu(musik: bool, rate: i32) -> Option<Self> {
        let mut e = OpusEncoder::new(RATE as i32, 1, if musik { Application::Audio } else { Application::Voip }).ok()?;
        e.bitrate_bps = rate;
        e.complexity = 8;
        e.use_inband_fec = true;
        e.packet_loss_perc = 5;
        Some(Self { e, puffer: vec![0; 1275] })
    }
    pub fn packe(&mut self, t: &[f32]) -> Option<Vec<u8>> {
        let n = self.e.encode(t, FRAME, &mut self.puffer).ok()?;
        (n > 0).then(|| self.puffer[..n].to_vec())
    }
}

/// The voice of one player: puts late and swapped packets in order, hides lost ones, and keeps as
/// little delay as their connection allows.
pub struct Stimme {
    d: OpusDecoder,
    da: BTreeMap<i64, Vec<u8>>,
    naechste: Option<i64>,
    /// Frames to gather before playing.
    vorrat: usize,
    laeuft: bool,
    luecke: u32,
    ruhig: u32,
    /// Left and right, now; they glide to the wanted ones.
    g: [f32; 2],
}
impl Stimme {
    pub fn neu() -> Option<Self> {
        Some(Self { d: OpusDecoder::new(RATE as i32, 1).ok()?, da: BTreeMap::new(), naechste: None, vorrat: 2, laeuft: false, luecke: 0, ruhig: 0, g: [0.0; 2] })
    }
    /// `opus` is empty where the speaker stopped.
    pub fn dazu(&mut self, nr: i64, opus: Vec<u8>) {
        if let Some(n) = self.naechste {
            // Far behind is a sender who started again; a little behind is a packet that came late.
            if nr < n - 200 {
                self.da.clear();
                self.naechste = None;
                self.laeuft = false;
            } else if nr < n {
                if !opus.is_empty() {
                    self.vorrat = (self.vorrat + 1).min(8);
                    self.ruhig = 0;
                }
                return;
            }
        }
        self.da.insert(nr, opus);
        while self.da.len() > 50 {
            self.da.pop_first();
        }
    }
    pub fn still(&self) -> bool {
        !self.laeuft && self.da.is_empty()
    }
    /// Adds the next 20 ms to `l` and `r`; false when there is nothing.
    pub fn mische(&mut self, l: &mut [f32], r: &mut [f32], ziel: [f32; 2]) -> bool {
        if !self.laeuft {
            let ende = self.da.values().any(Vec::is_empty);
            if self.da.len() < self.vorrat && !ende {
                // One or two frames alone don't wait for ever.
                self.luecke += u32::from(!self.da.is_empty());
                if self.luecke < 6 {
                    return false;
                }
            }
            let Some(erste) = self.da.keys().next().copied() else { return false };
            self.naechste = Some(erste);
            self.laeuft = true;
            self.luecke = 0;
            self.g = ziel;
        }
        let nr = self.naechste.unwrap_or(0);
        // Too much waiting: skip ahead a frame, a little at a time.
        self.ruhig += 1;
        if self.ruhig > 500 {
            self.ruhig = 0;
            self.vorrat = (self.vorrat - 1).max(2);
        }
        let mut t = [0f32; FRAME];
        let mut nr = nr;
        if self.da.len() > self.vorrat + 4 {
            if let Some(p) = self.da.remove(&nr).filter(|p| !p.is_empty()) {
                let _ = self.d.decode(&p, FRAME, &mut t);
            }
            nr += 1;
        }
        match self.da.remove(&nr) {
            Some(p) if p.is_empty() => {
                self.laeuft = false;
                self.naechste = Some(nr + 1);
                // The next words start afresh on both ends.
                if let Ok(d) = OpusDecoder::new(RATE as i32, 1) {
                    self.d = d;
                }
                return false;
            }
            Some(p) => {
                self.luecke = 0;
                if self.d.decode(&p, FRAME, &mut t).is_err() {
                    t = [0.0; FRAME];
                }
            }
            None => {
                self.luecke += 1;
                // The packet after a lost one carries a rough copy of it.
                let kopie = self.da.get(&(nr + 1)).filter(|p| !p.is_empty()).is_some_and(|p| self.d.decode_fec(p, FRAME, &mut t).is_ok());
                if !kopie && self.d.decode(&[], FRAME, &mut t).is_err() {
                    t = [0.0; FRAME];
                }
                if self.luecke > 5 {
                    // The rest never came. Next time gather a little more.
                    self.laeuft = false;
                    self.luecke = 0;
                    self.naechste = None;
                    self.vorrat = (self.vorrat + 1).min(8);
                    self.ruhig = 0;
                    return false;
                }
                blende(&mut t, false);
            }
        }
        self.naechste = Some(nr + 1);
        for (i, s) in t.iter().enumerate() {
            let m = (i + 1) as f32 / FRAME as f32;
            l[i] += s * (self.g[0] + (ziel[0] - self.g[0]) * m);
            r[i] += s * (self.g[1] + (ziel[1] - self.g[1]) * m);
        }
        self.g = ziel;
        true
    }
}

/// How loud a voice at `dort` is, left and right, for someone at `hier` who looks along `yaw`
/// (degrees, as Minecraft has them). Silent at `weit`.
pub fn raum(hier: [f64; 3], yaw: f32, dort: [f64; 3], weit: f64) -> [f32; 2] {
    let d: [f64; 3] = std::array::from_fn(|i| dort[i] - hier[i]);
    let fern = (d[0] * d[0] + d[1] * d[1] + d[2] * d[2]).sqrt();
    let laut = (1.0 - fern / weit.max(1.0)).clamp(0.0, 1.0) as f32;
    let flach = (d[0] * d[0] + d[2] * d[2]).sqrt();
    if flach < 0.3 {
        return [laut; 2];
    }
    let y = f64::from(yaw).to_radians();
    // Looking along yaw 0 is south (+z), with west (-x) to the right.
    let rechts = ((-d[0] * y.cos() - d[2] * y.sin()) / flach) as f32 * (flach.min(2.0) / 2.0) as f32;
    // Never all on one side; that is unpleasant with headphones.
    let seite = |s: f32| laut * (1.0 - 0.65 * s.max(0.0));
    [seite(rechts), seite(-rechts)]
}

/// Keeps the sum of many voices from clattering.
pub fn weich(s: f32) -> f32 {
    let a = s.abs();
    if a <= 0.8 { s } else { s.signum() * (0.8 + 0.19 * (1.0 - (-(a - 0.8) / 0.19).exp())) }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn sinus(hz: f32, laut: f32, n: usize, rate: f32) -> Vec<f32> {
        (0..n).map(|i| (2.0 * PI * hz * i as f32 / rate).sin() * laut).collect()
    }
    /// Something like a voice: a buzz with harmonics, shaped into syllables.
    pub fn sprache(laut: f32, n: usize) -> Vec<f32> {
        let mut ph = 0.0;
        (0..n)
            .map(|i| {
                let t = i as f32 / RATE as f32;
                ph += (130.0 + 25.0 * (t * 5.0).sin()) / RATE as f32;
                let silbe = (0.5 - 0.5 * (2.0 * PI * t * 3.5).cos()).powf(0.7);
                let (f1, f2) = (500.0 + 250.0 * (t * 9.0).sin(), 1500.0 + 500.0 * (t * 7.0).cos());
                let s: f32 = (1..30)
                    .map(|h| {
                        let f = h as f32 * 130.0;
                        let form = (-((f - f1) / 180.0).powi(2)).exp() + 0.5 * (-((f - f2) / 260.0).powi(2)).exp() + 0.03;
                        (2.0 * PI * ph * h as f32).sin() * form
                    })
                    .sum();
                s * silbe * laut
            })
            .collect()
    }
    fn anteil(t: &[f32], hz: f32) -> f32 {
        let (mut a, mut b) = (0.0, 0.0);
        for (i, s) in t.iter().enumerate() {
            let w = 2.0 * PI * hz * i as f32 / RATE as f32;
            a += s * w.sin();
            b += s * w.cos();
        }
        (a * a + b * b).sqrt() * 2.0 / t.len() as f32
    }
    #[test]
    fn umrechnen_laesst_die_stimme_ganz_und_faltet_nichts() {
        for von in [44_100u32, 96_000, 16_000, 192_000, 48_000] {
            let mut aus = Vec::new();
            let mut u = Umrechner::neu(von, 48_000);
            for t in sinus(1000.0, 0.5, von as usize, von as f32).chunks(441) {
                u.rechne(t, &mut aus);
            }
            assert!((aus.len() as i64 - 48_000).abs() < 60, "{von}: {}", aus.len());
            assert!((anteil(&aus[4800..43_200], 1000.0) - 0.5).abs() < 0.01, "{von}");
        }
        // 30 kHz can't be heard, and must not turn up at 18 kHz.
        let mut aus = Vec::new();
        Umrechner::neu(96_000, 48_000).rechne(&sinus(30_000.0, 0.5, 96_000, 96_000.0), &mut aus);
        assert!(db(rms(&aus[4800..43_200])) < -60.0, "{}", db(rms(&aus)));
    }
    #[test]
    fn eine_seite_ist_so_laut_wie_zwei() {
        let s = sinus(300.0, 0.3, 48_000, 48_000.0);
        for (l, r) in [(1.0, 0.0), (0.0, 1.0), (1.0, 1.0)] {
            let ein: Vec<f32> = s.iter().flat_map(|s| [s * l, s * r]).collect();
            let (mut m, mut aus) = (Mono::default(), Vec::new());
            ein.chunks(960).for_each(|t| m.mische(t, 2, &mut aus));
            assert!((rms(&aus[9600..]) - rms(&s)).abs() < 0.01);
        }
    }
    fn durch(ein: &[f32], w: Wunsch) -> (Vec<f32>, Vec<Mess>) {
        let mut m = Mikro::neu();
        let mut aus = Vec::new();
        let mess = ein.chunks_exact(FRAME).map(|t| { let mut t = t.to_vec(); let e = m.tu(&mut t, w); aus.extend(t); e }).collect();
        (aus, mess)
    }
    #[test]
    fn leise_und_laute_mikros_werden_gleich_laut() {
        let w = Wunsch { filter: Filter::Leicht, auto: true, mehr: 0.0 };
        for laut in [0.02, 0.1, 0.6] {
            let (aus, _) = durch(&sprache(laut, RATE * 12), w);
            let am_ende = db(rms(&aus[RATE * 9..]));
            assert!((am_ende - ZIEL).abs() < 5.0, "{laut}: {am_ende}");
            assert!(aus.iter().all(|s| s.abs() < 1.0));
        }
    }
    #[test]
    fn brummen_und_rauschen_gehen_weg_die_stimme_bleibt() {
        let mut z = 1u32;
        let mut rausch = |laut: f32| { z ^= z << 13; z ^= z >> 17; z ^= z << 5; (z as f32 / u32::MAX as f32 - 0.5) * 2.0 * laut };
        let n = RATE * 6;
        let stille: Vec<f32> = (0..n).map(|i| rausch(0.02) + 0.1 * (2.0 * PI * 30.0 * i as f32 / RATE as f32).sin()).collect();
        let w = |filter| Wunsch { filter, auto: false, mehr: 0.0 };
        let laut = |f| db(rms(&durch(&stille, w(f)).0[RATE * 3..]));
        let (aus, leicht, stark) = (laut(Filter::Aus), laut(Filter::Leicht), laut(Filter::Stark));
        println!("Rauschen aus {aus:.1} leicht {leicht:.1} stark {stark:.1}");
        assert!(leicht < aus - 12.0 && stark < leicht);
        let s = sprache(0.2, n);
        let (g, _) = durch(&s, w(Filter::Leicht));
        assert!((db(rms(&g[RATE * 2..])) - db(rms(&s[RATE * 2..]))).abs() < 3.0);
    }
    #[test]
    fn spitzen_bleiben_heil() {
        let mut b = Begrenzer::neu();
        let mut t = sinus(200.0, 3.0, 48_000, 48_000.0);
        t.chunks_mut(FRAME).for_each(|t| b.tu(t));
        assert!(t.iter().all(|s| s.abs() < 0.995));
        // Turned down, not cut off: hardly any overtones.
        assert!(anteil(&t[9600..], 600.0) < 0.02 * anteil(&t[9600..], 200.0));
    }
    #[test]
    fn das_erste_wort_kommt_ganz_an() {
        let mut tor = Tor::default();
        let still = Mess { pegel: -70.0, stimme: 0.0 };
        let wort = Mess { pegel: -20.0, stimme: 0.95 };
        let tippen = Mess { pegel: -15.0, stimme: 0.1 };
        let mut raus = Vec::new();
        for i in 0..100 {
            let m = if (30..40).contains(&i) { wort } else if i < 20 { tippen } else { still };
            if let (Some(t), true) = tor.tu(&[i as f32], spricht(m, -45.0), 20) { raus.push(t); }
        }
        assert_eq!(raus.first(), Some(&vec![28.0]), "the start of the word is there");
        assert!(raus.len() > 25 && raus.len() < 40, "{}", raus.len());
    }
    /// Sends a voice through Opus and a connection, and gives back what is heard.
    fn hoeren(s: &[f32], mut netz: impl FnMut(usize) -> Option<usize>) -> (Vec<f32>, usize) {
        let mut p = Packer::neu(true, 64_000).unwrap();
        let mut an: BTreeMap<usize, Vec<(i64, Vec<u8>)>> = BTreeMap::new();
        let mut groesse = 0;
        let zahl = s.len() / FRAME;
        for (i, t) in s.chunks_exact(FRAME).enumerate() {
            let o = p.packe(t).unwrap();
            groesse += o.len();
            if let Some(spaet) = netz(i) {
                an.entry(i + spaet).or_default().push((i as i64, o));
            }
        }
        an.entry(zahl + 2).or_default().push((zahl as i64, Vec::new()));
        let mut st = Stimme::neu().unwrap();
        let mut aus = Vec::new();
        for i in 0..zahl + 20 {
            for (nr, o) in an.remove(&i).unwrap_or_default() {
                st.dazu(nr, o);
            }
            let (mut l, mut r) = (vec![0.0; FRAME], vec![0.0; FRAME]);
            st.mische(&mut l, &mut r, [1.0, 1.0]);
            aus.extend(l);
        }
        assert!(st.still());
        (aus, groesse * 8 * 50 / zahl)
    }
    #[test]
    fn klar_ueber_opus() {
        let s = sprache(0.2, RATE * 4);
        let (aus, rate) = hoeren(&s, |_| Some(0));
        println!("{rate} bit/s");
        assert!(rate > 20_000 && rate < 90_000);
        // Best fit over the delay.
        let kern = &s[RATE..RATE * 2];
        let besser = (0..4000).map(|v| { let a = &aus[RATE + v..RATE * 2 + v]; let (mut p, mut q) = (0.0, 0.0); for (x, y) in kern.iter().zip(a) { p += x * y; q += y * y; } p / (rms(kern) * (q / kern.len() as f32).sqrt() * kern.len() as f32) }).fold(0f32, f32::max);
        println!("Ähnlichkeit {besser:.4}");
        assert!(besser > 0.97, "{besser}");
    }
    #[test]
    fn wackliges_netz() {
        let s = sprache(0.2, RATE * 6);
        let mut z = 7u32;
        let (aus, _) = hoeren(&s, |_| { z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223); let w = z >> 24; if w < 12 { None } else { Some((w % 3) as usize) } });
        let (a, b) = (db(rms(&aus[RATE..RATE * 5])), db(rms(&s[RATE..RATE * 5])));
        assert!((a - b).abs() < 2.0, "{a} {b}");
        let sprung = aus.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        let normal = s.windows(2).map(|w| (w[1] - w[0]).abs()).fold(0.0, f32::max);
        assert!(sprung < normal * 4.0, "clicks: {sprung} {normal}");
    }
    #[test]
    fn neu_angefangen_und_ohne_ende() {
        let mut p = Packer::neu(false, 40_000).unwrap();
        let o = p.packe(&sprache(0.2, FRAME)).unwrap();
        let mut st = Stimme::neu().unwrap();
        let hoer = |st: &mut Stimme, n: usize| (0..n).filter(|_| st.mische(&mut [0.0; FRAME], &mut [0.0; FRAME], [1.0; 2])).count();
        (1000..1010).for_each(|i| st.dazu(i, o.clone()));
        assert!(hoer(&mut st, 40) >= 10);
        assert!(st.still(), "gives up by itself");
        (0..5).for_each(|i| st.dazu(i, o.clone()));
        assert!(hoer(&mut st, 20) >= 5, "a sender who counts from 0 again is heard");
    }
    #[test]
    fn links_ist_links() {
        // Looking south: east is left.
        let [l, r] = raum([0.0; 3], 0.0, [10.0, 0.0, 0.0], 48.0);
        assert!(l > r * 2.0 && r > 0.0);
        // Looking north, it is right.
        let [l, r] = raum([0.0; 3], 180.0, [10.0, 0.0, 0.0], 48.0);
        assert!(r > l * 2.0);
        let [l, r] = raum([0.0; 3], 0.0, [0.0, 0.0, 10.0], 48.0);
        assert!((l - r).abs() < 1e-3 && l > 0.7);
        assert_eq!(raum([0.0; 3], 0.0, [0.0, 0.0, 50.0], 48.0), [0.0; 2]);
    }
}
