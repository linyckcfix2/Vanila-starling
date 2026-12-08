// native_hooks::Game::native_key (HEAD): keeps whether the attack button is held.
fn aimassist_key(game: &mut crate::game::Game<'_>, key: &str, pressed: bool) {
    game.aimassist_key(key, pressed);
}
