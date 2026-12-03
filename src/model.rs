//! Format-agnostic *Super Smash Bros. Melee* replay data model.
//!
//! Designed to represent Slippi `.slp` replays cleanly today while remaining
//! extensible for future replay formats (such as Gelee and MEP-4).

use std::fmt;

use crate::game_info::{GAME_INFO_SIZE, GameInfo};
use crate::gecko::{GeckoCodeList, GeckoIter};

/// First frame index recorded by Slippi (123 frames before `"GO!"`, i.e. `-123`).
pub const FIRST_FRAME: i32 = -123;

/// Number of standard controller ports in a Melee match.
pub const MAX_PORTS: usize = 4;

/// Default maximum frame count allowed during parsing (216,000 frames = 1 hour at 60 fps).
///
/// Prevents OOM denial-of-service on corrupt or malicious frame indices such as `i32::MAX`.
pub const DEFAULT_MAX_FRAMES: usize = 216_000;

/// Default maximum total assembled Gecko codelist size (1 MiB).
pub const DEFAULT_MAX_GECKO_BYTES: usize = 1024 * 1024;

/// Supported replay container formats.
///
/// Marked `#[non_exhaustive]` so future formats (such as Gelee's replay format
/// and MEP-4) can be added cleanly without breaking downstream matches.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
#[non_exhaustive]
pub enum ReplayFormat {
    /// Slippi UBJSON + event stream replay (`.slp`).
    Slp,
}

impl ReplayFormat {
    /// Returns the canonical lowercase format identifier (e.g. `"slp"`).
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Slp => "slp",
        }
    }
}

impl fmt::Display for ReplayFormat {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Configurable bounds and normalization options for replay parsing.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ParseOptions {
    /// Maximum number of frames (starting at [`FIRST_FRAME`]) that may be allocated.
    pub max_frames: usize,
    /// Maximum assembled Gecko codelist size in bytes.
    pub max_gecko_bytes: usize,
    /// Carry Fountain of Dreams platform heights and Pokémon Stadium transformations
    /// forward across frames that did not emit a stage change event.
    pub carry_forward_stage_state: bool,
    /// Trim trailing frames that have no post-frame fighter updates (matching
    /// console playback harness expectations).
    pub trim_trailing_empty_frames: bool,
}

impl Default for ParseOptions {
    fn default() -> Self {
        Self {
            max_frames: DEFAULT_MAX_FRAMES,
            max_gecko_bytes: DEFAULT_MAX_GECKO_BYTES,
            carry_forward_stage_state: true,
            trim_trailing_empty_frames: true,
        }
    }
}

/// Slippi recording format semantic version (`major.minor.build`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct SlippiVersion {
    /// Major version byte.
    pub major: u8,
    /// Minor version byte.
    pub minor: u8,
    /// Build / patch version byte.
    pub build: u8,
}

impl SlippiVersion {
    /// Default Slippi recording version emitted by [`crate::SlpWriter`] (`3.17.0`).
    pub const DEFAULT_WRITER: Self = Self {
        major: 3,
        minor: 17,
        build: 0,
    };
}

impl Default for SlippiVersion {
    fn default() -> Self {
        Self::DEFAULT_WRITER
    }
}

impl fmt::Display for SlippiVersion {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}.{}.{}", self.major, self.minor, self.build)
    }
}

/// Per-port display metadata from the Game Start (`0x36`) event.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerStartInfo {
    /// In-game nametag decoded from Shift-JIS/ASCII (up to 8 characters).
    pub nametag: String,
    /// Slippi Online netplay display name (v3.9+).
    pub display_name: String,
    /// Slippi Online connect code, e.g. `"ABCD#123"` (v3.9+).
    pub connect_code: String,
    /// Slippi user ID (v3.11+).
    pub slippi_uid: String,
}

/// Game Start (`0x36`) header and match configuration.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GameStart {
    /// Slippi specification version that recorded this replay.
    pub version: SlippiVersion,
    /// Decoded `0x138`-byte console `StartMeleeData` block.
    pub game_info: GameInfo,
    /// Exact raw `0x138`-byte console `StartMeleeData` block as stored in the replay.
    #[cfg_attr(feature = "serde", serde(with = "serde_raw_game_info"))]
    pub raw_game_info: [u8; GAME_INFO_SIZE],
    /// Initial RNG seed at match start.
    pub random_seed: u32,
    /// Per-port UCF toggles (`[dashback, shield_drop]`, v1.0+).
    pub ucf_toggles: [[u32; 2]; MAX_PORTS],
    /// Per-port nametags, display names, connect codes, and UIDs.
    pub players: [PlayerStartInfo; MAX_PORTS],
    /// Whether the replay was recorded on PAL (v1.5+).
    pub is_pal: bool,
    /// Whether Pokémon Stadium transformations were frozen (v2.0+).
    pub is_frozen_ps: bool,
    /// Melee minor scene ID at match start (v3.7+).
    pub minor_scene: u8,
    /// Melee major scene ID at match start (`8` = Slippi Online; v3.7+).
    pub major_scene: u8,
    /// Console language (`0` = Japanese, `1` = English; v3.12+).
    pub language: u8,
    /// Slippi Online match identifier (v3.14+).
    pub match_id: String,
    /// Game index within a set/session (v3.14+).
    pub game_number: u32,
    /// Tiebreaker index within a game (v3.14+).
    pub tiebreaker_number: u32,
}

