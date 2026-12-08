// Aim Assist's rules, with nothing of the game in them: who is a target, where the
// view should point, and how fast it turns there. Injected as
// `crate::game::aimassist`; native.rs feeds it the game's player and mobs and
// applies what it answers.
//
// Ported from the standalone `aimassist` crate (lib.rs). Changes: `look_at` now
// uses the game's yaw (0 faces +Z, 90 faces -X; the old formula mirrored left and
// right), the settings live in the game's own mod settings, and the menu is
// Options > Mods' page (native.rs) instead of a drawn panel.
use std::sync::{Mutex, MutexGuard};
use std::time::{Duration, Instant};

pub const ID: &str = "aimassist";
pub const VERSION: &str = "0.1.0";
pub const DESCRIPTION: &str = "Aim assist for testing the anti-cheat of your own PvP server: \
     pulls your view toward the best target in range.";

// ── Math ────────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, Default)]
pub struct Vec3 {
    pub x: f32,
    pub y: f32,
    pub z: f32,
}

impl Vec3 {
    pub fn new(x: f32, y: f32, z: f32) -> Self {
        Self { x, y, z }
    }
    pub fn distance(self, o: Vec3) -> f32 {
        let (dx, dy, dz) = (self.x - o.x, self.y - o.y, self.z - o.z);
        (dx * dx + dy * dy + dz * dz).sqrt()
    }
    pub fn delta(self, o: Vec3) -> Vec3 {
        Vec3::new(o.x - self.x, o.y - self.y, o.z - self.z)
    }
}

/// The yaw (0..360) and pitch (-90..90) that look from `eye` at `target`, in the
/// game's convention: the view is (-sin yaw cos pitch, -sin pitch, cos yaw cos pitch).
pub fn look_at(eye: Vec3, target: Vec3) -> (f32, f32) {
    let d = eye.delta(target);
    let horizontal = (d.x * d.x + d.z * d.z).sqrt();
    let yaw = (-d.x).atan2(d.z).to_degrees().rem_euclid(360.0);
    let pitch = -(d.y.atan2(horizontal).to_degrees());
    (yaw, pitch)
}

/// An angle taken into [-180, 180).
pub fn wrap_degrees(d: f32) -> f32 {
    (d + 180.0).rem_euclid(360.0) - 180.0
}

pub fn yaw_difference(a: f32, b: f32) -> f32 {
    wrap_degrees(b - a).abs()
}

// ── Targets ─────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum Priority {
    #[default]
    Combined = 0,
    Closest = 1,
    Angle = 2,
}

