use super::Game;
use mod_api::{HookId, Identifier, PlayerCapeOverride, PlayerRender};
use std::collections::BTreeSet;

/// The atlas cape slot the selected dynamic texture is copied into.
pub(in crate::game) struct PlayerCapeSlot {
    /// The key the slot is held under in `skin_slots`.
    location: String,
    slot: usize,
    /// The slot's texel origin in the atlas ([`HudAtlas::skin_origins`]).
    origin: [u32; 2],
    /// [`HudAtlas::revision`] it was resolved against.
    atlas: u64,
}

impl Game<'_> {
    /// Collect a player's cape before render extraction.
    pub(in crate::game) fn native_resolve_player_cape(
        &self,
        uuid: u128,
        player: &PlayerRender<'_>,
        cape: &mut Option<PlayerCapeOverride>,
    ) {
        self.fire_resolve_player_cape(uuid, player, cape);
    }

    /// Select every player's cape for this frame and put each selected dynamic
    /// texture in a cape slot, as `apply_player_skin_override` does for the local
    /// skin. A player without a selection keeps the cape `update_remote_skins`
    /// gave it.
    pub(in crate::game) fn apply_player_cape_overrides(&mut self, panorama: bool) {
        self.cape_overrides.clear();
        if panorama || !mod_api::__private::listened(HookId::ResolvePlayerCape) {
            return;
        }
        // Drop slots another skin took, or ones the atlas rebuilt.
        let atlas = self.gui.atlas.revision;
        let slots = &self.skin_slots;
        let sprites = &self.gui.atlas.sprites;
        self.player_cape_slots.retain(|_, held| {
            held.atlas == atlas
                && slots.slot(&held.location) == Some(held.slot)
                && sprites.contains_key(&held.location)
        });
        // Several players can share a cape; upload each selected texture once.
        let mut copied = BTreeSet::new();
        if self.settings.file.bool("modelPart_cape")
            && self.player.is_some()
            && let Some(id) = self.player_model.as_ref().map(|m| m.id)
        {
            let name = self.own_profile_name();
            let player = PlayerRender {
                name: &name,
                local: true,
            };
            let mut selection = None;
            self.native_resolve_player_cape(self.own_uuid(), &player, &mut selection);
            if let Some(cape) = selection {
                self.install_player_cape(id, cape, &mut copied);
            }
        }
        for i in 0..self.mobs.len() {
            let id = self.mobs[i].id;
            if self.player_model.as_ref().is_some_and(|m| m.id == id) {
                continue;
            }
            let Some(uuid) = self.remote_player_uuid(id) else {
                continue;
            };
            let name = self.remote_player_name(id).unwrap_or("");
            let player = PlayerRender { name, local: false };
            let mut selection = None;
            self.native_resolve_player_cape(uuid, &player, &mut selection);
            if let Some(cape) = selection {
                self.install_player_cape(id, cape, &mut copied);
            }
        }
    }

    /// Give `id` the selected cape, or leave it without one when the texture is
    /// not a live 64×64 dynamic texture.
    fn install_player_cape(
        &mut self,
        id: u32,
        cape: PlayerCapeOverride,
        copied: &mut BTreeSet<Identifier>,
    ) {
        let texture = match cape {
            PlayerCapeOverride::Hidden => {
                self.cape_overrides.insert(id, None);
                return;
            }
            PlayerCapeOverride::Texture(texture) => texture,
            _ => return,
        };
        if self.dynamic_textures.size(&texture) != Some([64, 64]) {
            return;
        }
        let held = self.player_cape_slots.get(&texture).is_some_and(|held| {
            held.atlas == self.gui.atlas.revision
                && self.skin_slots.slot(&held.location) == Some(held.slot)
                && self.gui.atlas.sprites.contains_key(&held.location)
        });
        if !held {
            let location = format!("dynamic-cape:{texture}");
            let Some((slot, evicted)) = self.skin_slots.place(location.clone()) else {
                return;
            };
            if let Some(old) = evicted {
                self.gui.atlas.sprites.remove(&old);
            }
            let Some(origin) = self.gui.atlas.skin_origins.get(slot).copied() else {
                return;
            };
            let Some(mut rect) = self
                .gui
                .atlas
                .sprites
                .get(&format!("sunrise/skin{slot}"))
                .copied()
            else {
                return;
            };
            // A cape is a 64x32 texture in the top half of the slot (skins::process_cape).
            rect.v1 = (rect.v0 + rect.v1) / 2.0;
            self.gui.atlas.sprites.insert(location.clone(), rect);
            self.player_cape_slots.insert(
                texture.clone(),
                PlayerCapeSlot {
                    location,
                    slot,
                    origin,
                    atlas: self.gui.atlas.revision,
                },
            );
        }
        let Some(held) = self.player_cape_slots.get(&texture) else {
            return;
        };
        let (location, origin) = (held.location.clone(), held.origin);
        if copied.contains(&texture) {
            self.cape_overrides.insert(id, Some(location));
        } else if self.dynamic_textures.copy_to_atlas(&texture, origin) {
            copied.insert(texture);
            self.cape_overrides.insert(id, Some(location));
        }
    }
}

#[cfg(test)]
#[path = "resolve_player_cape/tests.rs"]
mod tests;
