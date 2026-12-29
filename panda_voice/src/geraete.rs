//! Microphone and speakers, opened only while they are needed.
use crate::funk::{Auftrag, Ohr, Paket, Zahl, sperre};
use crate::protokoll::Woher;
use crate::ton::{self, FRAME, Mikro, Mono, Packer, RATE, Tor, Umrechner, Wunsch};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{FromSample, SampleFormat, SizedSample, Stream, StreamConfig};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::mpsc::{Receiver, RecvTimeoutError, Sender, channel};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

/// What the microphone is to do; written by the game, read for every frame.
#[derive(Clone, Debug)]
pub struct Regeln {
    pub wunsch: Wunsch,
    /// Send while a key is held, not whenever someone speaks.
    pub taste: bool,
    pub schwelle: f32,
    pub stumm: bool,
    /// Loudness of all others.
    pub laut: f32,
    /// Hear yourself instead of sending.
    pub test: bool,
    pub musik: bool,
    pub ein: Option<String>,
    pub aus: Option<String>,
}
pub struct Mund {
    pub regeln: Mutex<Regeln>,
    /// The key is held.
    pub auf: AtomicBool,
    pub fluestern: AtomicBool,
    pub sendet: AtomicBool,
    pub pegel: Zahl,
    pub ziel: Mutex<Option<Sender<Auftrag>>>,
    pub fehler: Mutex<Option<&'static str>>,
}
/// The channel on which the own voice is heard in the test; the relay counts from 1.
pub const ICH: u128 = 0;

pub struct Geraete {
    ende: Arc<AtomicBool>,
}
impl Geraete {
    pub fn an(mund: Arc<Mund>, ohr: Arc<Ohr>) -> Self {
        let ende = Arc::new(AtomicBool::new(false));
        let (tx, rx) = channel();
        let (e, m) = (ende.clone(), mund.clone());
        let o = ohr.clone();
        let _ = std::thread::Builder::new().name("panda-voice-devices".into()).spawn(move || halte(&m, &o, &tx, &e));
        let e = ende.clone();
        let _ = std::thread::Builder::new().name("panda-voice-mic".into()).spawn(move || sprich(&mund, &ohr, &rx, &e));
        Self { ende }
    }
}
impl Drop for Geraete {
    fn drop(&mut self) {
        self.ende.store(true, Relaxed);
    }
}

/// The names of all microphones and all speakers. Slow on some systems; not for the game's thread.
pub fn namen() -> [Vec<String>; 2] {
    let h = cpal::default_host();
    let ein = h.input_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    let aus = h.output_devices().map(|d| d.filter_map(|d| d.name().ok()).collect()).unwrap_or_default();
    [ein, aus]
}

