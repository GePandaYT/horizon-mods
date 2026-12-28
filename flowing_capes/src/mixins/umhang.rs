fn umhang(
    game: &Game<'_>,
    m: &Mob,
    chest: Option<&str>,
    camera: glam::DVec3,
    partial: f32,
    light: u32,
    out: &mut Vec<horizon_client_render::render_geometry::Vertex>,
) -> ::core::ops::ControlFlow<()> {
    let wahl = ::mod_flowing_capes::wahl();
    if !wahl.an {
        return ::core::ops::ControlFlow::Continue(());
    }
    let ort = glam::DVec3::new(m.position.x, m.position.y, m.position.z);
    let fern = (ort - camera).length();
    if fern > ::mod_flowing_capes::tuch::FERN {
        return ::core::ops::ControlFlow::Continue(());
    }
    // The game's own cape first: it knows whether one shows and where it hangs. That call comes
    // through here again and is let past.
    let Some(innen) = ::mod_flowing_capes::Innen::neu() else {
        return ::core::ops::ControlFlow::Continue(());
    };
    let ab = out.len();
    game.player_cape_geometry(m, chest, camera, partial, light, out);
    drop(innen);
    if out.len() == ab {
        return ::core::ops::ControlFlow::Break(());
    }
    let ecken: Vec<([f32; 3], [f32; 2])> = out[ab..].iter().map(|v| (v.pos, v.uv)).collect();
    let Some(kasten) = ::mod_flowing_capes::netz::lies(&ecken) else {
        return ::core::ops::ControlFlow::Break(());
    };
    let lage = horizon_client::mobs::render::base_transform(m, partial, camera);
    let (mut runter, mut zurueck) = (lage.transform_vector3(glam::Vec3::Y), lage.transform_vector3(glam::Vec3::Z));
    if m.extra.avatar_pose == horizon_client::pose::Pose::Crouching {
        // A crouching player's upper body leans forward by half a radian.
        (runter, zurueck) = (runter * 0.878 + zurueck * 0.479, zurueck * 0.878 - runter * 0.479);
    }
    let (runter, zurueck) = (runter.normalize_or_zero(), zurueck.normalize_or_zero());
    if runter == glam::Vec3::ZERO || zurueck == glam::Vec3::ZERO {
        return ::core::ops::ControlFlow::Break(());
    }
    let welt = |p: [f32; 3]| (glam::Vec3::from(p).as_dvec3() + camera).to_array();
    let halt = ::mod_flowing_capes::tuch::Halt {
        oben: kasten.oben.map(welt),
        zurueck: zurueck.as_dvec3().to_array(),
        runter: runter.as_dvec3().to_array(),
    };
    // A screen's picture of the player hangs in a space of its own.
    let kennung = u64::from(m.id) | u64::from(partial == 1.0 && camera == ort) << 40;
    let reihen = ::mod_flowing_capes::tuecher().reihen(kennung, halt, fern, ::std::time::Instant::now(), &wahl);
    let nah = |p: [f64; 3]| (glam::DVec3::from(p) - camera).to_array();
    let reihen = reihen.map(|r| r.map(nah));
    let halt = ::mod_flowing_capes::tuch::Halt { oben: halt.oben.map(nah), ..halt };
    let muster: Vec<_> = out.drain(ab..).collect();
    out.extend(::mod_flowing_capes::netz::baue(&kasten, &reihen, &halt, wahl.blockig).into_iter().map(|p| {
        let mut v = muster[p.aus];
        v.pos = p.ort;
        v.uv = p.uv;
        let n = p.normale.map(|c| (c.clamp(-1.0, 1.0) * 127.0) as i8);
        v.normal = [n[0], n[1], n[2], v.normal[3]];
        v
    }));
    ::core::ops::ControlFlow::Break(())
}
