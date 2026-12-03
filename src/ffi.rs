//! C99 / C++17 FFI implementation for `melee-replay`.
//!
//! Enabled via the opt-in `c-api` feature. Pure C/C++ hosts link the prebuilt
//! `melee-replay-c` (`bindings/c`) static/shared library; Rust-bundling hosts
//! can enable `features = ["c-api"]` and invoke [`crate::export_c_api!`] in
//! their staticlib crate so all `melee_replay_*` and `melee_slp_writer_*`
//! symbols are exported cleanly with zero boilerplate.
//!
//! All boolean flags use explicit `u8` (`0` = false, non-zero = true) rather
//! than C `bool` so hosts compiled with `-Dbool=int` (such as Melee decomp
//! ports) never hit ABI mismatches. Every FFI entry point is guarded with
//! [`std::panic::catch_unwind`].

use std::ffi::{CStr, c_char};
use std::fs::File;
use std::io::BufWriter;
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::ptr;
use std::slice;

use crate::{
    GAME_INFO_SIZE, GameEnd, GameInfo, GameStart, MAX_PORTS, PostFrame, PostFrameVelocities, PreFrame, Replay,
    ReplayFormat, ReplayMetadata, SlippiVersion, SlpWriter, detect_format, parse_replay, parse_replay_file,
};

/// Canonical C99/C++17 header (`include/melee_replay.h`) bundled in the crate
/// tarball so C/C++ and Rust-bundling hosts can emit or include it directly.
pub const C_HEADER: &str = include_str!("../include/melee_replay.h");

/// Status code: operation succeeded.
pub const MELEE_REPLAY_OK: i32 = 0;
/// Status code: required pointer argument was NULL.
pub const MELEE_REPLAY_ERR_NULL: i32 = -1;
/// Status code: unsupported or unrecognized replay format.
pub const MELEE_REPLAY_ERR_FORMAT: i32 = -2;
/// Status code: malformed replay data.
pub const MELEE_REPLAY_ERR_PARSE: i32 = -3;
/// Status code: I/O failure.
pub const MELEE_REPLAY_ERR_IO: i32 = -4;
/// Status code: index or port argument out of range.
pub const MELEE_REPLAY_ERR_RANGE: i32 = -5;
/// Status code: invalid streaming writer state.
pub const MELEE_REPLAY_ERR_STATE: i32 = -6;
/// Status code: unexpected panic caught across FFI boundary.
pub const MELEE_REPLAY_ERR_PANIC: i32 = -99;

/// Format code: unknown / unrecognized.
pub const MELEE_REPLAY_FORMAT_UNKNOWN: u8 = 0;
/// Format code: Slippi `.slp`.
pub const MELEE_REPLAY_FORMAT_SLP: u8 = 1;

/// Opaque C handle wrapping a parsed [`Replay`].
pub struct MeleeReplay {
    inner: Replay,
}

/// Opaque C handle wrapping a file-backed [`SlpWriter`].
pub struct MeleeSlpWriter {
    inner: Option<SlpWriter<BufWriter<File>>>,
}

/// C-compatible replay header summary.
#[repr(C)]
pub struct MeleeReplayHeader {
    /// Format identifier (`MELEE_REPLAY_FORMAT_*`).
    pub format: u8,
    /// Slippi major version.
    pub version_major: u8,
    /// Slippi minor version.
    pub version_minor: u8,
    /// Slippi build version.
    pub version_build: u8,
    /// Initial RNG seed.
    pub start_seed: u32,
    /// External stage ID (`stkind`).
    pub stage_id: u16,
    /// Non-zero if recorded on PAL.
    pub is_pal: u8,
    /// Non-zero if Pokémon Stadium was frozen.
    pub is_frozen_ps: u8,
    /// Minor scene ID at match start.
    pub minor_scene: u8,
    /// Major scene ID at match start.
    pub major_scene: u8,
    /// Non-zero if recorded in Slippi Online (`major_scene == 8`).
    pub is_online: u8,
    /// Non-zero if teams mode is enabled.
    pub is_teams: u8,
    /// Non-zero if a `0x39` Game End event was present.
    pub has_game_end: u8,
    /// Game end method byte (`0` if `has_game_end == 0`).
    pub end_method: u8,
    /// LRA-Start initiator port (`-1` if none).
    pub lras_initiator: i8,
    /// Active player count across ports 0..4.
    pub active_players: u8,
    /// Number of parsed frames.
    pub frame_count: u32,
    /// First signed frame index (`-123` when non-empty, `0` if empty).
    pub first_frame: i32,
    /// Last signed frame index (`0` if empty).
    pub last_frame: i32,
}

/// C-compatible per-port player info.
#[repr(C)]
pub struct MeleeReplayPlayerInfo {
    /// Controller port (`0..=3`).
    pub port: u8,
    /// Slot type (`0` = human, `1` = cpu, `2` = demo, `3` = empty).
    pub slot_type: u8,
    /// External CSS character ID.
    pub character_id: u8,
    /// Starting stock count.
    pub stocks: u8,
    /// Costume index.
    pub costume: u8,
    /// Team index.
    pub team: u8,
    /// CPU level.
    pub cpu_level: u8,
    /// Non-zero when `slot_type != 3`.
    pub is_active: u8,
    /// NUL-terminated UTF-8 nametag.
    pub nametag: [c_char; 64],
    /// NUL-terminated UTF-8 display name.
    pub display_name: [c_char; 128],
    /// NUL-terminated UTF-8 connect code.
    pub connect_code: [c_char; 32],
    /// NUL-terminated UTF-8 Slippi UID.
    pub slippi_uid: [c_char; 64],
}

