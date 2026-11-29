use super::*;
use crate::game::{
    native_entity_refs::tests::{run_fresh_cases, with_client_game},
    native_hooks::particle_count_tests::frame_scene,
};
use mod_api::{ClientHost, Hooks, Identifier, ModEntry, ResolvePlayerCapeEvent};
use mod_platform::testing::with_mods;
use std::sync::{Arc, Mutex};
use sunrise_client::crash::{ModCall, enter_native_mod};

#[derive(Default)]
struct Choice {
    selection: Option<PlayerCapeOverride>,
    calls: Vec<(u128, String, bool)>,
}

struct CapePicker(Arc<Mutex<Choice>>);

#[mod_api::__subscriptions]
impl Hooks for CapePicker {
    fn resolve_player_cape(&self, _: &dyn ClientHost, event: &mut ResolvePlayerCapeEvent<'_>) {
        assert!(event.cape.is_none(), "each frame starts with no selection");
        let mut choice = self.0.lock().unwrap();
        choice
            .calls
            .push((event.uuid, event.player.name.to_owned(), event.player.local));
        if !event.player.local {
            event.cape.clone_from(&choice.selection);
        }
    }
}

#[test]
#[ignore = "daily"]
fn live_remote_cape_selection_reaches_the_frame_and_hides_or_restores_vanilla() {
    if run_fresh_cases(
        "game::native_hooks::resolve_player_cape::tests::live_remote_cape_selection_reaches_the_frame_and_hides_or_restores_vanilla",
        "SUNRISE_CAPE_SELECTION_CHILD",
        &["live"],
    ) {
        return;
    }
    let choice = Arc::new(Mutex::new(Choice::default()));
    with_mods(
        vec![ModEntry::new(
            "cape_picker",
            Box::new(CapePicker(choice.clone())),
        )]
        .into(),
        || {
            with_client_game(|game| {
                let _event_loop = frame_scene(game);
                game.tick_player_model();
                let (client, _server) = sunrise_protocol::connection::Pipe::pair();
                game.connect_local(client, "cape-client").unwrap();
                let remote = game.remote.as_mut().unwrap();
                remote.entity_id = 42;
                remote.level_players.insert(66, 789);
                let kind = game.res.player_type().clone().unwrap();
                game.mobs.push(sunrise_client::mobs::Mob::new(
                    66,
                    kind,
                    sunrise_core::geometry::Vec3::ZERO,
                    0.0,
                ));

                let texture = Identifier::parse("cape_picker:cape").unwrap();
                let wrong_size = Identifier::parse("cape_picker:wrong_size").unwrap();
                let edit_texture = || {
                    enter_native_mod(ModCall {
                        id: "cape_picker",
                        hook: "client_tick_post",
                        part: None,
                    })
                };
                {
                    let _call = edit_texture();
                    game.create_dynamic_texture(
                        &texture,
                        64,
                        64,
                        1,
                        &[255, 0, 0, 255].repeat(64 * 64),
                    )
                    .unwrap();
                    game.create_dynamic_texture(&wrong_size, 32, 64, 1, &[255; 32 * 64 * 4])
                        .unwrap();
                }

                choice.lock().unwrap().selection = Some(PlayerCapeOverride::new(texture.clone()));
                game.apply_player_cape_overrides(false);
                {
                    let choice = choice.lock().unwrap();
                    assert!(
                        choice
                            .calls
                            .iter()
                            .any(|(uuid, _, local)| *uuid == 789 && !*local)
                    );
                }
                let location = format!("dynamic-cape:{texture}");
                assert_eq!(
                    game.cape_overrides.get(&66),
                    Some(&Some(location.clone())),
                    "the remote player draws the selected cape"
                );
                let slot = game.skin_slots.slot(&location).expect("a cape slot");
                let cape = game.gui.atlas.sprites[&location];
                let full = game.gui.atlas.sprites[&format!("sunrise/skin{slot}")];
                assert_eq!((cape.u0, cape.u1), (full.u0, full.u1));
                assert!((cape.v1 - (full.v0 + full.v1) / 2.0).abs() < f32::EPSILON);

                choice.lock().unwrap().selection = Some(PlayerCapeOverride::hidden());
                game.apply_player_cape_overrides(false);
                assert_eq!(
                    game.cape_overrides.get(&66),
                    Some(&None),
                    "the selected cape hides"
                );

                choice.lock().unwrap().selection = Some(PlayerCapeOverride::new(wrong_size));
                game.apply_player_cape_overrides(false);
                assert!(
                    !game.cape_overrides.contains_key(&66),
                    "a wrong-sized texture keeps the vanilla cape"
                );

                choice.lock().unwrap().selection = Some(PlayerCapeOverride::new(texture.clone()));
                game.apply_player_cape_overrides(false);
                assert!(game.cape_overrides.contains_key(&66));
                {
                    let _call = edit_texture();
                    game.release_dynamic_texture(&texture).unwrap();
                }
                game.apply_player_cape_overrides(false);
                assert!(
                    !game.cape_overrides.contains_key(&66),
                    "a released texture keeps the vanilla cape"
                );

                choice.lock().unwrap().selection = None;
                game.apply_player_cape_overrides(false);
                assert!(
                    !game.cape_overrides.contains_key(&66),
                    "no selection keeps the vanilla cape"
                );
            });
        },
    );
}
