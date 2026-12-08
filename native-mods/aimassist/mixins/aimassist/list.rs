// native_hooks::Game::native_mods (a hook point): Aim Assist's row in Options > Mods.
fn aimassist_listed(mods: &mut Vec<crate::game::native_hooks::NativeMod>) {
    use crate::game::aimassist as aa;
    mods.push(crate::game::native_hooks::NativeMod {
        id: aa::ID.into(),
        title: format!("Aim Assist {}", aa::VERSION),
        description: aa::DESCRIPTION.into(),
        keys: Vec::new(),
    });
}
