fn eingabe(laden: &mut Loading, event: &WindowEvent) -> ::core::ops::ControlFlow<Result<()>> {
    let haupt = !::mod_better_menu::wahl::aus()
        && laden.gui.is_some()
        && laden
            .menu
            .title
            .as_ref()
            .is_some_and(|t| matches!(t.mode, horizon_client::title::Mode::Main));
    let wartet = haupt && !laden.menu.options_open && laden.menu.win.is_none() && laden.menu.pending.is_none();
    // Die Knöpfe des normalen Menüs sind nicht zu sehen, also darf sie auch niemand treffen.
    match event {
        WindowEvent::MouseInput { .. } | WindowEvent::MouseWheel { .. } if wartet => {
            ::core::ops::ControlFlow::Break(Ok(()))
        }
        WindowEvent::KeyboardInput { event, .. }
            if wartet
                && matches!(
                    event.physical_key,
                    PhysicalKey::Code(KeyCode::Enter | KeyCode::NumpadEnter | KeyCode::Space | KeyCode::Tab)
                ) =>
        {
            ::core::ops::ControlFlow::Break(Ok(()))
        }
        _ => ::core::ops::ControlFlow::Continue(()),
    }
}
