// native_hooks::Game::native_settings (a hook point): Aim Assist's settings page.
fn aimassist_page(game: &mut crate::game::Game<'_>, mod_id: &str, buttons: &mut Vec<String>) {
    if mod_id == crate::game::aimassist::ID {
        buttons.extend(game.aimassist_settings_page());
    }
}