impl Default for GameStart {
    fn default() -> Self {
        let game_info = GameInfo::default();
        let raw_game_info = game_info.to_bytes();
        Self {
            version: SlippiVersion::DEFAULT_WRITER,
            game_info,
            raw_game_info,
            random_seed: 0,
            ucf_toggles: [[1, 1]; MAX_PORTS],
            players: std::array::from_fn(|_| PlayerStartInfo::default()),
            is_pal: false,
            is_frozen_ps: false,
            minor_scene: 2,
            major_scene: 2,
            language: 1,
            match_id: String::new(),
            game_number: 0,
            tiebreaker_number: 0,
        }
    }
}

impl GameStart {
    /// Returns `true` if recorded in Slippi Online (`major_scene == 8`).
    #[must_use]
    pub const fn is_online(&self) -> bool {
        self.major_scene == 8
    }

    /// Re-encodes [`Self::game_info`] into [`Self::raw_game_info`].
    pub fn sync_raw_game_info(&mut self) {
        self.game_info.encode(&mut self.raw_game_info);
    }
}

/// Frame Start (`0x3A`) snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FrameStart {
    /// RNG seed at the start of the frame.
    pub random_seed: u32,
    /// Scene frame counter (v3.10+).
    pub scene_frame_counter: Option<u32>,
}

/// Pre-Frame Update (`0x37`) inputs and fighter snapshot.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PreFrame {
    /// RNG seed when this fighter's pre-frame ran.
    pub random_seed: u32,
    /// Action state ID (`motion_id`).
    pub action_state: u16,
    /// X position.
    pub x: f32,
    /// Y position.
    pub y: f32,
    /// Facing direction (`-1.0` left, `1.0` right).
    pub facing: f32,
    /// Processed main stick X (`-1.0..=1.0`).
    pub joystick_x: f32,
    /// Processed main stick Y (`-1.0..=1.0`).
    pub joystick_y: f32,
    /// Processed C-stick X (`-1.0..=1.0`).
    pub cstick_x: f32,
    /// Processed C-stick Y (`-1.0..=1.0`).
    pub cstick_y: f32,
    /// Processed analog trigger value.
    pub trigger: f32,
    /// Processed button bitmask (`u32`).
    pub processed_buttons: u32,
    /// Physical GameCube controller button bitmask (`u16`).
    pub physical_buttons: u16,
    /// Physical left trigger analog value (`0.0..=1.0`).
    pub physical_l: f32,
    /// Physical right trigger analog value (`0.0..=1.0`).
    pub physical_r: f32,
    /// Raw main stick X byte from pad queue (v1.2+).
    pub raw_analog_x: Option<i8>,
    /// Fighter damage percent before frame runs (v1.4+).
    pub percent: Option<f32>,
    /// Raw main stick Y byte from pad queue (v3.15+).
    pub raw_analog_y: Option<i8>,
    /// Raw C-stick X byte from pad queue (v3.17+).
    pub raw_cstick_x: Option<i8>,
    /// Raw C-stick Y byte from pad queue (v3.17+).
    pub raw_cstick_y: Option<i8>,
}

/// Post-frame velocity components (Slippi v3.5+).
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PostFrameVelocities {
    /// Self-induced air X velocity.
    pub air_x: f32,
    /// Self-induced Y velocity.
    pub y: f32,
    /// Attack-based knockback X velocity.
    pub knockback_x: f32,
    /// Attack-based knockback Y velocity.
    pub knockback_y: f32,
    /// Self-induced ground X velocity.
    pub ground_x: f32,
}

