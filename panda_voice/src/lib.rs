//! Panda Voice: talk to the people near you, and to your group wherever they are. Works with servers
//! that run Simple Voice Chat, and between players with this mod where the server has none.
//!
//! [`ton`] is the sound itself, [`geraete`] microphone and speakers, [`protokoll`] what Simple Voice
//! Chat servers speak, [`funk`] the connections, [`stube`] who is there and how loud, [`seite`] the
//! screen.
pub mod funk;
pub mod geraete;
pub mod json;
pub mod protokoll;
pub mod seite;
pub mod sprache;
pub mod stube;
pub mod ton;
pub mod wache;

use funk::sperre;
use mod_api::{
    ClientChatReceivedEvent, ClientHost, ClientPacketEvent, ClientTickPreEvent, ConfigPath, Flow, Hooks, Identifier, KeyRegistration, LoopContext, PlayerNameFormatEvent, Registrar, RegistrationContext,
    RenderGuiPostEvent, RenderNameTagEvent, ScreenAction, ScreenActionPreEvent, ScreenCharTypedPreEvent, ScreenKeyPressedPreEvent, ScreenMouseButtonPressedPreEvent,
    ScreenMouseButtonReleasedPreEvent, ScreenMouseDraggedPreEvent, ScreenMouseScrolledPreEvent, ScreenRenderPostEvent, ServerboundPlayPacket, SoundPlay, Text, text::TextContent,
};
use std::sync::atomic::{AtomicBool, Ordering::Relaxed};
use std::sync::{LazyLock, Mutex};
use std::time::Instant;
use stube::stube;

const ID: &str = "panda_voice";
static SEITE: LazyLock<Mutex<seite::Seite>> = LazyLock::new(Default::default);
thread_local!(
    /// The next name asked for is one over a player's head, not one in the chat.
    static SCHILD: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
);
static GELESEN: AtomicBool = AtomicBool::new(false);
const DATEI: &str = "settings.txt";

/// Simple Voice Chat's keys, but N.
const TASTEN: [(&str, &str); 5] =
    [("menu", "key.keyboard.v"), ("talk", "key.keyboard.caps.lock"), ("whisper", "key.keyboard.unknown"), ("mute", "key.keyboard.m"), ("deafen", "key.keyboard.j")];

fn unsere(host: &dyn ClientHost) -> bool {
    host.mod_screen() == Some(ID)
}
fn klick(host: &dyn ClientHost) {
    let _ = host.play_local_sound(&SoundPlay::ui("minecraft:ui.button.click").with_volume(0.25).with_pitch(1.0), 0);
}

#[derive(Default)]
pub struct PandaVoice;

#[mod_api::horizon_mod]
impl Hooks for PandaVoice {
    fn register(&self, registrar: &mut dyn Registrar, _: &RegistrationContext) {
        for (id, taste) in TASTEN {
            let mut k = KeyRegistration::new(id, taste);
            k.label = format!("{ID}.key.{id}");
            registrar.register_key_mapping(k);
        }
    }
    fn client_tick_pre(&self, host: &mut dyn ClientHost, _: &mut ClientTickPreEvent) {
        wache::tick(host.playing(), unsere(host));
        let _uhr = wache::Uhr::an();
        sprache::frage(host);
        // Always the page before the rest, as everywhere.
        let auf = unsere(host);
        if host.consume_click(ID, "menu") && !auf && host.mod_screen_open(ID) {
            sperre(&SEITE).oeffne();
        }
        if auf && std::mem::take(&mut sperre(&SEITE).zu) {
            host.mod_screen_close(ID);
        }
        let zieht = sperre(&SEITE).zieht();
        let mut s = stube();
        if let Ok(p) = ConfigPath::new(DATEI) {
            if !GELESEN.swap(true, Relaxed) {
                if let Ok(b) = host.data_files().read(&p) {
                    s.lies(&String::from_utf8_lossy(&b));
                }
            } else if s.geaendert && !zieht && !auf {
                s.geaendert = false;
                stube::sichere(s.schreibe());
            }
        }
        while host.consume_click(ID, "mute") {
            s.regeln.stumm = !s.regeln.stumm;
        }
        while host.consume_click(ID, "deafen") {
            s.taub = !s.taub;
        }
        let spielt = host.playing();
        s.mund.auf.store(spielt && host.is_down(ID, "talk"), Relaxed);
        s.mund.fluestern.store(spielt && host.is_down(ID, "whisper"), Relaxed);
        s.seite_offen = auf;
        let server = host.client_session().client_server().filter(|s| !s.integrated_local).and_then(|s| s.address);
        s.tick(server.filter(|_| host.local_player().is_some()), Instant::now());
        // A few at a time, well below what servers allow.
        let n = s.post.len().min(4);
        let post: Vec<_> = s.post.drain(..n).collect();
        drop(s);
        let Ok(id) = Identifier::parse("minecraft:custom_payload") else { return };
        for (kanal, b) in post {
            let _ = host.send_packet(ServerboundPlayPacket::new(id.clone(), protokoll::botschaft(kanal, &b)));
        }
    }
    fn client_packet(&self, _: &mut dyn ClientHost, event: &mut ClientPacketEvent<'_>) {
        if let Some(p) = event.packet.custom_payload.as_ref()
        {
            if let Some(kanal) = p.channel.strip_prefix("voicechat:") {
                stube().botschaft(kanal, &p.data);
            } else if &*p.channel == "minecraft:register" {
                stube().kanaele(&p.data);
            }
        }
    }
    /// The server's "wrong version" when the first protocol tried wasn't its own; the other follows.
    fn client_chat_received(&self, _: &mut dyn ClientHost, event: &mut ClientChatReceivedEvent<'_>) -> Flow {
        let unsere = matches!(&event.message.content, TextContent::Translatable { key, .. } if key == "message.voicechat.incompatible_version");
        if event.system && unsere { Flow::Cancel } else { Flow::Continue }
    }
    fn render_name_tag(&self, _: &dyn ClientHost, event: &mut RenderNameTagEvent<'_>) {
        SCHILD.set(event.visible && event.kind == "minecraft:player");
    }
    fn player_name_format(&self, _: &dyn LoopContext, event: &mut PlayerNameFormatEvent<'_>) {
        if SCHILD.take()
            && let TextContent::Literal(name) = &event.username.content
            && let Some(z) = stube().zeichen(name)
        {
            let mut t = Text::literal(z.to_string());
            t.style.font = Some("panda_voice:signs".into());
            t.style.color = Some("white".into());
            event.displayname.children.push(Text::literal(" "));
            event.displayname.children.push(t);
        }
    }
    fn render_gui_post(&self, _: &dyn ClientHost, event: &mut RenderGuiPostEvent<'_>) {
        SCHILD.set(false);
        let _uhr = wache::Uhr::an();
        seite::anzeige(&mut *event.draw, &stube());
    }

