fn verlassen(game: &mut Game<'_>, knopf: u8) -> ::core::ops::ControlFlow<Result<()>> {
    // Knopf 2 ist „Verbindung trennen“ oder „Speichern und zum Titel“.
    if knopf != 2
        || game.replay.playing()
        || game.options.split_guest
        || game.player.is_none()
        || !::mod_better_menu::fahrt::verlassen_beginnt()
    {
        return ::core::ops::ControlFlow::Continue(());
    }
    // Zurück ins Spiel, damit man die Figur sieht; die Mod trennt gleich danach selbst.
    game.pause_focus = None;
    game.set_screen(Screen::Playing);
    game.capture(true);
    ::core::ops::ControlFlow::Break(Ok(()))
}