/// Post-Frame Update (`0x38`) fighter state after the frame completes.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PostFrame {
    /// Internal character ID (e.g. Sheik/Zelda distinct).
    pub internal_character_id: u8,
    /// Action state ID (`motion_id`).
    pub action_state: u16,
    /// X position.
    pub x: f32,
    /// Y position.
    pub y: f32,
    /// Facing direction (`-1.0` left, `1.0` right).
    pub facing: f32,
    /// Current damage percent.
    pub percent: f32,
    /// Remaining shield health.
    pub shield_size: f32,
    /// Last attack ID landed on this fighter.
    pub last_attack_landed: u8,
    /// Current combo count.
    pub combo_count: u8,
    /// Player port who last hit this fighter.
    pub last_hit_by: u8,
    /// Remaining stock count.
    pub stocks_remaining: u8,
    /// Current action state animation frame (v0.2+).
    pub action_state_frame: Option<f32>,
    /// Five fighter state bitflag bytes (v2.0+).
    pub state_bitflags: Option<[u8; 5]>,
    /// Misc action-state float (hitstun frames left when hitstun bit is set; v2.0+).
    pub misc_as: Option<f32>,
    /// Whether the fighter is airborne (`true`) or grounded (`false`) (v2.0+).
    pub is_airborne: Option<bool>,
    /// Last ground/platform line ID touched (v2.0+).
    pub last_ground_id: Option<u16>,
    /// Remaining jumps (v2.0+).
    pub jumps_remaining: Option<u8>,
    /// L-cancel status (`0` = none, `1` = success, `2` = failed; v2.0+).
    pub l_cancel_status: Option<u8>,
    /// Hurtbox collision state (`0` = vulnerable, `1` = invulnerable, `2` = intangible; v2.1+).
    pub hurtbox_collision_state: Option<u8>,
    /// Fighter velocity components (v3.5+).
    pub velocities: Option<PostFrameVelocities>,
    /// Remaining hitlag frames (v3.8+).
    pub hitlag_remaining: Option<f32>,
    /// Current animation index (v3.11+).
    pub animation_index: Option<u32>,
    /// Attack instance ID that last hit this fighter (v3.16+).
    pub instance_hit_by: Option<u16>,
    /// Current attack instance ID (v3.16+).
    pub instance_id: Option<u16>,
}

/// Fountain of Dreams (`0x3F`) moving platform heights for a frame.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FodPlatforms {
    /// Right platform height (`platform == 0`), if known for this frame.
    pub right: Option<f32>,
    /// Left platform height (`platform == 1`), if known for this frame.
    pub left: Option<f32>,
}

/// Pokémon Stadium (`0x41`) transformation state for a frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct StadiumTransformation {
    /// Transformation lifecycle step / event ID (`grStadium` `xDC`).
    pub event: u16,
    /// Transformation kind (`5` = neutral, etc.; `grStadium` `xDE`).
    pub transformation_type: u16,
}

impl Default for StadiumTransformation {
    fn default() -> Self {
        Self {
            event: 0,
            transformation_type: 5,
        }
    }
}

/// Complete per-frame replay data (indexed from [`FIRST_FRAME`] = `-123`).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Frame {
    /// Signed Slippi frame number (`-123`, `-122`, ..., `0`, `1`, ...).
    pub index: i32,
    /// Frame Start (`0x3A`) RNG seed and scene counter, if recorded.
    pub start: Option<FrameStart>,
    /// Pre-frame updates indexed by `[port][is_follower]` (`0` = leader, `1` = follower/Nana).
    pub pre: [[Option<PreFrame>; 2]; MAX_PORTS],
    /// Post-frame updates indexed by `[port][is_follower]` (`0` = leader, `1` = follower/Nana).
    pub post: [[Option<PostFrame>; 2]; MAX_PORTS],
    /// Fountain of Dreams platform heights (`0x3F`).
    pub fod: FodPlatforms,
    /// Pokémon Stadium transformation state (`0x41`).
    pub stadium: Option<StadiumTransformation>,
    /// Dream Land Whispy wind direction (`0x40`).
    pub whispy_direction: Option<u8>,
    /// Latest finalized rollback frame from Frame Bookend (`0x3C`).
    pub latest_finalized_frame: Option<i32>,
}

impl Frame {
    /// Creates an empty frame at signed frame number `index`.
    #[must_use]
    pub fn empty(index: i32) -> Self {
        Self {
            index,
            start: None,
            pre: [[None; 2]; MAX_PORTS],
            post: [[None; 2]; MAX_PORTS],
            fod: FodPlatforms::default(),
            stadium: None,
            whispy_direction: None,
            latest_finalized_frame: None,
        }
    }

    /// Returns `true` if at least one primary fighter port has a post-frame update.
    #[must_use]
    pub fn has_any_post_frame(&self) -> bool {
        self.post.iter().any(|slot| slot[0].is_some() || slot[1].is_some())
    }
}