/// C-compatible frame-level RNG and stage state.
#[repr(C)]
pub struct MeleeReplayStageFrame {
    /// Signed Slippi frame number.
    pub frame: i32,
    /// Non-zero when `random_seed` is valid.
    pub has_seed: u8,
    /// Frame Start RNG seed.
    pub random_seed: u32,
    /// Non-zero when `scene_frame_counter` is valid.
    pub has_scene_frame: u8,
    /// Scene frame counter.
    pub scene_frame_counter: u32,
    /// Non-zero when `fod_right` is valid.
    pub has_fod_right: u8,
    /// Non-zero when `fod_left` is valid.
    pub has_fod_left: u8,
    /// Fountain of Dreams right platform height.
    pub fod_right: f32,
    /// Fountain of Dreams left platform height.
    pub fod_left: f32,
    /// Non-zero when Pokémon Stadium transformation state is valid.
    pub has_stadium: u8,
    /// Pokémon Stadium event ID.
    pub stadium_event: u16,
    /// Pokémon Stadium transformation type.
    pub stadium_type: u16,
    /// Non-zero when `whispy_direction` is valid.
    pub has_whispy: u8,
    /// Dream Land Whispy wind direction.
    pub whispy_direction: u8,
}

/// C-compatible pre-frame snapshot (`0x37`).
#[repr(C)]
pub struct MeleeReplayPreFrame {
    /// Non-zero if this pre-frame entry exists.
    pub present: u8,
    /// Non-zero if `raw_x` was explicitly recorded.
    pub has_raw_x: u8,
    /// Non-zero if `raw_y` was explicitly recorded.
    pub has_raw_y: u8,
    /// Non-zero if `raw_cx` / `raw_cy` were explicitly recorded.
    pub has_raw_c: u8,
    /// Non-zero if `percent` was explicitly recorded.
    pub has_percent: u8,
    /// Raw main stick X.
    pub raw_x: i8,
    /// Raw main stick Y.
    pub raw_y: i8,
    /// Raw C-stick X.
    pub raw_cx: i8,
    /// Raw C-stick Y.
    pub raw_cy: i8,
    /// Action state ID.
    pub action_state: u16,
    /// Physical button bitmask.
    pub physical_buttons: u16,
    /// Processed button bitmask.
    pub processed_buttons: u32,
    /// RNG seed.
    pub random_seed: u32,
    /// X position.
    pub x: f32,
    /// Y position.
    pub y: f32,
    /// Facing direction.
    pub facing: f32,
    /// Processed main stick X.
    pub joystick_x: f32,
    /// Processed main stick Y.
    pub joystick_y: f32,
    /// Processed C-stick X.
    pub cstick_x: f32,
    /// Processed C-stick Y.
    pub cstick_y: f32,
    /// Processed analog trigger.
    pub trigger: f32,
    /// Physical left trigger.
    pub physical_l: f32,
    /// Physical right trigger.
    pub physical_r: f32,
    /// Pre-frame damage percent.
    pub percent: f32,
}

/// C-compatible post-frame snapshot (`0x38`).
#[repr(C)]
pub struct MeleeReplayPostFrame {
    /// Non-zero if this post-frame entry exists.
    pub present: u8,
    /// Non-zero if `action_state_frame` is populated.
    pub has_anim: u8,
    /// Non-zero if bitflags/airborne/jumps/l-cancel/hurtbox are populated.
    pub has_flags: u8,
    /// Non-zero if velocity fields are populated.
    pub has_speeds: u8,
    /// Non-zero if `hitlag` is populated.
    pub has_hitlag: u8,
    /// Internal character ID.
    pub internal_character_id: u8,
    /// Remaining stocks.
    pub stocks: u8,
    /// Non-zero when airborne.
    pub airborne: u8,
    /// Remaining jumps.
    pub jumps: u8,
    /// Last attack ID landed on this fighter.
    pub last_attack_landed: u8,
    /// Combo counter.
    pub combo_count: u8,
    /// Port that last hit this fighter.
    pub last_hit_by: u8,
    /// L-cancel status.
    pub l_cancel_status: u8,
    /// Hurtbox collision state.
    pub hurtbox_collision_state: u8,
    /// Action state ID.
    pub action_state: u16,
    /// Last ground ID.
    pub last_ground_id: u16,
    /// Five fighter state bitflag bytes.
    pub state_bitflags: [u8; 5],
    /// X position.
    pub x: f32,
    /// Y position.
    pub y: f32,
    /// Facing direction.
    pub facing: f32,
    /// Damage percent.
    pub percent: f32,
    /// Remaining shield size.
    pub shield_size: f32,
    /// Action state animation frame.
    pub action_state_frame: f32,
    /// Misc action-state float (hitstun frames left when in hitstun).
    pub misc_as: f32,
    /// Self-induced air X velocity.
    pub air_vx: f32,
    /// Self-induced Y velocity.
    pub vy: f32,
    /// Knockback X velocity.
    pub kb_vx: f32,
    /// Knockback Y velocity.
    pub kb_vy: f32,
    /// Self-induced ground X velocity.
    pub ground_vx: f32,
    /// Remaining hitlag frames.
    pub hitlag: f32,
}

fn copy_cstr<const N: usize>(src: &str, dst: &mut [c_char; N]) {
    dst.fill(0);
    if N == 0 {
        return;
    }
    let bytes = src.as_bytes();
    let mut len = bytes.len().min(N - 1);
    while len > 0 && !src.is_char_boundary(len) {
        len -= 1;
    }
    for (i, &b) in bytes[..len].iter().enumerate() {
        dst[i] = b as c_char;
    }
}

unsafe fn opt_cstr(ptr: *const c_char) -> Option<String> {
    if ptr.is_null() {
        return None;
    }
    let s = unsafe { CStr::from_ptr(ptr) }.to_str().ok()?;
    if s.is_empty() { None } else { Some(s.to_owned()) }
}

/// Sniffs a replay buffer and returns its format code (`MELEE_REPLAY_FORMAT_*`).
///
/// # Safety
/// If `len > 0`, `data` must be valid for reads of `len` bytes.
pub unsafe extern "C" fn replay_detect_format(data: *const u8, len: usize) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        if data.is_null() || len == 0 {
            return MELEE_REPLAY_FORMAT_UNKNOWN;
        }
        let bytes = unsafe { slice::from_raw_parts(data, len) };
        match detect_format(bytes) {
            Some(ReplayFormat::Slp) => MELEE_REPLAY_FORMAT_SLP,
            None => MELEE_REPLAY_FORMAT_UNKNOWN,
        }
    }))
    .unwrap_or(MELEE_REPLAY_FORMAT_UNKNOWN)
}