    fn screen_render_post(&self, host: &dyn ClientHost, event: &mut ScreenRenderPostEvent<'_>) {
        if unsere(host) {
            let _uhr = wache::Uhr::an();
            let maus = event.screen.mouse;
            sperre(&SEITE).zeichne(&mut *event.draw, &stube(), maus);
        }
    }
    fn screen_mouse_button_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseButtonPressedPreEvent<'_>) -> Flow {
        if !unsere(host) {
            return Flow::Continue;
        }
        let _uhr = wache::Uhr::an();
        if event.button == 0 && sperre(&SEITE).klick(&mut stube(), event.screen.mouse) {
            klick(host);
        }
        Flow::Cancel
    }
    fn screen_mouse_dragged_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseDraggedPreEvent<'_>) -> Flow {
        if unsere(host) && sperre(&SEITE).schiebe(&mut stube(), event.screen.mouse) { Flow::Cancel } else { Flow::Continue }
    }
    fn screen_mouse_button_released_pre(&self, host: &dyn ClientHost, _: &mut ScreenMouseButtonReleasedPreEvent<'_>) -> Flow {
        if unsere(host) && sperre(&SEITE).los() { Flow::Cancel } else { Flow::Continue }
    }
    fn screen_mouse_scrolled_pre(&self, host: &dyn ClientHost, event: &mut ScreenMouseScrolledPreEvent<'_>) -> Flow {
        if !unsere(host) {
            return Flow::Continue;
        }
        if event.scroll[1] != 0.0 {
            sperre(&SEITE).rolle(&stube(), if event.scroll[1] > 0.0 { -1 } else { 1 });
        }
        Flow::Cancel
    }
    /// Controller and Tab: the marked button.
    fn screen_action_pre(&self, host: &dyn ClientHost, event: &mut ScreenActionPreEvent<'_>) -> Flow {
        if unsere(host)
            && matches!(event.input.action, ScreenAction::Activate)
            && let Some([x, y, w, h]) = event.input.focused
        {
            let mut p = sperre(&SEITE);
            p.klick(&mut stube(), [x + w / 2.0, y + h / 2.0]);
            p.los();
            klick(host);
            return Flow::Cancel;
        }
        Flow::Continue
    }
    fn screen_key_pressed_pre(&self, host: &dyn ClientHost, event: &mut ScreenKeyPressedPreEvent<'_>) -> Flow {
        if !unsere(host) {
            return Flow::Continue;
        }
        let mut p = sperre(&SEITE);
        if p.taste(&mut stube(), event.key) {
            return Flow::Cancel;
        }
        // The key that opened the page closes it again.
        if !event.repeat && host.key_mapping_matches(ID, "menu", event.key, event.modifiers) {
            p.zu = true;
            return Flow::Cancel;
        }
        Flow::Continue
    }
    fn screen_char_typed_pre(&self, host: &dyn ClientHost, event: &mut ScreenCharTypedPreEvent<'_>) -> Flow {
        if !unsere(host) {
            return Flow::Continue;
        }
        sperre(&SEITE).zeichen(event.c);
        Flow::Cancel
    }
}
