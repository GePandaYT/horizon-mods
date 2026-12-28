fn capefein(
    game: &Game<'_>,
    m: &Mob,
    chest: Option<&str>,
    camera: glam::DVec3,
    partial: f32,
    light: u32,
    out: &mut Vec<horizon_client_render::render_geometry::Vertex>,
) -> ::core::ops::ControlFlow<()> {
    use ::mod_better_menu::cape::{klub, netz};
    if ::mod_better_menu::cape::ruht() {
        return ::core::ops::ControlFlow::Continue(());
    }
    let Some(cape) = m.cape.as_deref() else { return ::core::ops::ControlFlow::Continue(()) };
    let sprites = &game.gui.atlas.sprites;
    let platz = |n: &str| sprites.get(n).map(|r| [r.u0, r.v0, r.u1, r.v1]);
    let (Some(kacheln), Some(grund)) = (klub::kacheln(cape, platz), platz(cape)) else {
        return ::core::ops::ControlFlow::Continue(());
    };
    // Let the game (and any mod that shapes capes) build it first; that call comes through here
    // again and is let past.
    let Some(innen) = netz::Innen::neu() else { return ::core::ops::ControlFlow::Continue(()) };
    let ab = out.len();
    game.player_cape_geometry(m, chest, camera, partial, light, out);
    drop(innen);
    if out.len() > ab && (out.len() - ab) % 4 == 0 {
        let muster: Vec<_> = out.drain(ab..).collect();
        let punkte: Vec<netz::Punkt> = muster
            .iter()
            .enumerate()
            .map(|(aus, v)| netz::Punkt { aus, ort: v.pos, uv: v.uv, normale: [v.normal[0], v.normal[1], v.normal[2]].map(f32::from) })
            .collect();
        out.extend(netz::fein(&punkte, grund, &kacheln).into_iter().map(|p| {
            let mut v = muster[p.aus];
            v.pos = p.ort;
            v.uv = p.uv;
            let n = p.normale.map(|c| c.clamp(-127.0, 127.0) as i8);
            v.normal = [n[0], n[1], n[2], v.normal[3]];
            v
        }));
    }
    ::core::ops::ControlFlow::Break(())
}