/// Parses a replay from memory. Returns `NULL` on error.
///
/// # Safety
/// If `len > 0`, `data` must be valid for reads of `len` bytes.
pub unsafe extern "C" fn replay_parse_bytes(data: *const u8, len: usize) -> *mut MeleeReplay {
    catch_unwind(AssertUnwindSafe(|| {
        if data.is_null() || len == 0 {
            return ptr::null_mut();
        }
        let bytes = unsafe { slice::from_raw_parts(data, len) };
        match parse_replay(bytes) {
            Ok(inner) => Box::into_raw(Box::new(MeleeReplay { inner })),
            Err(_) => ptr::null_mut(),
        }
    }))
    .unwrap_or(ptr::null_mut())
}

/// Parses a replay from a UTF-8 filesystem path. Returns `NULL` on error.
///
/// # Safety
/// `path` must be NULL or a valid NUL-terminated UTF-8 C string.
pub unsafe extern "C" fn replay_parse_file(path: *const c_char) -> *mut MeleeReplay {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(path_str) = (unsafe { opt_cstr(path) }) else {
            return ptr::null_mut();
        };
        match parse_replay_file(path_str) {
            Ok(inner) => Box::into_raw(Box::new(MeleeReplay { inner })),
            Err(_) => ptr::null_mut(),
        }
    }))
    .unwrap_or(ptr::null_mut())
}

/// Frees a [`MeleeReplay`] handle (safe to call with `NULL`).
///
/// # Safety
/// `replay` must be NULL or a pointer previously returned by [`replay_parse_bytes`]
/// or [`replay_parse_file`] that has not already been freed.
pub unsafe extern "C" fn replay_free(replay: *mut MeleeReplay) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !replay.is_null() {
            drop(unsafe { Box::from_raw(replay) });
        }
    }));
}

