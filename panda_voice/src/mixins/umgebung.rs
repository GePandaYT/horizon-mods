fn umgebung(fertig: (), game: &mut Game<'_>) -> () {
    use ::mod_panda_voice::{funk, stube};
    let _uhr = ::mod_panda_voice::wache::Uhr::an();
    if funk::AUSWEIS.get().is_none() {
        use funk::{Draht, Nachricht};
        struct Spieldraht(tungstenite::WebSocket<tungstenite::stream::MaybeTlsStream<::std::net::TcpStream>>);
        fn waehle(url: &str) -> ::core::result::Result<Box<dyn Draht>, String> {
            use tungstenite::{Error, HandshakeError, stream::MaybeTlsStream};
            use ::std::net::ToSocketAddrs as _;
            let weg = || String::from("offline");
            // Without encryption only to this machine.
            let (host, port) = match url.strip_prefix("wss://") {
                Some(r) => (r.split('/').next().unwrap_or(r).to_owned(), 443),
                None => {
                    let a = url.strip_prefix("ws://127.0.0.1:").and_then(|r| r.split('/').next()?.parse::<u16>().ok()).ok_or_else(weg)?;
                    (String::from("127.0.0.1"), a)
                }
            };
            let zeit = ::std::time::Duration::from_secs(8);
            let tcp = (&*host, port).to_socket_addrs().map_err(|_| weg())?.find_map(|z| ::std::net::TcpStream::connect_timeout(&z, zeit).ok()).ok_or_else(weg)?;
            let _ = (tcp.set_nodelay(true), tcp.set_read_timeout(Some(zeit)), tcp.set_write_timeout(Some(zeit)));
            let griff = tcp.try_clone().map_err(|_| weg())?;
            let c = tungstenite::protocol::WebSocketConfig::default().max_message_size(Some(256 << 10)).max_frame_size(Some(256 << 10));
            let r = tungstenite::client_tls_with_config(url, tcp, Some(c), None);
            let (ws, _) = r.map_err(|e| match e {
                HandshakeError::Failure(Error::Http(r)) if r.status().as_u16() == 503 => String::from("full"),
                HandshakeError::Failure(Error::Http(r)) if r.status().as_u16() == 429 => String::from("quota"),
                _ => weg(),
            })?;
            // From here on nothing waits: sound comes and goes on the same line.
            griff.set_nonblocking(true).map_err(|_| weg())?;
            Ok(Box::new(Spieldraht(ws)))
        }
        impl Spieldraht {
            fn gut(r: ::core::result::Result<(), tungstenite::Error>) -> ::core::result::Result<(), String> {
                match r {
                    Err(tungstenite::Error::Io(e)) if e.kind() == ::std::io::ErrorKind::WouldBlock => Ok(()),
                    r => r.map_err(|_| String::from("offline")),
                }
            }
        }
        impl Draht for Spieldraht {
            fn lies(&mut self) -> ::core::result::Result<Option<Nachricht>, String> {
                use tungstenite::{Error, Message};
                loop {
                    return match self.0.read() {
                        Ok(m) if m.is_text() => Ok(m.to_text().ok().map(|t| Nachricht::Wort(t.to_owned()))),
                        Ok(Message::Binary(b)) => Ok(Some(Nachricht::Bytes(b.to_vec()))),
                        Ok(Message::Close(c)) => Ok(Some(Nachricht::Zu(c.map_or_else(|| String::from("offline"), |c| c.reason.to_string())))),
                        Ok(_) => continue,
                        Err(Error::Io(e)) if e.kind() == ::std::io::ErrorKind::WouldBlock => Ok(None),
                        Err(_) => Err(String::from("offline")),
                    };
                }
            }
            fn sende(&mut self, n: Nachricht) -> ::core::result::Result<(), String> {
                use tungstenite::Message;
                Self::gut(self.0.send(match n {
                    Nachricht::Wort(t) => Message::text(t),
                    Nachricht::Bytes(b) => Message::binary(b),
                    Nachricht::Zu(_) => Message::Close(None),
                }))
            }
            fn schieb(&mut self) -> ::core::result::Result<(), String> {
                Self::gut(self.0.flush())
            }
        }
        let _ = funk::WAEHLE.set(waehle);
        // The profile and the chat key, both signed by Mojang, and one sentence signed with that key.
        // The account's token goes to Mojang alone.
        let _ = funk::AUSWEIS.set(|s, nachricht| {
            use ::mod_panda_voice::json::{Json, base64};
            use ::mod_panda_voice::sprache::t;
            use ::std::io::Read as _;
            let konto = s.downcast_ref::<horizon_client::auth::AuthSession>().ok_or_else(|| String::from("account"))?;
            let nicht = || t("Mojang bestätigt dein Konto gerade nicht.", "Mojang doesn't confirm your account right now.").to_owned();
            let da = horizon_client::auth::chat_keys_for(konto.uuid).filter(|k| !k.public.has_expired(horizon_client::auth::now_millis() + 60_000));
            let k = match da {
                Some(k) => k,
                None => ::std::sync::Arc::new(horizon_client::auth::fetch_chat_keys(konto).map_err(|_| nicht())?),
            };
            let bote = ureq::AgentBuilder::new().timeout(::std::time::Duration::from_secs(12)).redirects(0).build();
            let url = format!("https://sessionserver.mojang.com/session/minecraft/profile/{:032x}?unsigned=false", konto.uuid);
            let mut profil = Vec::new();
            bote.get(&url).call().map_err(|_| nicht())?.into_reader().take(64 << 10).read_to_end(&mut profil).map_err(|_| nicht())?;
            let profil = Json::lies(&profil).ok_or_else(nicht)?;
            let Json::Liste(eigenschaften) = profil.feld("properties") else { return Err(nicht()) };
            let bild = eigenschaften.iter().find(|e| e.feld("name").wort() == "textures").ok_or_else(nicht)?;
            let (wert, siegel) = (bild.feld("value").wort(), bild.feld("signature").wort());
            let rein = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_alphanumeric() || b"+/=".contains(&b));
            if !rein(wert) || !rein(siegel) {
                return Err(nicht());
            }
            let beweis = k.private.sign(horizon_protocol::rsa::SignatureHash::Sha256, nachricht.as_bytes()).map_err(|_| nicht())?;
            Ok(format!(
                "\"profile\":\"{wert}\",\"profileSignature\":\"{siegel}\",\"key\":\"{}\",\"keyExpires\":{},\"keySignature\":\"{}\",\"proof\":\"{}\"",
                base64(&k.public.key), k.public.expires_at, base64(&k.public.signature), base64(&beweis)
            ))
        });
    }
    // Drawn far more often than anyone asks where the others are.
    if !::core::mem::take(&mut funk::sperre(&stube::UMGEBUNG).alt) {
        return fertig;
    }
    let konto = game.auth().map(|k| funk::Konto { uuid: k.uuid, sitzung: k });
    *funk::sperre(&funk::KONTO) = konto;
    let mut u = funk::sperre(&stube::UMGEBUNG);
    u.da.clear();
    u.ich = None;
    let Some(r) = game.remote.as_ref() else {
        u.namen.clear();
        return fertig;
    };
    let fremde = ::core::mem::take(&mut u.fremde);
    u.namen.extend(fremde.iter().filter_map(|w| Some((*w, r.tab_players.get(w)?.name.clone()))));
    // A voice comes from the head.
    let kopf = |p: horizon_core::geometry::Vec3| [f64::from(p.x), f64::from(p.y) + 1.6, f64::from(p.z)];
    let skin = |s: &Option<String>| s.clone().filter(|s| s.starts_with("skins/"));
    for m in game.mobs.iter().filter(|m| &*m.kind.id == "minecraft:player") {
        if let Some(uuid) = r.level_players.get(&(m.id as i32)).copied() {
            u.da.push(stube::Nahe { uuid, ort: kopf(m.position), skin: skin(&m.skin) });
        }
    }
    if let Some(m) = game.player_model.as_ref() {
        u.da.push(stube::Nahe { uuid: r.profile, ort: kopf(m.position), skin: skin(&m.skin) });
    }
    u.ich = game.eye_position().map(|a| (a, game.yaw));
    fertig
}