/// Keeps both streams open, and opens them again when another device is chosen or one is lost.
fn halte(mund: &Arc<Mund>, ohr: &Arc<Ohr>, tx: &Sender<(u32, Vec<f32>)>, ende: &AtomicBool) {
    while !ende.load(Relaxed) {
        let wahl = { let r = sperre(&mund.regeln); (r.ein.clone(), r.aus.clone()) };
        let (kaputt, start) = (Arc::new(AtomicBool::new(false)), Instant::now());
        let ein = mikro(wahl.0.as_deref(), tx.clone(), kaputt.clone());
        let aus = lautsprecher(wahl.1.as_deref(), ohr.clone(), mund.clone(), kaputt.clone());
        *sperre(&mund.fehler) = match (&ein, &aus) {
            (None, _) => Some("mic"),
            (_, None) => Some("speaker"),
            _ => None,
        };
        crate::wache::schreibe(&format!("devices opened in {} ms (mic {}, speakers {})", start.elapsed().as_millis(), ein.is_some(), aus.is_some()));
        let (seit, ganz) = (Instant::now(), ein.is_some() && aus.is_some());
        while !ende.load(Relaxed) && !kaputt.load(Relaxed) && (ganz || seit.elapsed() < Duration::from_secs(4)) {
            std::thread::sleep(Duration::from_millis(80));
            let r = sperre(&mund.regeln);
            if (&r.ein, &r.aus) != (&wahl.0, &wahl.1) {
                break;
            }
        }
        let start = Instant::now();
        drop((ein, aus));
        crate::wache::schreibe(&format!("devices closed in {} ms, lost: {}", start.elapsed().as_millis(), kaputt.load(Relaxed)));
        if kaputt.load(Relaxed) {
            std::thread::sleep(Duration::from_millis(500));
        }
    }
}
fn mikro(name: Option<&str>, tx: Sender<(u32, Vec<f32>)>, kaputt: Arc<AtomicBool>) -> Option<Stream> {
    let h = cpal::default_host();
    let g = name.and_then(|n| h.input_devices().ok()?.find(|d| d.name().is_ok_and(|m| m == n))).or_else(|| h.default_input_device())?;
    let c = g.default_input_config().ok()?;
    let (f, c) = (c.sample_format(), StreamConfig::from(c));
    let s = match f {
        SampleFormat::F32 => ein::<f32>(&g, &c, tx, kaputt),
        SampleFormat::I16 => ein::<i16>(&g, &c, tx, kaputt),
        SampleFormat::I32 => ein::<i32>(&g, &c, tx, kaputt),
        SampleFormat::U16 => ein::<u16>(&g, &c, tx, kaputt),
        SampleFormat::I24 => ein::<cpal::I24>(&g, &c, tx, kaputt),
        _ => None,
    }?;
    s.play().ok()?;
    Some(s)
}
fn ein<T: SizedSample>(g: &cpal::Device, c: &StreamConfig, tx: Sender<(u32, Vec<f32>)>, kaputt: Arc<AtomicBool>) -> Option<Stream>
where
    f32: FromSample<T>,
{
    let (rate, kanaele, mut mono) = (c.sample_rate.0, c.channels.into(), Mono::default());
    g.build_input_stream(
        c,
        move |d: &[T], _| {
            let roh: Vec<f32> = d.iter().map(|s| s.to_sample()).collect();
            let mut m = Vec::with_capacity(roh.len());
            mono.mische(&roh, kanaele, &mut m);
            let _ = tx.send((rate, m));
        },
        move |_| kaputt.store(true, Relaxed),
        None,
    )
    .ok()
}
fn lautsprecher(name: Option<&str>, ohr: Arc<Ohr>, mund: Arc<Mund>, kaputt: Arc<AtomicBool>) -> Option<Stream> {
    let h = cpal::default_host();
    let g = name.and_then(|n| h.output_devices().ok()?.find(|d| d.name().is_ok_and(|m| m == n))).or_else(|| h.default_output_device())?;
    let c = g.default_output_config().ok()?;
    let (f, c) = (c.sample_format(), StreamConfig::from(c));
    let s = match f {
        SampleFormat::F32 => aus::<f32>(&g, &c, ohr, mund, kaputt),
        SampleFormat::I16 => aus::<i16>(&g, &c, ohr, mund, kaputt),
        SampleFormat::I32 => aus::<i32>(&g, &c, ohr, mund, kaputt),
        SampleFormat::U16 => aus::<u16>(&g, &c, ohr, mund, kaputt),
        SampleFormat::I24 => aus::<cpal::I24>(&g, &c, ohr, mund, kaputt),
        _ => None,
    }?;
    s.play().ok()?;
    Some(s)
}
fn aus<T: SizedSample + FromSample<f32>>(g: &cpal::Device, c: &StreamConfig, ohr: Arc<Ohr>, mund: Arc<Mund>, kaputt: Arc<AtomicBool>) -> Option<Stream> {
    let kanaele = usize::from(c.channels).max(1);
    let mut u = [Umrechner::neu(RATE as u32, c.sample_rate.0), Umrechner::neu(RATE as u32, c.sample_rate.0)];
    let mut fertig: [Vec<f32>; 2] = Default::default();
    g.build_output_stream(
        c,
        move |d: &mut [T], _| {
            let n = d.len() / kanaele;
            while fertig[0].len() < n {
                let laut = sperre(&mund.regeln).laut;
                let [l, r] = mische(&ohr, laut);
                u[0].rechne(&l, &mut fertig[0]);
                u[1].rechne(&r, &mut fertig[1]);
            }
            for (i, b) in d.chunks_exact_mut(kanaele).enumerate() {
                let (l, r) = (fertig[0][i], fertig[1][i]);
                for (k, s) in b.iter_mut().enumerate() {
                    // Front left and right; the other speakers stay silent.
                    *s = T::from_sample(match k { _ if kanaele == 1 => (l + r) / 2.0, 0 => l, 1 => r, _ => 0.0 });
                }
            }
            fertig.iter_mut().for_each(|f| drop(f.drain(..n)));
        },
        move |_| kaputt.store(true, Relaxed),
        None,
    )
    .ok()
}
/// 20 ms of everyone.
pub fn mische(ohr: &Ohr, laut: f32) -> [Vec<f32>; 2] {
    let (mut l, mut r) = (vec![0f32; FRAME], vec![0f32; FRAME]);
    for s in sperre(&ohr.sprecher).values_mut() {
        s.stimme.mische(&mut l, &mut r, s.laut);
    }
    l.iter_mut().chain(r.iter_mut()).for_each(|s| *s = ton::weich(*s * laut));
    [l, r]
}