/// Game End (`0x39`) summary.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GameEnd {
    /// End method (`0` = unresolved, `1` = time, `2` = game/stocks, `3` = resolved, `7` = no contest/LRA-Start).
    pub end_method: u8,
    /// Port index (`0..=3`) that triggered LRA-Start, or `-1` if none (v2.0+).
    pub lras_initiator: Option<i8>,
    /// Per-port placements (`0` = 1st, `1` = 2nd, ..., `-1` = not playing; v3.13+).
    pub placements: Option<[i8; MAX_PORTS]>,
}

/// Per-player UBJSON `metadata.players.<port>` summary.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerMetadata {
    /// Pairs of `(internal_character_id, frame_count)`.
    pub characters: Vec<(u8, u32)>,
    /// Netplay display name from UBJSON metadata, if present.
    pub netplay_name: Option<String>,
    /// Netplay connect code from UBJSON metadata, if present.
    pub connect_code: Option<String>,
}

/// Optional UBJSON `metadata` section at the end of a `.slp` file.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct ReplayMetadata {
    /// ISO-8601 timestamp string (`startAt`).
    pub start_at: Option<String>,
    /// Last recorded frame index (`lastFrame`).
    pub last_frame: Option<i32>,
    /// Recording host string (`playedOn`, e.g. `"dolphin"`, `"nintendont"`, `"network"`).
    pub played_on: Option<String>,
    /// Console nickname (`consoleNick`), if recorded.
    pub console_nick: Option<String>,
    /// Per-port metadata entries (`"0"`..`"3"`).
    pub players: [Option<PlayerMetadata>; MAX_PORTS],
}

/// Parsed *Super Smash Bros. Melee* replay.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct Replay {
    /// Source replay format.
    pub format: ReplayFormat,
    /// Game Start (`0x36`) configuration and player metadata.
    pub start: GameStart,
    /// Chronological frames indexed by `(frame_number - FIRST_FRAME) as usize`.
    pub frames: Vec<Frame>,
    /// Game End (`0x39`) summary, if present.
    pub end: Option<GameEnd>,
    /// Raw assembled Gecko codelist bytes (from `0x10`/`0x3D` events).
    pub gecko_codes: Vec<u8>,
    /// Optional container metadata (UBJSON `metadata` in `.slp`).
    pub metadata: Option<ReplayMetadata>,
}

impl Replay {
    /// Returns the number of parsed frames.
    #[must_use]
    pub fn frame_count(&self) -> usize {
        self.frames.len()
    }

    /// Looks up a frame by signed Slippi frame number (starting at [`FIRST_FRAME`] = `-123`).
    #[must_use]
    pub fn frame(&self, frame_number: i32) -> Option<&Frame> {
        let idx = frame_number.checked_sub(FIRST_FRAME)?;
        if idx < 0 {
            return None;
        }
        self.frames.get(idx as usize)
    }

    /// Returns the first signed frame number present, if any.
    #[must_use]
    pub fn first_frame_number(&self) -> Option<i32> {
        self.frames.first().map(|f| f.index)
    }

    /// Returns the last signed frame number present, if any.
    #[must_use]
    pub fn last_frame_number(&self) -> Option<i32> {
        self.frames.last().map(|f| f.index)
    }

    /// Returns a zero-copy view of the replay's embedded Gecko codelist.
    #[must_use]
    pub fn gecko_list(&self) -> GeckoCodeList<'_> {
        GeckoCodeList::new(&self.gecko_codes)
    }

    /// Iterates over every Gecko code embedded in this replay.
    #[must_use]
    pub fn gecko_codes_iter(&self) -> GeckoIter<'_> {
        self.gecko_list().iter()
    }

    /// Returns `true` if the replay's Gecko codelist contains a 32-bit write (`04`/`05`) at `address`.
    #[must_use]
    pub fn gecko_has_write(&self, address: u32) -> bool {
        self.gecko_list().has_write(address)
    }
}

#[cfg(feature = "serde")]
mod serde_raw_game_info {
    use serde::{Deserialize, Deserializer, Serializer, de::Error};

    use crate::game_info::GAME_INFO_SIZE;

    pub fn serialize<S>(bytes: &[u8; GAME_INFO_SIZE], serializer: S) -> Result<S::Ok, S::Error>
    where
        S: Serializer,
    {
        serializer.serialize_bytes(bytes)
    }

    pub fn deserialize<'de, D>(deserializer: D) -> Result<[u8; GAME_INFO_SIZE], D::Error>
    where
        D: Deserializer<'de>,
    {
        let vec = Vec::<u8>::deserialize(deserializer)?;
        vec.try_into()
            .map_err(|v: Vec<u8>| D::Error::invalid_length(v.len(), &"312 bytes"))
    }
}
