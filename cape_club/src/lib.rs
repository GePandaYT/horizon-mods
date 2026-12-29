//! Cape Club: any picture, photo or GIF as a cape, and everyone with this mod sees it, on every
//! server and without a server for it. Opened with U, or from the pause menu.
//!
//! [`bild`] makes a cape of a file, [`foto`] and [`versteck`] fit it into the unused corners of
//! the player's skin, [`klub`] finds it again on others, [`liste`] is the public list of capes,
//! [`netz`] draws photos finer than the game draws capes, and [`seite`] is the screen.
pub mod bild;
pub mod datei;
pub mod foto;
pub mod gif;
pub mod json;
pub mod klub;
pub mod liste;
pub mod male;
pub mod netz;
pub mod seite;
pub mod sprache;
pub mod versteck;

use mod_api::{
    ClientHost, ClientTickPreEvent, Flow, Hooks, KeyRegistration, Registrar, RegistrationContext, ScreenActionPreEvent, ScreenAction,
    ScreenFilesDroppedEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenMouseScrolledPreEvent, ScreenRenderPostEvent, ScreenWidget, ScreenWidgetClickEvent, ScreenWidgetsEvent, SettingChangedEvent,
    SettingSpec, SoundPlay, Text,
};
use std::sync::atomic::{AtomicBool, AtomicU8, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex, MutexGuard, PoisonError};
use std::time::Instant;

const ID: &str = "cape_club";
static SEITE: LazyLock<Mutex<seite::Seite>> = LazyLock::new(Default::default);
fn seite() -> MutexGuard<'static, seite::Seite> {
    SEITE.lock().unwrap_or_else(PoisonError::into_inner)
}
static OFFEN: AtomicBool = AtomicBool::new(false);
/// Ticks left to try and open the screen from the pause menu.
static OEFFNE: AtomicU8 = AtomicU8::new(0);
static GELESEN: AtomicBool = AtomicBool::new(false);

/// For the hook in the game: who gets which cape, and the pictures to have ready, `platz` at most.
#[allow(clippy::type_complexity)]
pub fn bild(
    ich: u128,
    alle: &[klub::Spieler],
    konto: Option<klub::Konto>,
    pixel: &dyn Fn(&str) -> Option<Vec<u8>>,
    platz: usize,
) -> (Vec<(u128, String)>, Vec<(klub::Ablage, bool)>) {
    // Always the page before the club, as everywhere.
    let offen = OFFEN.load(Relaxed).then(seite);
    let mut k = klub::klub();
    k.konto = konto;
    let wer = k.verteile(ich, alle, pixel);
    // The open page first, then the own cape, then the others.
    let mut noetig = offen.map_or(Vec::new(), |s| s.sichtbar(&k));
    let (eigen, andere): (Vec<_>, Vec<_>) = wer.iter().partition(|w| w.0 == ich);
    noetig.extend(eigen.into_iter().chain(andere).map(|w| (w.1.clone(), klub::Wunsch::Ganz)));
    let ablagen = k.ablagen(&noetig, platz);
    (wer, ablagen)
}

#[derive(Default)]
pub struct CapeClub;

fn klick(host: &dyn ClientHost) {
    let _ = host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click").with_volume(0.25).with_pitch(1.0), 0);
}
fn unsere(host: &dyn ClientHost) -> bool {
    host.mod_screen() == Some(ID)
}