/// Works the microphone up and sends it.
fn sprich(mund: &Mund, ohr: &Ohr, rx: &Receiver<(u32, Vec<f32>)>, ende: &AtomicBool) {
    let mut rate = 0;
    let mut u = Umrechner::neu(48_000, 48_000);
    let mut wartet: Vec<f32> = Vec::new();
    let mut m = Sprechweg::neu();
    while !ende.load(Relaxed) {
        match rx.recv_timeout(Duration::from_millis(100)) {
            Ok((r, t)) => {
                if r != rate {
                    rate = r;
                    u = Umrechner::neu(r, RATE as u32);
                }
                u.rechne(&t, &mut wartet);
            }
            // Nothing from the device: if it was sending, that is over.
            Err(RecvTimeoutError::Timeout) => {
                m.schluss(mund, ohr);
                continue;
            }
            Err(RecvTimeoutError::Disconnected) => break,
        }
        // Far behind, after the computer slept or stuttered: the newest counts.
        if wartet.len() > RATE / 2 {
            wartet.drain(..wartet.len() - 2 * FRAME);
        }
        while wartet.len() >= FRAME {
            let mut t: Vec<f32> = wartet.drain(..FRAME).collect();
            m.frame(mund, ohr, &mut t);
        }
    }
    m.schluss(mund, ohr);
    mund.sendet.store(false, Relaxed);
}
/// The way of one frame from the microphone to the line.
pub struct Sprechweg {
    mikro: Mikro,
    tor: Tor,
    packer: Option<Packer>,
    nr: i64,
}
impl Sprechweg {
    pub fn neu() -> Self {
        Self { mikro: Mikro::neu(), tor: Tor::default(), packer: None, nr: 0 }
    }
    fn gib(&mut self, mund: &Mund, ohr: &Ohr, opus: Vec<u8>, test: bool) {
        let nr = self.nr;
        self.nr += 1;
        if test {
            ohr.hoere(ICH, 0, Woher::Gruppe, nr, opus);
        } else if let Some(z) = &*sperre(&mund.ziel) {
            let _ = z.send(Auftrag::Ton(Paket { opus, nr, fluestern: mund.fluestern.load(Relaxed) }));
        }
    }
    fn schluss(&mut self, mund: &Mund, ohr: &Ohr) {
        if self.packer.take().is_some() {
            // Both may have heard the beginning, if the test was switched meanwhile.
            ohr.hoere(ICH, 0, Woher::Gruppe, self.nr, Vec::new());
            self.gib(mund, ohr, Vec::new(), false);
            mund.sendet.store(false, Relaxed);
        }
    }
    pub fn frame(&mut self, mund: &Mund, ohr: &Ohr, t: &mut [f32]) {
        let r = sperre(&mund.regeln).clone();
        let mess = self.mikro.tu(t, r.wunsch);
        mund.pegel.setze(mess.pegel);
        let taste = mund.auf.load(Relaxed) || mund.fluestern.load(Relaxed);
        let (auf, nach) = if r.taste { (taste || r.test, 6) } else { (ton::spricht(mess, r.schwelle) || mund.fluestern.load(Relaxed), 20) };
        let (frame, offen) = self.tor.tu(t, auf, nach);
        let Some(mut frame) = frame else { return };
        let bereit = r.test || sperre(&mund.ziel).is_some();
        if offen && !(r.stumm && !r.test) && bereit {
            if self.packer.is_none() {
                self.packer = Packer::neu(r.musik, 64_000);
                ton::blende(&mut frame, true);
            }
            mund.sendet.store(!r.test, Relaxed);
            if let Some(o) = self.packer.as_mut().and_then(|p| p.packe(&frame)) {
                self.gib(mund, ohr, o, r.test);
            }
        } else if self.packer.is_some() {
            // One more, faded out, then the sign that it is over.
            if !(r.stumm && !r.test) {
                ton::blende(&mut frame, false);
                if let Some(o) = self.packer.as_mut().and_then(|p| p.packe(&frame)) {
                    self.gib(mund, ohr, o, r.test);
                }
            }
            self.schluss(mund, ohr);
        }
    }
}