/// Populates `out` with the replay's header summary.
///
/// # Safety
/// `replay` and `out` must be valid pointers (or NULL, which returns `MELEE_REPLAY_ERR_NULL`).
pub unsafe extern "C" fn replay_get_header(replay: *const MeleeReplay, out: *mut MeleeReplayHeader) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(r), Some(dst)) = (unsafe { replay.as_ref() }, unsafe { out.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let rep = &r.inner;
        let fmt = match rep.format {
            ReplayFormat::Slp => MELEE_REPLAY_FORMAT_SLP,
        };
        let (has_game_end, end_method, lras_initiator) = match rep.end {
            Some(end) => (1u8, end.end_method, end.lras_initiator.unwrap_or(-1)),
            None => (0u8, 0u8, -1i8),
        };
        *dst = MeleeReplayHeader {
            format: fmt,
            version_major: rep.start.version.major,
            version_minor: rep.start.version.minor,
            version_build: rep.start.version.build,
            start_seed: rep.start.random_seed,
            stage_id: rep.start.game_info.stage_id,
            is_pal: u8::from(rep.start.is_pal),
            is_frozen_ps: u8::from(rep.start.is_frozen_ps),
            minor_scene: rep.start.minor_scene,
            major_scene: rep.start.major_scene,
            is_online: u8::from(rep.start.is_online()),
            is_teams: u8::from(rep.start.game_info.is_teams),
            has_game_end,
            end_method,
            lras_initiator,
            active_players: rep.start.game_info.active_port_count() as u8,
            frame_count: u32::try_from(rep.frames.len()).unwrap_or(u32::MAX),
            first_frame: rep.first_frame_number().unwrap_or(0),
            last_frame: rep.last_frame_number().unwrap_or(0),
        };
        MELEE_REPLAY_OK
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Copies the raw `0x138`-byte console `StartMeleeData` block into `out_312`.
///
/// # Safety
/// `out_312` must point to at least [`GAME_INFO_SIZE`] (312) writable bytes.
pub unsafe extern "C" fn replay_get_raw_game_info(replay: *const MeleeReplay, out_312: *mut u8) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(r) = (unsafe { replay.as_ref() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        if out_312.is_null() {
            return MELEE_REPLAY_ERR_NULL;
        }
        let dst = unsafe { slice::from_raw_parts_mut(out_312, GAME_INFO_SIZE) };
        dst.copy_from_slice(&r.inner.start.raw_game_info);
        MELEE_REPLAY_OK
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Populates `out` for controller `port` (`0..=3`).
///
/// # Safety
/// `replay` and `out` must be valid pointers (or NULL).
pub unsafe extern "C" fn replay_get_player_info(
    replay: *const MeleeReplay,
    port: u8,
    out: *mut MeleeReplayPlayerInfo,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(r), Some(dst)) = (unsafe { replay.as_ref() }, unsafe { out.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let p_idx = usize::from(port);
        if p_idx >= MAX_PORTS {
            return MELEE_REPLAY_ERR_RANGE;
        }
        let init = &r.inner.start.game_info.players[p_idx];
        let info = &r.inner.start.players[p_idx];
        *dst = MeleeReplayPlayerInfo {
            port,
            slot_type: init.slot_type,
            character_id: init.character_id,
            stocks: init.stocks,
            costume: init.costume,
            team: init.team,
            cpu_level: init.cpu_level,
            is_active: u8::from(init.is_active()),
            nametag: [0; 64],
            display_name: [0; 128],
            connect_code: [0; 32],
            slippi_uid: [0; 64],
        };
        copy_cstr(&info.nametag, &mut dst.nametag);
        copy_cstr(&info.display_name, &mut dst.display_name);
        copy_cstr(&info.connect_code, &mut dst.connect_code);
        copy_cstr(&info.slippi_uid, &mut dst.slippi_uid);
        MELEE_REPLAY_OK
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Returns the number of parsed frames (`0` if `replay` is `NULL`).
///
/// # Safety
/// `replay` must be NULL or a valid [`MeleeReplay`] pointer.
pub unsafe extern "C" fn replay_frame_count(replay: *const MeleeReplay) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        unsafe { replay.as_ref() }.map_or(0, |r| r.inner.frame_count())
    }))
    .unwrap_or(0)
}

/// Populates `out` with frame-level RNG and stage state at 0-based `frame_index`.
///
/// # Safety
/// `replay` and `out` must be valid pointers (or NULL).
pub unsafe extern "C" fn replay_get_stage_frame(
    replay: *const MeleeReplay,
    frame_index: usize,
    out: *mut MeleeReplayStageFrame,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(r), Some(dst)) = (unsafe { replay.as_ref() }, unsafe { out.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let Some(f) = r.inner.frames.get(frame_index) else {
            return MELEE_REPLAY_ERR_RANGE;
        };
        let (has_seed, random_seed, has_scene_frame, scene_frame_counter) = match f.start {
            Some(s) => (
                1u8,
                s.random_seed,
                u8::from(s.scene_frame_counter.is_some()),
                s.scene_frame_counter.unwrap_or(0),
            ),
            None => (0, 0, 0, 0),
        };
        let (has_stadium, stadium_event, stadium_type) = match f.stadium {
            Some(ps) => (1u8, ps.event, ps.transformation_type),
            None => (0, 0, 0),
        };
        *dst = MeleeReplayStageFrame {
            frame: f.index,
            has_seed,
            random_seed,
            has_scene_frame,
            scene_frame_counter,
            has_fod_right: u8::from(f.fod.right.is_some()),
            has_fod_left: u8::from(f.fod.left.is_some()),
            fod_right: f.fod.right.unwrap_or(0.0),
            fod_left: f.fod.left.unwrap_or(0.0),
            has_stadium,
            stadium_event,
            stadium_type,
            has_whispy: u8::from(f.whispy_direction.is_some()),
            whispy_direction: f.whispy_direction.unwrap_or(0),
        };
        MELEE_REPLAY_OK
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Populates `out` with the pre-frame update at `(frame_index, port, is_follower)`.
///
/// # Safety
/// `replay` and `out` must be valid pointers (or NULL).
pub unsafe extern "C" fn replay_get_pre_frame(
    replay: *const MeleeReplay,
    frame_index: usize,
    port: u8,
    is_follower: u8,
    out: *mut MeleeReplayPreFrame,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(r), Some(dst)) = (unsafe { replay.as_ref() }, unsafe { out.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let p_idx = usize::from(port);
        if p_idx >= MAX_PORTS {
            return MELEE_REPLAY_ERR_RANGE;
        }
        let Some(f) = r.inner.frames.get(frame_index) else {
            return MELEE_REPLAY_ERR_RANGE;
        };
        let follower = usize::from(is_follower != 0);
        match f.pre[p_idx][follower] {
            None => {
                *dst = MeleeReplayPreFrame {
                    present: 0,
                    has_raw_x: 0,
                    has_raw_y: 0,
                    has_raw_c: 0,
                    has_percent: 0,
                    raw_x: 0,
                    raw_y: 0,
                    raw_cx: 0,
                    raw_cy: 0,
                    action_state: 0,
                    physical_buttons: 0,
                    processed_buttons: 0,
                    random_seed: 0,
                    x: 0.0,
                    y: 0.0,
                    facing: 0.0,
                    joystick_x: 0.0,
                    joystick_y: 0.0,
                    cstick_x: 0.0,
                    cstick_y: 0.0,
                    trigger: 0.0,
                    physical_l: 0.0,
                    physical_r: 0.0,
                    percent: 0.0,
                };
            }
            Some(p) => {
                *dst = MeleeReplayPreFrame {
                    present: 1,
                    has_raw_x: u8::from(p.raw_analog_x.is_some()),
                    has_raw_y: u8::from(p.raw_analog_y.is_some()),
                    has_raw_c: u8::from(p.raw_cstick_x.is_some() && p.raw_cstick_y.is_some()),
                    has_percent: u8::from(p.percent.is_some()),
                    raw_x: p.raw_analog_x.unwrap_or(0),
                    raw_y: p.raw_analog_y.unwrap_or(0),
                    raw_cx: p.raw_cstick_x.unwrap_or(0),
                    raw_cy: p.raw_cstick_y.unwrap_or(0),
                    action_state: p.action_state,
                    physical_buttons: p.physical_buttons,
                    processed_buttons: p.processed_buttons,
                    random_seed: p.random_seed,
                    x: p.x,
                    y: p.y,
                    facing: p.facing,
                    joystick_x: p.joystick_x,
                    joystick_y: p.joystick_y,
                    cstick_x: p.cstick_x,
                    cstick_y: p.cstick_y,
                    trigger: p.trigger,
                    physical_l: p.physical_l,
                    physical_r: p.physical_r,
                    percent: p.percent.unwrap_or(0.0),
                };
            }
        }
        MELEE_REPLAY_OK
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Populates `out` with the post-frame update at `(frame_index, port, is_follower)`.
///
/// # Safety
/// `replay` and `out` must be valid pointers (or NULL).
pub unsafe extern "C" fn replay_get_post_frame(
    replay: *const MeleeReplay,
    frame_index: usize,
    port: u8,
    is_follower: u8,
    out: *mut MeleeReplayPostFrame,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(r), Some(dst)) = (unsafe { replay.as_ref() }, unsafe { out.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let p_idx = usize::from(port);
        if p_idx >= MAX_PORTS {
            return MELEE_REPLAY_ERR_RANGE;
        }
        let Some(f) = r.inner.frames.get(frame_index) else {
            return MELEE_REPLAY_ERR_RANGE;
        };
        let follower = usize::from(is_follower != 0);
        match f.post[p_idx][follower] {
            None => {
                *dst = MeleeReplayPostFrame {
                    present: 0,
                    has_anim: 0,
                    has_flags: 0,
                    has_speeds: 0,
                    has_hitlag: 0,
                    internal_character_id: 0,
                    stocks: 0,
                    airborne: 0,
                    jumps: 0,
                    last_attack_landed: 0,
                    combo_count: 0,
                    last_hit_by: 0,
                    l_cancel_status: 0,
                    hurtbox_collision_state: 0,
                    action_state: 0,
                    last_ground_id: 0,
                    state_bitflags: [0; 5],
                    x: 0.0,
                    y: 0.0,
                    facing: 0.0,
                    percent: 0.0,
                    shield_size: 0.0,
                    action_state_frame: 0.0,
                    misc_as: 0.0,
                    air_vx: 0.0,
                    vy: 0.0,
                    kb_vx: 0.0,
                    kb_vy: 0.0,
                    ground_vx: 0.0,
                    hitlag: 0.0,
                };
            }
            Some(p) => {
                let vel = p.velocities.unwrap_or_default();
                *dst = MeleeReplayPostFrame {
                    present: 1,
                    has_anim: u8::from(p.action_state_frame.is_some()),
                    has_flags: u8::from(p.is_airborne.is_some()),
                    has_speeds: u8::from(p.velocities.is_some()),
                    has_hitlag: u8::from(p.hitlag_remaining.is_some()),
                    internal_character_id: p.internal_character_id,
                    stocks: p.stocks_remaining,
                    airborne: u8::from(p.is_airborne.unwrap_or(false)),
                    jumps: p.jumps_remaining.unwrap_or(0),
                    last_attack_landed: p.last_attack_landed,
                    combo_count: p.combo_count,
                    last_hit_by: p.last_hit_by,
                    l_cancel_status: p.l_cancel_status.unwrap_or(0),
                    hurtbox_collision_state: p.hurtbox_collision_state.unwrap_or(0),
                    action_state: p.action_state,
                    last_ground_id: p.last_ground_id.unwrap_or(0),
                    state_bitflags: p.state_bitflags.unwrap_or([0; 5]),
                    x: p.x,
                    y: p.y,
                    facing: p.facing,
                    percent: p.percent,
                    shield_size: p.shield_size,
                    action_state_frame: p.action_state_frame.unwrap_or(0.0),
                    misc_as: p.misc_as.unwrap_or(0.0),
                    air_vx: vel.air_x,
                    vy: vel.y,
                    kb_vx: vel.knockback_x,
                    kb_vy: vel.knockback_y,
                    ground_vx: vel.ground_x,
                    hitlag: p.hitlag_remaining.unwrap_or(0.0),
                };
            }
        }
        MELEE_REPLAY_OK
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Returns non-zero if the replay's Gecko codelist writes to `address` (`04`/`05`).
///
/// # Safety
/// `replay` must be NULL or a valid [`MeleeReplay`] pointer.
pub unsafe extern "C" fn replay_gecko_has_write(replay: *const MeleeReplay, address: u32) -> u8 {
    catch_unwind(AssertUnwindSafe(|| {
        unsafe { replay.as_ref() }.map_or(0, |r| u8::from(r.inner.gecko_has_write(address)))
    }))
    .unwrap_or(0)
}

/// Returns the byte length of the assembled Gecko codelist (`0` if NULL or absent).
///
/// # Safety
/// `replay` must be NULL or a valid [`MeleeReplay`] pointer.
pub unsafe extern "C" fn replay_gecko_len(replay: *const MeleeReplay) -> usize {
    catch_unwind(AssertUnwindSafe(|| {
        unsafe { replay.as_ref() }.map_or(0, |r| r.inner.gecko_codes.len())
    }))
    .unwrap_or(0)
}

/// Creates a streaming `.slp` writer at `path`. Returns `NULL` on error.
///
/// # Safety
/// `path` must be NULL or a valid NUL-terminated UTF-8 C string.
pub unsafe extern "C" fn slp_writer_create(path: *const c_char) -> *mut MeleeSlpWriter {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(path_str) = (unsafe { opt_cstr(path) }) else {
            return ptr::null_mut();
        };
        match SlpWriter::create(path_str) {
            Ok(w) => Box::into_raw(Box::new(MeleeSlpWriter { inner: Some(w) })),
            Err(_) => ptr::null_mut(),
        }
    }))
    .unwrap_or(ptr::null_mut())
}

/// Writes the `0x36` Game Start event.
///
/// # Safety
/// `writer` must be a valid [`MeleeSlpWriter`] and `game_info_312` must point to 312 readable bytes.
pub unsafe extern "C" fn slp_writer_write_game_start(
    writer: *mut MeleeSlpWriter,
    game_info_312: *const u8,
    random_seed: u32,
    is_pal: u8,
    is_frozen_ps: u8,
    minor_scene: u8,
    major_scene: u8,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(w_wrap) = (unsafe { writer.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        if game_info_312.is_null() {
            return MELEE_REPLAY_ERR_NULL;
        }
        let Some(w) = w_wrap.inner.as_mut() else {
            return MELEE_REPLAY_ERR_STATE;
        };
        let raw_slice = unsafe { slice::from_raw_parts(game_info_312, GAME_INFO_SIZE) };
        let mut raw_game_info = [0u8; GAME_INFO_SIZE];
        raw_game_info.copy_from_slice(raw_slice);
        let game_info = GameInfo::decode(&raw_game_info);
        let start = GameStart {
            version: SlippiVersion::DEFAULT_WRITER,
            game_info,
            raw_game_info,
            random_seed,
            is_pal: is_pal != 0,
            is_frozen_ps: is_frozen_ps != 0,
            minor_scene,
            major_scene,
            ..GameStart::default()
        };
        match w.write_game_start(&start) {
            Ok(()) => MELEE_REPLAY_OK,
            Err(crate::Error::InvalidWriterState(_)) => MELEE_REPLAY_ERR_STATE,
            Err(_) => MELEE_REPLAY_ERR_IO,
        }
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Writes a `0x3A` Frame Start event.
///
/// # Safety
/// `writer` must be NULL or a valid [`MeleeSlpWriter`].
pub unsafe extern "C" fn slp_writer_write_frame_start(
    writer: *mut MeleeSlpWriter,
    frame: i32,
    random_seed: u32,
    scene_frame_counter: u32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(w_wrap) = (unsafe { writer.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let Some(w) = w_wrap.inner.as_mut() else {
            return MELEE_REPLAY_ERR_STATE;
        };
        match w.write_frame_start(frame, random_seed, scene_frame_counter) {
            Ok(()) => MELEE_REPLAY_OK,
            Err(_) => MELEE_REPLAY_ERR_IO,
        }
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Writes a `0x37` Pre-Frame Update event.
///
/// # Safety
/// `writer` and `pre` must be valid pointers (or NULL).
pub unsafe extern "C" fn slp_writer_write_pre_frame(
    writer: *mut MeleeSlpWriter,
    frame: i32,
    port: u8,
    is_follower: u8,
    pre: *const MeleeReplayPreFrame,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(w_wrap), Some(p)) = (unsafe { writer.as_mut() }, unsafe { pre.as_ref() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let Some(w) = w_wrap.inner.as_mut() else {
            return MELEE_REPLAY_ERR_STATE;
        };
        let pre_val = PreFrame {
            random_seed: p.random_seed,
            action_state: p.action_state,
            x: p.x,
            y: p.y,
            facing: p.facing,
            joystick_x: p.joystick_x,
            joystick_y: p.joystick_y,
            cstick_x: p.cstick_x,
            cstick_y: p.cstick_y,
            trigger: p.trigger,
            processed_buttons: p.processed_buttons,
            physical_buttons: p.physical_buttons,
            physical_l: p.physical_l,
            physical_r: p.physical_r,
            raw_analog_x: (p.has_raw_x != 0).then_some(p.raw_x),
            percent: (p.has_percent != 0).then_some(p.percent),
            raw_analog_y: (p.has_raw_y != 0).then_some(p.raw_y),
            raw_cstick_x: (p.has_raw_c != 0).then_some(p.raw_cx),
            raw_cstick_y: (p.has_raw_c != 0).then_some(p.raw_cy),
        };
        match w.write_pre_frame(frame, port, is_follower != 0, &pre_val) {
            Ok(()) => MELEE_REPLAY_OK,
            Err(crate::Error::InvalidWriterState(_)) => MELEE_REPLAY_ERR_RANGE,
            Err(_) => MELEE_REPLAY_ERR_IO,
        }
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Writes a `0x38` Post-Frame Update event.
///
/// # Safety
/// `writer` and `post` must be valid pointers (or NULL).
pub unsafe extern "C" fn slp_writer_write_post_frame(
    writer: *mut MeleeSlpWriter,
    frame: i32,
    port: u8,
    is_follower: u8,
    post: *const MeleeReplayPostFrame,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let (Some(w_wrap), Some(p)) = (unsafe { writer.as_mut() }, unsafe { post.as_ref() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let Some(w) = w_wrap.inner.as_mut() else {
            return MELEE_REPLAY_ERR_STATE;
        };
        let post_val = PostFrame {
            internal_character_id: p.internal_character_id,
            action_state: p.action_state,
            x: p.x,
            y: p.y,
            facing: p.facing,
            percent: p.percent,
            shield_size: p.shield_size,
            last_attack_landed: p.last_attack_landed,
            combo_count: p.combo_count,
            last_hit_by: p.last_hit_by,
            stocks_remaining: p.stocks,
            action_state_frame: (p.has_anim != 0).then_some(p.action_state_frame),
            state_bitflags: (p.has_flags != 0).then_some(p.state_bitflags),
            misc_as: (p.has_flags != 0).then_some(p.misc_as),
            is_airborne: (p.has_flags != 0).then_some(p.airborne != 0),
            last_ground_id: (p.has_flags != 0).then_some(p.last_ground_id),
            jumps_remaining: (p.has_flags != 0).then_some(p.jumps),
            l_cancel_status: (p.has_flags != 0).then_some(p.l_cancel_status),
            hurtbox_collision_state: (p.has_flags != 0).then_some(p.hurtbox_collision_state),
            velocities: (p.has_speeds != 0).then_some(PostFrameVelocities {
                air_x: p.air_vx,
                y: p.vy,
                knockback_x: p.kb_vx,
                knockback_y: p.kb_vy,
                ground_x: p.ground_vx,
            }),
            hitlag_remaining: (p.has_hitlag != 0).then_some(p.hitlag),
            animation_index: None,
            instance_hit_by: None,
            instance_id: None,
        };
        match w.write_post_frame(frame, port, is_follower != 0, &post_val) {
            Ok(()) => MELEE_REPLAY_OK,
            Err(crate::Error::InvalidWriterState(_)) => MELEE_REPLAY_ERR_RANGE,
            Err(_) => MELEE_REPLAY_ERR_IO,
        }
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Writes a `0x3F` Fountain of Dreams platform height event.
///
/// # Safety
/// `writer` must be NULL or a valid [`MeleeSlpWriter`].
pub unsafe extern "C" fn slp_writer_write_fod(
    writer: *mut MeleeSlpWriter,
    frame: i32,
    is_left: u8,
    height: f32,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(w_wrap) = (unsafe { writer.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let Some(w) = w_wrap.inner.as_mut() else {
            return MELEE_REPLAY_ERR_STATE;
        };
        match w.write_fod_platform(frame, is_left != 0, height) {
            Ok(()) => MELEE_REPLAY_OK,
            Err(_) => MELEE_REPLAY_ERR_IO,
        }
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Writes a `0x41` Pokémon Stadium transformation event.
///
/// # Safety
/// `writer` must be NULL or a valid [`MeleeSlpWriter`].
pub unsafe extern "C" fn slp_writer_write_stadium(
    writer: *mut MeleeSlpWriter,
    frame: i32,
    event_id: u16,
    transform_type: u16,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(w_wrap) = (unsafe { writer.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let Some(w) = w_wrap.inner.as_mut() else {
            return MELEE_REPLAY_ERR_STATE;
        };
        match w.write_stadium_transformation(frame, event_id, transform_type) {
            Ok(()) => MELEE_REPLAY_OK,
            Err(_) => MELEE_REPLAY_ERR_IO,
        }
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Writes a `0x39` Game End event.
///
/// # Safety
/// `writer` must be valid (or NULL). If `placements_4` is non-NULL, it must point to 4 readable `i8` values.
pub unsafe extern "C" fn slp_writer_write_game_end(
    writer: *mut MeleeSlpWriter,
    end_method: u8,
    lras_initiator: i8,
    placements_4: *const i8,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        let Some(w_wrap) = (unsafe { writer.as_mut() }) else {
            return MELEE_REPLAY_ERR_NULL;
        };
        let Some(w) = w_wrap.inner.as_mut() else {
            return MELEE_REPLAY_ERR_STATE;
        };
        let placements = if placements_4.is_null() {
            None
        } else {
            let s = unsafe { slice::from_raw_parts(placements_4, MAX_PORTS) };
            Some([s[0], s[1], s[2], s[3]])
        };
        let end = GameEnd {
            end_method,
            lras_initiator: Some(lras_initiator),
            placements,
        };
        match w.write_game_end(&end) {
            Ok(()) => MELEE_REPLAY_OK,
            Err(_) => MELEE_REPLAY_ERR_IO,
        }
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Finalizes the `.slp` file and frees `writer` (always frees `writer` even on error).
///
/// # Safety
/// `writer` must be NULL or a pointer previously returned by [`slp_writer_create`]
/// that has not already been finished or freed.
pub unsafe extern "C" fn slp_writer_finish(
    writer: *mut MeleeSlpWriter,
    played_on: *const c_char,
    start_at: *const c_char,
) -> i32 {
    catch_unwind(AssertUnwindSafe(|| {
        if writer.is_null() {
            return MELEE_REPLAY_ERR_NULL;
        }
        let mut boxed = unsafe { Box::from_raw(writer) };
        let Some(w) = boxed.inner.take() else {
            return MELEE_REPLAY_ERR_STATE;
        };
        let meta = ReplayMetadata {
            start_at: unsafe { opt_cstr(start_at) },
            played_on: unsafe { opt_cstr(played_on) },
            ..ReplayMetadata::default()
        };
        match w.finish(Some(&meta)) {
            Ok(_) => MELEE_REPLAY_OK,
            Err(crate::Error::InvalidWriterState(_)) => MELEE_REPLAY_ERR_STATE,
            Err(_) => MELEE_REPLAY_ERR_IO,
        }
    }))
    .unwrap_or(MELEE_REPLAY_ERR_PANIC)
}

/// Aborts and frees an unfinished [`MeleeSlpWriter`] (safe to call with `NULL`).
///
/// # Safety
/// `writer` must be NULL or a pointer previously returned by [`slp_writer_create`]
/// that has not already been finished or freed.
pub unsafe extern "C" fn slp_writer_free(writer: *mut MeleeSlpWriter) {
    let _ = catch_unwind(AssertUnwindSafe(|| {
        if !writer.is_null() {
            drop(unsafe { Box::from_raw(writer) });
        }
    }));
}

/// Defines and exports all `#[unsafe(no_mangle)]` `melee_replay_*` and
/// `melee_slp_writer_*` C99 ABI symbols in the invoking crate.
///
/// Invoke this once in a `staticlib`/`cdylib` crate (such as `melee-replay-c`
/// or a single-staticlib C/Rust game host) so every symbol is exported cleanly
/// on Linux, macOS, and Windows targets without duplicating FFI code.
#[macro_export]
macro_rules! export_c_api {
    () => {
        /// Sniffs a replay buffer and returns its format code.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_detect_format`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_detect_format(data: *const u8, len: usize) -> u8 {
            unsafe { $crate::ffi::replay_detect_format(data, len) }
        }

        /// Parses a replay from memory.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_parse_bytes`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_parse_bytes(
            data: *const u8,
            len: usize,
        ) -> *mut $crate::ffi::MeleeReplay {
            unsafe { $crate::ffi::replay_parse_bytes(data, len) }
        }

        /// Parses a replay from a UTF-8 filesystem path.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_parse_file`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_parse_file(
            path: *const ::std::ffi::c_char,
        ) -> *mut $crate::ffi::MeleeReplay {
            unsafe { $crate::ffi::replay_parse_file(path) }
        }

        /// Frees a parsed replay handle.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_free`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_free(replay: *mut $crate::ffi::MeleeReplay) {
            unsafe { $crate::ffi::replay_free(replay) }
        }

        /// Populates `out` with the replay's header summary.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_get_header`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_get_header(
            replay: *const $crate::ffi::MeleeReplay,
            out: *mut $crate::ffi::MeleeReplayHeader,
        ) -> i32 {
            unsafe { $crate::ffi::replay_get_header(replay, out) }
        }

        /// Copies the raw `0x138`-byte console `StartMeleeData` block.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_get_raw_game_info`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_get_raw_game_info(
            replay: *const $crate::ffi::MeleeReplay,
            out_312: *mut u8,
        ) -> i32 {
            unsafe { $crate::ffi::replay_get_raw_game_info(replay, out_312) }
        }

        /// Populates `out` for controller `port` (`0..=3`).
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_get_player_info`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_get_player_info(
            replay: *const $crate::ffi::MeleeReplay,
            port: u8,
            out: *mut $crate::ffi::MeleeReplayPlayerInfo,
        ) -> i32 {
            unsafe { $crate::ffi::replay_get_player_info(replay, port, out) }
        }

        /// Returns the number of parsed frames.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_frame_count`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_frame_count(replay: *const $crate::ffi::MeleeReplay) -> usize {
            unsafe { $crate::ffi::replay_frame_count(replay) }
        }

        /// Populates `out` with frame-level RNG and stage state.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_get_stage_frame`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_get_stage_frame(
            replay: *const $crate::ffi::MeleeReplay,
            frame_index: usize,
            out: *mut $crate::ffi::MeleeReplayStageFrame,
        ) -> i32 {
            unsafe { $crate::ffi::replay_get_stage_frame(replay, frame_index, out) }
        }

        /// Populates `out` with a pre-frame update.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_get_pre_frame`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_get_pre_frame(
            replay: *const $crate::ffi::MeleeReplay,
            frame_index: usize,
            port: u8,
            is_follower: u8,
            out: *mut $crate::ffi::MeleeReplayPreFrame,
        ) -> i32 {
            unsafe { $crate::ffi::replay_get_pre_frame(replay, frame_index, port, is_follower, out) }
        }

        /// Populates `out` with a post-frame update.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_get_post_frame`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_get_post_frame(
            replay: *const $crate::ffi::MeleeReplay,
            frame_index: usize,
            port: u8,
            is_follower: u8,
            out: *mut $crate::ffi::MeleeReplayPostFrame,
        ) -> i32 {
            unsafe { $crate::ffi::replay_get_post_frame(replay, frame_index, port, is_follower, out) }
        }

        /// Checks whether the replay's Gecko codelist writes to `address`.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_gecko_has_write`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_gecko_has_write(
            replay: *const $crate::ffi::MeleeReplay,
            address: u32,
        ) -> u8 {
            unsafe { $crate::ffi::replay_gecko_has_write(replay, address) }
        }

        /// Returns the byte length of the assembled Gecko codelist.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::replay_gecko_len`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_replay_gecko_len(replay: *const $crate::ffi::MeleeReplay) -> usize {
            unsafe { $crate::ffi::replay_gecko_len(replay) }
        }

        /// Creates a streaming `.slp` writer at `path`.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_create`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_create(
            path: *const ::std::ffi::c_char,
        ) -> *mut $crate::ffi::MeleeSlpWriter {
            unsafe { $crate::ffi::slp_writer_create(path) }
        }

        /// Writes the `0x36` Game Start event.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_write_game_start`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_write_game_start(
            writer: *mut $crate::ffi::MeleeSlpWriter,
            game_info_312: *const u8,
            random_seed: u32,
            is_pal: u8,
            is_frozen_ps: u8,
            minor_scene: u8,
            major_scene: u8,
        ) -> i32 {
            unsafe {
                $crate::ffi::slp_writer_write_game_start(
                    writer,
                    game_info_312,
                    random_seed,
                    is_pal,
                    is_frozen_ps,
                    minor_scene,
                    major_scene,
                )
            }
        }

        /// Writes a `0x3A` Frame Start event.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_write_frame_start`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_write_frame_start(
            writer: *mut $crate::ffi::MeleeSlpWriter,
            frame: i32,
            random_seed: u32,
            scene_frame_counter: u32,
        ) -> i32 {
            unsafe { $crate::ffi::slp_writer_write_frame_start(writer, frame, random_seed, scene_frame_counter) }
        }

        /// Writes a `0x37` Pre-Frame Update event.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_write_pre_frame`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_write_pre_frame(
            writer: *mut $crate::ffi::MeleeSlpWriter,
            frame: i32,
            port: u8,
            is_follower: u8,
            pre: *const $crate::ffi::MeleeReplayPreFrame,
        ) -> i32 {
            unsafe { $crate::ffi::slp_writer_write_pre_frame(writer, frame, port, is_follower, pre) }
        }

        /// Writes a `0x38` Post-Frame Update event.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_write_post_frame`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_write_post_frame(
            writer: *mut $crate::ffi::MeleeSlpWriter,
            frame: i32,
            port: u8,
            is_follower: u8,
            post: *const $crate::ffi::MeleeReplayPostFrame,
        ) -> i32 {
            unsafe { $crate::ffi::slp_writer_write_post_frame(writer, frame, port, is_follower, post) }
        }

        /// Writes a `0x3F` Fountain of Dreams platform height event.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_write_fod`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_write_fod(
            writer: *mut $crate::ffi::MeleeSlpWriter,
            frame: i32,
            is_left: u8,
            height: f32,
        ) -> i32 {
            unsafe { $crate::ffi::slp_writer_write_fod(writer, frame, is_left, height) }
        }

        /// Writes a `0x41` Pokémon Stadium transformation event.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_write_stadium`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_write_stadium(
            writer: *mut $crate::ffi::MeleeSlpWriter,
            frame: i32,
            event_id: u16,
            transform_type: u16,
        ) -> i32 {
            unsafe { $crate::ffi::slp_writer_write_stadium(writer, frame, event_id, transform_type) }
        }

        /// Writes a `0x39` Game End event.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_write_game_end`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_write_game_end(
            writer: *mut $crate::ffi::MeleeSlpWriter,
            end_method: u8,
            lras_initiator: i8,
            placements_4: *const i8,
        ) -> i32 {
            unsafe { $crate::ffi::slp_writer_write_game_end(writer, end_method, lras_initiator, placements_4) }
        }

        /// Finalizes a `.slp` file and frees `writer`.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_finish`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_finish(
            writer: *mut $crate::ffi::MeleeSlpWriter,
            played_on: *const ::std::ffi::c_char,
            start_at: *const ::std::ffi::c_char,
        ) -> i32 {
            unsafe { $crate::ffi::slp_writer_finish(writer, played_on, start_at) }
        }

        /// Aborts and frees an unfinished `.slp` writer.
        ///
        /// # Safety
        /// See [`melee_replay::ffi::slp_writer_free`].
        #[unsafe(no_mangle)]
        pub unsafe extern "C" fn melee_slp_writer_free(writer: *mut $crate::ffi::MeleeSlpWriter) {
            unsafe { $crate::ffi::slp_writer_free(writer) }
        }
    };
}