impl Priority {
    pub fn name(self) -> &'static str {
        match self {
            Self::Combined => "Combined",
            Self::Closest => "Closest",
            Self::Angle => "Angle",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Combined => Self::Closest,
            Self::Closest => Self::Angle,
            Self::Angle => Self::Combined,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum AimPoint {
    #[default]
    Chest = 0,
    Head = 1,
    Adaptive = 2,
}

impl AimPoint {
    pub fn name(self) -> &'static str {
        match self {
            Self::Chest => "Chest",
            Self::Head => "Head",
            Self::Adaptive => "Adaptive",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Chest => Self::Head,
            Self::Head => Self::Adaptive,
            Self::Adaptive => Self::Chest,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EntityKind {
    Player,
    Mob,
}

#[derive(Clone, Debug)]
pub struct EntityRow {
    pub id: u64,
    pub kind: EntityKind,
    pub pos: Vec3,
    pub eye_height: f32,
    pub dead: bool,
}

#[derive(Clone, Copy, Debug)]
pub struct PlayerInfo {
    pub eye: Vec3,
    pub yaw: f32,
    pub pitch: f32,
}

#[derive(Clone, Debug)]
pub struct Target {
    pub id: u64,
    pub pos: Vec3,
    pub eye_height: f32,
}

impl Target {
    pub fn aim_point(&self, mode: AimPoint) -> Vec3 {
        let h = match mode {
            AimPoint::Chest => self.eye_height * 0.7,
            AimPoint::Head => self.eye_height,
            AimPoint::Adaptive => self.eye_height * 0.85,
        };
        Vec3::new(self.pos.x, self.pos.y + h, self.pos.z)
    }
}

/// The best target for the settings: inside the range and the view cone, of a kind
/// that is on, ranked by `priority` (the lowest score wins).
pub fn select(entities: &[EntityRow], player: &PlayerInfo, s: &Settings) -> Option<Target> {
    let mut best: Option<(Target, f32)> = None;
    for e in entities {
        let wanted = match e.kind {
            EntityKind::Player => s.target_players,
            EntityKind::Mob => s.target_mobs,
        };
        if !wanted || e.dead {
            continue;
        }
        let dist = player.eye.distance(e.pos);
        if dist > s.max_range as f32 {
            continue;
        }
        let (yaw_to, _) = look_at(player.eye, e.pos);
        let angle = yaw_difference(player.yaw, yaw_to);
        if angle > s.fov as f32 / 2.0 {
            continue;
        }
        let score = match s.priority {
            Priority::Closest => dist,
            Priority::Angle => angle,
            Priority::Combined => dist * 0.5 + angle * 0.5,
        };
        if best.as_ref().map_or(true, |(_, b)| score < *b) {
            best = Some((
                Target {
                    id: e.id,
                    pos: e.pos,
                    eye_height: e.eye_height,
                },
                score,
            ));
        }
    }
    best.map(|(t, _)| t)
}

// ── Turning ─────────────────────────────────────────────────

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
#[repr(u8)]
pub enum AssistMode {
    /// Pulls the view whenever there is a target.
    Silent = 0,
    /// Only while the attack button is held.
    #[default]
    SoftLock = 1,
}

impl AssistMode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Silent => "Always",
            Self::SoftLock => "While attacking",
        }
    }
    pub fn next(self) -> Self {
        match self {
            Self::Silent => Self::SoftLock,
            Self::SoftLock => Self::Silent,
        }
    }
}

pub struct Smoother {
    last_target: Option<u64>,
    since: Option<Instant>,
    time: f32,
}

impl Smoother {
    pub const fn new() -> Self {
        Self {
            last_target: None,
            since: None,
            time: 0.0,
        }
    }
    pub fn reset(&mut self) {
        self.last_target = None;
        self.since = None;
        self.time = 0.0;
    }

