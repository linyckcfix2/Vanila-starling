// Aim Assist's adapter to the game: feeds the rules in `crate::game::aimassist`
// (runtime.rs) the local player and the mobs, and turns the player's view to what
// they answer. Injected as `crate::game::aimassist_native`. Only the window's own
// Game aims (a server's Game does nothing).
use super::aimassist::{self as aa, EntityKind, EntityRow, PlayerInfo, Vec3};
use super::Game;

impl Game<'_> {
    /// `native_tick`'s HEAD: once a tick.
    pub(super) fn aimassist_tick(&mut self) {
        if !self.native_window()
            || !self.native_on(aa::ID)
            || !self.native_playing()
            || self.player.is_none()
            || self.spectator()
        {
            aa::reset();
            return;
        }
        let settings = aa::settings();
        if !settings.enabled {
            aa::reset();
            return;
        }
        let Some(eye) = self.eye_position() else {
            return;
        };
        let player = PlayerInfo {
            eye: Vec3::new(eye[0] as f32, eye[1] as f32, eye[2] as f32),
            yaw: self.yaw,
            pitch: self.pitch,
        };
        let entities: Vec<EntityRow> = self
            .mobs
            .iter()
            .map(|mob| EntityRow {
                id: u64::from(mob.id),
                kind: if mob.kind.id.trim_start_matches("minecraft:") == "player" {
                    EntityKind::Player
                } else {
                    EntityKind::Mob
                },
                pos: Vec3::new(
                    mob.position.x as f32,
                    mob.position.y as f32,
                    mob.position.z as f32,
                ),
                eye_height: mob.kind.eye_height as f32,
                dead: mob.health <= 0.0 || mob.death_time > 0,
            })
            .collect();
        if let Some((yaw, pitch)) = aa::step(&settings, &player, &entities) {
            self.yaw = yaw;
            self.pitch = pitch;
        }
    }

    /// `native_key`'s HEAD: the attack button (left mouse) going down or up.
    pub(super) fn aimassist_key(&mut self, key: &str, pressed: bool) {
        if key == "key.mouse.left" {
            aa::set_attacking(pressed);
        }
    }

    /// Options > Mods' buttons for Aim Assist's page.
    pub(super) fn aimassist_settings_page(&self) -> Vec<String> {
        let s = aa::settings();
        let on = |b: bool| if b { "ON" } else { "OFF" };
        vec![
            format!("Aim assist: {}", on(s.enabled)),
            format!("Target players: {}", on(s.target_players)),
            format!("Target mobs: {}", on(s.target_mobs)),
            format!("Mode: {}", s.mode.name()),
            format!("Priority: {}", s.priority.name()),
            format!("Aim at: {}", s.aim_point.name()),
            format!("Range: {} blocks", s.max_range),
            format!("Field of view: {} deg", s.fov),
            format!("Turn speed: {} deg/s", s.turn_speed),
            format!("Reaction delay: {} ms", s.reflex_ms),
            format!("Smoothing: {}%", s.smoothness),
            format!("Jitter: {}%", s.jitter),
        ]
    }

    /// A click on the page: the next value of that setting.
    pub(super) fn aimassist_settings_click(&self, button: usize) {
        aa::update(|s| match button {
            0 => s.enabled = !s.enabled,
            1 => s.target_players = !s.target_players,
            2 => s.target_mobs = !s.target_mobs,
            3 => s.mode = s.mode.next(),
            4 => s.priority = s.priority.next(),
            5 => s.aim_point = s.aim_point.next(),
            6 => s.max_range = aa::next_preset(&aa::RANGES, s.max_range),
            7 => s.fov = aa::next_preset(&aa::FOVS, s.fov),
            8 => s.turn_speed = aa::next_preset(&aa::TURNS, s.turn_speed),
            9 => s.reflex_ms = aa::next_preset(&aa::REFLEXES, s.reflex_ms),
            10 => s.smoothness = aa::next_preset(&aa::SMOOTHS, s.smoothness),
            11 => s.jitter = aa::next_preset(&aa::JITTERS, s.jitter),
            _ => {}
        });
    }
}
