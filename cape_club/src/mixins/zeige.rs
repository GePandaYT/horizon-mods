fn zeige(fertig: (), game: &mut Game<'_>) -> () {
    use ::mod_cape_club::klub;
    if !klub::verbunden() {
        fn bote() -> ureq::Agent {
            ureq::AgentBuilder::new().timeout(::std::time::Duration::from_secs(20)).redirects(0).build()
        }
        fn sitzung(s: &klub::Sitzung) -> ::core::result::Result<&horizon_client::auth::AuthSession, String> {
            s.downcast_ref::<horizon_client::auth::AuthSession>().ok_or_else(String::new)
        }
        klub::verbinde(klub::Bruecke {
            skin_holen: |s| {
                use ::mod_cape_club::sprache::t;
                use ::std::io::Read as _;
                let texturen = horizon_client::auth::own_textures(sitzung(s)?)
                    .ok_or_else(|| t("Mojang antwortet gerade nicht. Versuch es gleich nochmal.", "Mojang doesn't answer right now. Try again in a moment.").to_owned())?;
                let url = texturen
                    .skin
                    .ok_or_else(|| t("Dein Konto hat noch keinen eigenen Skin. Lad zuerst einen hoch.", "Your account has no skin of its own yet. Upload one first.").to_owned())?;
                let url = url.replacen("http://", "https://", 1);
                let nicht = |_| t("Dein Skin lässt sich nicht laden.", "Your skin can't be loaded.").to_owned();
                let antwort = bote().get(&url).call().map_err(|e| nicht(e.to_string()))?;
                let mut png = Vec::new();
                antwort.into_reader().take(1 << 20).read_to_end(&mut png).map_err(|e| nicht(e.to_string()))?;
                Ok((png, texturen.slim))
            },
            // Mojang's own way to change a skin; the sign-in goes there and nowhere else.
            skin_setzen: |s, png, schmal| {
                use ::mod_cape_club::sprache::t;
                let konto = sitzung(s)?;
                let grenze = "cape-club-5c1e0b7d9a42";
                let mut inhalt = format!(
                    "--{grenze}\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\n{}\r\n--{grenze}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\nContent-Type: image/png\r\n\r\n",
                    if schmal { "slim" } else { "classic" }
                )
                .into_bytes();
                inhalt.extend_from_slice(png);
                inhalt.extend_from_slice(format!("\r\n--{grenze}--\r\n").as_bytes());
                let antwort = bote()
                    .post("https://api.minecraftservices.com/minecraft/profile/skins")
                    .set("Authorization", &format!("Bearer {}", konto.access_token()))
                    .set("Content-Type", &format!("multipart/form-data; boundary={grenze}"))
                    .send_bytes(&inhalt);
                match antwort {
                    Ok(a) if a.status() == 200 => Ok(()),
                    Err(ureq::Error::Status(401 | 403, _)) => Err(t("Mojang lehnt die Anmeldung ab. Starte Horizon neu.", "Mojang rejected the sign-in. Restart Horizon.").into()),
                    Err(ureq::Error::Status(429, _)) => Err(t("Zu oft gewechselt. Warte ein paar Minuten.", "Changed too often. Wait a few minutes.").into()),
                    Ok(a) | Err(ureq::Error::Status(_, a)) => Err(format!("Mojang: {} ({})", t("abgelehnt", "refused"), a.status())),
                    Err(_) => Err(t("Keine Verbindung zu Mojang.", "Cannot reach Mojang.").into()),
                }
            },
            png: |bytes| horizon_client::hud::decode_image_bytes(bytes).ok(),
            neue_form: |w, h, p| horizon_client::skins::process_legacy_skin(w, h, p),
        });
    }
    let Some(r) = game.remote.as_ref() else { return fertig };
    let ich = r.profile;
    // Who wears what is worked out some twenty times a second. The game takes capes off again every
    // picture, so putting them on happens every time.
    let getragen = match klub::getragen() {
        Some(g) => g,
        None => {
            let nur_skins = |s: &Option<String>| s.clone().filter(|s| s.starts_with("skins/"));
            let mut alle: Vec<klub::Spieler> = Vec::with_capacity(r.level_players.len() + 1);
            for m in game.mobs.iter().filter(|m| &*m.kind.id == "minecraft:player") {
                if let Some(uuid) = r.level_players.get(&(m.id as i32)).copied() {
                    alle.push(klub::Spieler { nr: m.id, uuid, skin: nur_skins(&m.skin), name: r.tab_players.get(&uuid).map(|t| t.name.clone()) });
                }
            }
            if let Some(m) = game.player_model.as_ref() {
                alle.push(klub::Spieler { nr: m.id, uuid: ich, skin: nur_skins(&m.skin), name: None });
            }
            let konto = game.auth().map(|k| klub::Konto { name: k.name.clone(), uuid: k.uuid, sitzung: k });
            // At most half of the places for skins and capes the sheet has.
            let platz = horizon_client::hud::SKIN_SLOTS / 2;
            let (wer, ablagen) = {
                let bilder = game.skin_downloads.borrow();
                ::mod_cape_club::bild(ich, &alle, konto, &|ort| bilder.image(ort).map(<[u8]>::to_vec), platz)
            };
            let mut neu = klub::Getragen::default();
            for (a, anders) in ablagen {
                if anders || !(game.skin_slots.contains(&a.ort) && game.gui.atlas.sprites.contains_key(&a.ort)) {
                    if let Some(rgba) = a.rgba() {
                        game.store_skin(a.ort.clone(), rgba);
                    }
                }
                neu.orte.push(a.ort);
            }
            for (uuid, id) in wer {
                for s in alle.iter().filter(|s| s.uuid == uuid) {
                    neu.wer.push((s.nr, uuid == ich, klub::ort(&id, ::mod_cape_club::bild::Stueck::Grund)));
                }
            }
            klub::trage(neu)
        }
    };
    if getragen.orte.is_empty() {
        return fertig;
    }
    {
        let mut bilder = game.skin_downloads.borrow_mut();
        getragen.orte.iter().for_each(|o| bilder.drawn(o));
    }
    if getragen.wer.is_empty() {
        return fertig;
    }
    // Skin Customization's cape switch counts here too.
    let eigener_an = game.settings.file.bool("modelPart_cape");
    let cape = |nr: u32| {
        let (_, eigen, ort) = &getragen.wer[getragen.wer.binary_search_by_key(&nr, |w| w.0).ok()?];
        (game.gui.atlas.sprites.contains_key(ort) && (!*eigen || eigener_an)).then_some(ort)
    };
    for m in game.mobs.iter_mut().chain(game.player_model.as_mut()) {
        if let Some(ort) = cape(m.id)
            && &*m.kind.id == "minecraft:player"
        {
            m.cape = Some(ort.clone());
        }
    }
}
