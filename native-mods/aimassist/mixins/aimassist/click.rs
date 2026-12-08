// native_hooks::Game::native_settings_click (a hook point): a click on Aim Assist's page
// changes and keeps that setting.
fn aimassist_click(game: &mut crate::game::Game<'_>, mod_id: &str, button: usize) {
    if mod_id == crate::game::aimassist::ID {
        game.aimassist_settings_click(button);
    }
}