    /// One step from the current view `cur` (yaw, pitch) toward `want`: nothing until
    /// the reflex time of a new target has passed, then at most `turn_speed` degrees
    /// a second, damped by `smoothness`, with a little jitter.
    pub fn step(
        &mut self,
        cur: (f32, f32),
        want: (f32, f32),
        id: u64,
        s: &Settings,
        dt: f32,
    ) -> (f32, f32) {
        if self.last_target != Some(id) {
            self.last_target = Some(id);
            self.since = Some(Instant::now());
            self.time = 0.0;
        }
        if let Some(t) = self.since {
            if t.elapsed() < Duration::from_millis(u64::from(s.reflex_ms)) {
                return cur;
            }
        }
        let max_step = s.turn_speed as f32 * dt;
        let dyaw = wrap_degrees(want.0 - cur.0);
        let dpitch = want.1 - cur.1;
        let alpha = (1.0 - (s.smoothness as f32 / 100.0).clamp(0.01, 1.0)).max(0.01);
        let sy = (dyaw * alpha).clamp(-max_step, max_step);
        let sp = (dpitch * alpha).clamp(-max_step, max_step);
        self.time += dt;
        let j = (s.jitter as f32 / 100.0) * 0.05;
        let jy = (self.time * 7.3).sin() * j;
        let jp = (self.time * 11.1).cos() * j;
        let yaw = (cur.0 + sy + jy).rem_euclid(360.0);
        let pitch = (cur.1 + sp + jp).clamp(-90.0, 90.0);
        (yaw, pitch)
    }
}

// ── Settings ────────────────────────────────────────────────

/// The values a click on the settings page cycles through.
pub const RANGES: [u32; 5] = [10, 20, 30, 50, 100];
pub const FOVS: [u32; 6] = [30, 60, 90, 120, 180, 360];
pub const TURNS: [u32; 5] = [60, 120, 180, 360, 720];
pub const REFLEXES: [u32; 5] = [0, 50, 150, 300, 500];
pub const SMOOTHS: [u32; 5] = [0, 20, 35, 60, 90];
pub const JITTERS: [u32; 4] = [0, 5, 10, 25];

/// The first preset above `now`, else the first one again.
pub fn next_preset(list: &[u32], now: u32) -> u32 {
    list.iter().copied().find(|v| *v > now).unwrap_or(list[0])
}

#[derive(Clone, Debug, PartialEq)]
pub struct Settings {
    pub enabled: bool,
    pub target_players: bool,
    pub target_mobs: bool,
    pub max_range: u32,
    pub fov: u32,
    pub priority: Priority,
    pub aim_point: AimPoint,
    pub turn_speed: u32,
    pub reflex_ms: u32,
    pub smoothness: u32,
    pub jitter: u32,
    pub mode: AssistMode,
}

impl Settings {
    pub const DEFAULT: Settings = Settings {
        enabled: false,
        target_players: true,
        target_mobs: false,
        max_range: 30,
        fov: 90,
        priority: Priority::Combined,
        aim_point: AimPoint::Chest,
        turn_speed: 180,
        reflex_ms: 150,
        smoothness: 35,
        jitter: 5,
        mode: AssistMode::SoftLock,
    };
}

// The settings live here, in memory: the game keeps a mod's setting files only for keys the mod
// registered with the new mod API (mod_settings.rs), which a mod of the old hooks cannot do, so
// `native_set_setting` would refuse every key. They start as DEFAULT at each launch.
static SETTINGS: Mutex<Settings> = Mutex::new(Settings::DEFAULT);

fn settings_lock() -> MutexGuard<'static, Settings> {
    SETTINGS.lock().unwrap_or_else(|e| e.into_inner())
}

/// The settings now.
pub fn settings() -> Settings {
    settings_lock().clone()
}

/// Changes the settings.
pub fn update(change: impl FnOnce(&mut Settings)) {
    change(&mut settings_lock());
}

// ── State between ticks ─────────────────────────────────────

struct State {
    smoother: Smoother,
    last_tick: Option<Instant>,
    attacking: bool,
}

static STATE: Mutex<State> = Mutex::new(State {
    smoother: Smoother::new(),
    last_tick: None,
    attacking: false,
});

fn state() -> MutexGuard<'static, State> {
    STATE.lock().unwrap_or_else(|e| e.into_inner())
}

/// The attack button went down or up.
pub fn set_attacking(down: bool) {
    state().attacking = down;
}

/// Forget the target and the clock: the module is off, or the player is not playing.
pub fn reset() {
    let mut st = state();
    st.smoother.reset();
    st.last_tick = None;
}

/// One tick: the view the player should have now, or None to leave it alone.
pub fn step(s: &Settings, player: &PlayerInfo, entities: &[EntityRow]) -> Option<(f32, f32)> {
    let mut st = state();
    let now = Instant::now();
    let dt = st
        .last_tick
        .map_or(0.05, |t| now.duration_since(t).as_secs_f32())
        .clamp(0.0, 0.2);
    st.last_tick = Some(now);

    let Some(target) = select(entities, player, s) else {
        st.smoother.reset();
        return None;
    };
    let want = look_at(player.eye, target.aim_point(s.aim_point));
    let turned = st
        .smoother
        .step((player.yaw, player.pitch), want, target.id, s, dt);
    let apply = match s.mode {
        AssistMode::Silent => true,
        AssistMode::SoftLock => st.attacking,
    };
    apply.then_some(turned)
}
