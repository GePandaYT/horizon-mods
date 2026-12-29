fn umgebung(fertig: (), game: &mut Game<'_>) -> () {
    use ::mod_panda_voice::{funk, stube};
    let _uhr = ::mod_panda_voice::wache::Uhr::an();
    // Drawn far more often than anyone asks where the others are.
    if !::core::mem::take(&mut funk::sperre(&stube::UMGEBUNG).alt) {
        return fertig;
    }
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
