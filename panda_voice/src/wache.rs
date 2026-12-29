//! Watches whether the game stands still, and whether this mod is why. Notes it in
//! `logs/panda-voice.txt`, times only.
use std::io::Write;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering::Relaxed};
use std::time::{Duration, Instant};

const DATEI: &str = "logs/panda-voice.txt";
static ZEILEN: AtomicU32 = AtomicU32::new(0);
/// Microseconds this mod took on the game's thread since the last tick.
static UNSER: AtomicU64 = AtomicU64::new(0);
static ZULETZT: Mutex<Option<Instant>> = Mutex::new(None);

/// One line, up to 300 in a session.
pub fn schreibe(t: &str) {
    let n = ZEILEN.fetch_add(1, Relaxed);
    if n >= 300 || cfg!(test) {
        return;
    }
    let zeit = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_secs());
    let mut o = std::fs::OpenOptions::new();
    let o = if n == 0 { o.write(true).truncate(true) } else { o.append(true) };
    if let Ok(mut f) = o.create(true).open(DATEI) {
        let _ = writeln!(f, "{zeit} {t}");
    }
}
/// Counts the time until it is dropped.
pub struct Uhr(Instant);
impl Uhr {
    pub fn an() -> Self {
        Self(Instant::now())
    }
}
impl Drop for Uhr {
    fn drop(&mut self) {
        UNSER.fetch_add(self.0.elapsed().as_micros() as u64, Relaxed);
    }
}
/// Once a tick, twenty times a second when all is well.
pub fn tick(spielt: bool, menue: bool) {
    let unser = UNSER.swap(0, Relaxed);
    let mut z = crate::funk::sperre(&ZULETZT);
    let vorher = z.replace(Instant::now()).map_or(Duration::ZERO, |z| z.elapsed());
    drop(z);
    if spielt && vorher > Duration::from_millis(150) {
        let (v, u) = (vorher.as_millis(), unser / 1000);
        // Writing to the disk is not the game's business.
        let _ = std::thread::Builder::new().spawn(move || schreibe(&format!("game stood still for {v} ms; this mod took {u} ms of it{}", if menue { " (voice menu open)" } else { "" })));
    }
}
