// native_hooks::Game::native_tick (HEAD): once a tick, in every Game; the adapter
// itself ignores the ones that are not the window's.
fn aimassist_tick(game: &mut crate::game::Game<'_>) {
    game.aimassist_tick();
}
