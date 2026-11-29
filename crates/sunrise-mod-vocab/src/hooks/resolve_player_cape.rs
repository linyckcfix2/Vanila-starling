//! The `resolve_player_cape` hook: declarations the mod API generator reads (see `hooks/mod.rs`).

pub trait Hooks {
    /// Select a player's cape texture for the frame, at vanilla's `CapeLayer.submit`
    /// moment. Asked once per frame for each other player entity in the client level,
    /// and for this window's own player, before the entity pass. `uuid` is the
    /// player's profile UUID, and `player` its profile name and whether it is this
    /// window's own player.
    ///
    /// `cape` starts at `None`. Listeners share it in dispatch order: leave it
    /// unchanged, replace it, or clear it. The final answer applies only to this
    /// frame: `None` keeps the player's vanilla cape, `Hidden` draws none, and
    /// `Texture` draws the vanilla player cape model and animation with that live
    /// 64×64 dynamic texture, whose top 64×32 half is the cape. An absent,
    /// released or non-64×64 texture keeps the vanilla cape. The game copies the
    /// texture's pixels into a cape slot on the GPU each frame it is selected; it
    /// does not change the player's profile, skin, tab-list entry or what other
    /// clients see. The hook's host is read-only: make and update the texture with
    /// `ClientHost::create_dynamic_texture` and `update_dynamic_texture` from a tick
    /// or reload hook. For a cape with your own geometry, answer `Hidden` and draw
    /// it from `render_player_post`. As in vanilla, an elytra on the chest still
    /// draws instead of the cape, and a Cape stock layer hidden through
    /// `EntityLayers` stays hidden.
    /// The local player's Skin Customization cape setting is respected, and each
    /// selected texture holds one of the game's shared skin slots while it is used,
    /// as a selected skin does.
    #[hook(
        receiver = "read",
        dispatch = "flat",
        side = "client",
        contract = "collect",
        out = "cape",
        version = 1,
        neoforge = "none (vanilla CapeLayer.submit)"
    )]
    fn resolve_player_cape(
        uuid: u128,
        player: &mod_api::PlayerRender<'_>,
        cape: &mut Option<mod_api::PlayerCapeOverride>,
    );
}