#[mod_api::horizon_mod]
impl Hooks for CapeClub {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        for s in [
            SettingSpec::toggle("online", "cape_club.setting.online", true),
            SettingSpec::text("server", "cape_club.setting.server", "", 100),
        ] {
            if let Err(e) = registrar.register_setting(s) {
                eprintln!("Cape Club: setting not registered: {e}");
            }
        }
        let mut taste = KeyRegistration::new("open", "key.keyboard.u");
        taste.label = "cape_club.key.open".into();
        registrar.register_key_mapping(taste);
    }
    fn setting_changed(&self, _: &mut dyn ClientHost, _: &mut SettingChangedEvent<'_>) {
        GELESEN.store(false, Relaxed);
    }

    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        sprache::frage(host);
        if !GELESEN.swap(true, Relaxed) {
            let server = host.setting_text("server").unwrap_or_default();
            let mut k = klub::klub();
            k.andere = host.setting_bool("online").unwrap_or(true);
            k.liste.stelle_ein(&server);
        }
        let versuche = OEFFNE.load(Relaxed);
        if versuche > 0 {
            if versuche == 3 {
                host.close_screen();
            }
            OEFFNE.store(if host.mod_screen_open(ID) { 0 } else { versuche - 1 }, Relaxed);
        } else if host.consume_click(ID, "open") {
            host.mod_screen_open(ID);
        }
        let auf = unsere(host);
        if auf && !OFFEN.swap(auf, Relaxed) {
            seite().oeffne(&mut klub::klub());
        }
        OFFEN.store(auf, Relaxed);
        if auf && std::mem::take(&mut seite().zu) {
            host.mod_screen_close(ID);
        }
    }

    fn screen_widgets(&self, _: &dyn ClientHost, event: &mut ScreenWidgetsEvent<'_>) {
        if event.screen.id.starts_with("pause") {
            event.widgets.push(ScreenWidget::button("open", Text::literal("Cape Club"), [6.0, 6.0, 80.0, 20.0]));
        }
    }
    fn screen_widget_click(&self, _: &dyn ClientHost, event: &mut ScreenWidgetClickEvent<'_>) -> Option<bool> {
        (event.id == "open").then(|| {
            OEFFNE.store(3, Relaxed);
            true
        })
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if unsere(host) {
            let maus = event.screen.mouse;
            seite().zeichne(&mut *event.draw, &mut klub::klub(), maus, Instant::now());
        }
    }
    fn screen_mouse_button_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
        if !unsere(host) {
            return Flow::Continue;
        }
        if event.button == 0 {
            // Always the page before the club, as everywhere.
            let mut s = seite();
            if s.klick(&mut klub::klub(), event.screen.mouse) {
                klick(host);
            }
            if std::mem::take(&mut s.will_link) {
                klub::klub().verbinde_discord(&host.clipboard_text().unwrap_or_default());
            }
        }
        Flow::Cancel
    }
    fn screen_mouse_scrolled_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
        if !unsere(host) {
            return Flow::Continue;
        }
        if event.scroll[1] != 0.0 {
            seite().blaettere(&mut klub::klub(), if event.scroll[1] > 0.0 { -1 } else { 1 });
        }
        Flow::Cancel
    }
    /// Controller and Tab: the marked button.
    fn screen_action_pre(&self, host: &dyn ClientHost, event: &mut ScreenActionPreEvent<'_>) -> Flow {
        if unsere(host)
            && matches!(event.input.action, ScreenAction::Activate)
            && let Some([x, y, w, h]) = event.input.focused
        {
            seite().klick(&mut klub::klub(), [x + w / 2.0, y + h / 2.0]);
            klick(host);
            return Flow::Cancel;
        }
        Flow::Continue
    }
    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
        if !unsere(host) {
            return Flow::Continue;
        }
        // The key that opened the page closes it again.
        if !event.repeat && host.key_mapping_matches(ID, "open", event.key, event.modifiers) {
            seite().zu = true;
            return Flow::Cancel;
        }
        let mut s = seite();
        let gebraucht = match event.key {
            "key.keyboard.escape" => s.zurueck(),
            "key.keyboard.left" | "key.keyboard.page_up" => s.blaettere(&mut klub::klub(), -1),
            "key.keyboard.right" | "key.keyboard.page_down" => s.blaettere(&mut klub::klub(), 1),
            _ => false,
        };
        if gebraucht { Flow::Cancel } else { Flow::Continue }
    }
    fn screen_files_dropped(&self, host: &dyn ClientHost, event: &mut ScreenFilesDroppedEvent<'_>) {
        if unsere(host)
            && let Some(p) = event.paths.first()
        {
            seite().abgelegt(&mut klub::klub(), p.to_path_buf());
        }
    }
}
