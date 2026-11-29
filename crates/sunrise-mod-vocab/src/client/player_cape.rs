use crate::Identifier;

/// A player's cape for the frame, selected by `resolve_player_cape`.
#[derive(Clone, Debug, PartialEq, Eq, sunrise_mod_api_macros::Wire)]
#[non_exhaustive]
pub enum PlayerCapeOverride {
    /// Draw no cape for the player this frame, as a mod replacing it with
    /// geometry of its own does.
    Hidden,
    /// Draw the vanilla cape model and animation with this live 64×64 dynamic
    /// texture, whose top 64×32 half is the cape. Make it with
    /// `ClientHost::create_dynamic_texture`.
    Texture(Identifier),
}

impl PlayerCapeOverride {
    /// Draw the vanilla cape model and animation with `texture`. The renderer
    /// looks up the texture after all listeners have answered; if it is
    /// unavailable, the player's vanilla cape is kept.
    pub fn new(texture: Identifier) -> Self {
        Self::Texture(texture)
    }

    /// Draw no cape for the player this frame.
    pub const fn hidden() -> Self {
        Self::Hidden
    }
}
