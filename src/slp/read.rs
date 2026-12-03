//! Hardened, bounds-checked Slippi `.slp` UBJSON + `0x35` event stream reader.
//!
//! Fixes every audited memory-safety and DoS hazard in ad-hoc C readers:
//! - Safe UBJSON container framing and depth-bounded metadata decoding.
//! - `table_len == 0` underflow guard and full bounds checks on the `0x35` table.
//! - Explicit minimum-size validation in every event handler (`0x36`, `0x37`,
//!   `0x38`, `0x39`, `0x3A`, `0x3C`, `0x3F`, `0x40`, `0x41`, `0x10`, `0x3D`).
//! - `part <= 0x200` and bounded total Gecko buffer checks on `0x10` Message Splitter.
//! - Checked frame indexing (`FIRST_FRAME = -123`) capped by `ParseOptions::max_frames`.

use crate::Error;
use crate::game_info::{GAME_INFO_SIZE, GameInfo};
use crate::model::{
    FIRST_FRAME, Frame, FrameStart, GameEnd, GameStart, MAX_PORTS, ParseOptions, PlayerStartInfo, PostFrame,
    PostFrameVelocities, PreFrame, Replay, ReplayFormat, SlippiVersion, StadiumTransformation,
};
use crate::slp::ubjson::parse_container;
use crate::slp::{
    CMD_DL_INFO, CMD_EVENT_PAYLOADS, CMD_FOD_INFO, CMD_FRAME_BOOKEND, CMD_FRAME_START, CMD_GAME_END, CMD_GAME_START,
    CMD_GECKO_LIST, CMD_POST_FRAME, CMD_PRE_FRAME, CMD_PS_INFO, CMD_SPLIT_MESSAGE, SPLIT_MESSAGE_MAX_DATA,
    decode_slippi_text,
};

/// Parses a Slippi `.slp` byte slice using default [`ParseOptions`].
pub fn parse_slp(bytes: &[u8]) -> Result<Replay, Error> {
    parse_slp_with_options(bytes, &ParseOptions::default())
}

/// Parses a Slippi `.slp` byte slice with explicit [`ParseOptions`].
pub fn parse_slp_with_options(bytes: &[u8], options: &ParseOptions) -> Result<Replay, Error> {
    let container = parse_container(bytes)?;
    let raw = container.raw;

    if raw.len() < 2 || raw[0] != CMD_EVENT_PAYLOADS {
        return Err(Error::InvalidEventTable(
            "missing 0x35 Event Payloads table at start of raw stream".into(),
        ));
    }

    // Guard against `table_len == 0` unsigned underflow (audited bug in C readers).
    let table_len = usize::from(raw[1]);
    if table_len < 1 {
        return Err(Error::InvalidEventTable(
            "0x35 Event Payloads table length is 0 (must be >= 1)".into(),
        ));
    }
    let table_end = 1usize
        .checked_add(table_len)
        .ok_or_else(|| Error::InvalidEventTable("0x35 Event Payloads table length overflow".into()))?;
    if table_end > raw.len() {
        return Err(Error::InvalidEventTable(format!(
            "0x35 Event Payloads table end {table_end} exceeds raw stream length {}",
            raw.len()
        )));
    }
    let entry_bytes = table_len - 1;
    if entry_bytes % 3 != 0 {
        return Err(Error::InvalidEventTable(format!(
            "0x35 Event Payloads body length {entry_bytes} is not a multiple of 3"
        )));
    }

    let mut sizes = [0u16; 256];
    let mut known = [false; 256];
    let mut cursor = 2usize;
    while cursor < table_end {
        let cmd = raw[cursor];
        let payload_size = u16::from_be_bytes([raw[cursor + 1], raw[cursor + 2]]);
        sizes[usize::from(cmd)] = payload_size;
        known[usize::from(cmd)] = true;
        cursor += 3;
    }

    let mut at = table_end;
    let mut start: Option<GameStart> = None;
    let mut end: Option<GameEnd> = None;
    let mut frames: Vec<Frame> = Vec::new();
    let mut gecko_codes: Vec<u8> = Vec::new();

    while at < raw.len() {
        let cmd = raw[at];
        if !known[usize::from(cmd)] {
            // Stop cleanly on unknown/damaged trailing bytes after valid frames.
            break;
        }
        let payload_size = usize::from(sizes[usize::from(cmd)]);
        let Some(event_end) = at.checked_add(1).and_then(|n| n.checked_add(payload_size)) else {
            break;
        };
        if event_end > raw.len() {
            // Truncated trailing event (common in live or aborted recordings).
            break;
        }
        let event = &raw[at..event_end];

        match cmd {
            CMD_GAME_START => {
                start = Some(parse_game_start(event, at)?);
            }
            CMD_FRAME_START => {
                parse_frame_start(event, at, &mut frames, options.max_frames)?;
            }
            CMD_PRE_FRAME => {
                parse_pre_frame(event, at, &mut frames, options.max_frames)?;
            }
            CMD_POST_FRAME => {
                parse_post_frame(event, at, &mut frames, options.max_frames)?;
            }
            CMD_GAME_END => {
                end = Some(parse_game_end(event, at)?);
            }
            CMD_FRAME_BOOKEND => {
                parse_frame_bookend(event, at, &mut frames, options.max_frames)?;
            }
            CMD_FOD_INFO => {
                parse_fod_info(event, at, &mut frames, options.max_frames)?;
            }
            CMD_DL_INFO => {
                parse_dl_info(event, at, &mut frames, options.max_frames)?;
            }
            CMD_PS_INFO => {
                parse_ps_info(event, at, &mut frames, options.max_frames)?;
            }
            CMD_SPLIT_MESSAGE => {
                parse_split_message(event, at, &mut gecko_codes, options.max_gecko_bytes)?;
            }
            CMD_GECKO_LIST => {
                let payload = &event[1..];
                let new_len = gecko_codes
                    .len()
                    .checked_add(payload.len())
                    .ok_or(Error::GeckoBufferExceeded {
                        size: usize::MAX,
                        limit: options.max_gecko_bytes,
                    })?;
                if new_len > options.max_gecko_bytes {
                    return Err(Error::GeckoBufferExceeded {
                        size: new_len,
                        limit: options.max_gecko_bytes,
                    });
                }
                gecko_codes.extend_from_slice(payload);
            }
            _ => {}
        }

        at = event_end;
    }

    let start = start.ok_or(Error::MissingGameStart)?;

    if options.carry_forward_stage_state {
        carry_forward_stage_state(&mut frames);
    }
    if options.trim_trailing_empty_frames {
        while let Some(last) = frames.last() {
            if last.has_any_post_frame() {
                break;
            }
            frames.pop();
        }
    }

    Ok(Replay {
        format: ReplayFormat::Slp,
        start,
        frames,
        end,
        gecko_codes,
        metadata: container.metadata,
    })
}

fn carry_forward_stage_state(frames: &mut [Frame]) {
    let mut prev_ps = StadiumTransformation::default();
    let mut prev_fod_right: Option<f32> = None;
    let mut prev_fod_left: Option<f32> = None;

    for frame in frames.iter_mut() {
        match frame.stadium {
            Some(ps) => prev_ps = ps,
            None => frame.stadium = Some(prev_ps),
        }
        match frame.fod.right {
            Some(h) => prev_fod_right = Some(h),
            None => frame.fod.right = prev_fod_right,
        }
        match frame.fod.left {
            Some(h) => prev_fod_left = Some(h),
            None => frame.fod.left = prev_fod_left,
        }
    }
}

fn frame_mut(frames: &mut Vec<Frame>, frame_number: i32, max_frames: usize) -> Result<&mut Frame, Error> {
    let Some(rel) = frame_number.checked_sub(FIRST_FRAME) else {
        return Err(Error::FrameOutOfRange {
            frame: frame_number,
            max_frames,
        });
    };
    if rel < 0 {
        return Err(Error::FrameOutOfRange {
            frame: frame_number,
            max_frames,
        });
    }
    let idx = rel as usize;
    if idx >= max_frames {
        return Err(Error::FrameOutOfRange {
            frame: frame_number,
            max_frames,
        });
    }
    if idx >= frames.len() {
        let start_idx = frames.len();
        frames.reserve((idx + 1).saturating_sub(start_idx));
        for n in start_idx..=idx {
            frames.push(Frame::empty(FIRST_FRAME + n as i32));
        }
    }
    Ok(&mut frames[idx])
}

#[inline]
fn has(event: &[u8], offset: usize, len: usize) -> bool {
    offset.checked_add(len).is_some_and(|end| end <= event.len())
}

#[inline]
fn be16(e: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([e[off], e[off + 1]])
}

#[inline]
fn be32(e: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([e[off], e[off + 1], e[off + 2], e[off + 3]])
}

#[inline]
fn bei32(e: &[u8], off: usize) -> i32 {
    i32::from_be_bytes([e[off], e[off + 1], e[off + 2], e[off + 3]])
}

#[inline]
fn bef(e: &[u8], off: usize) -> f32 {
    f32::from_bits(be32(e, off))
}

fn parse_game_start(e: &[u8], offset: usize) -> Result<GameStart, Error> {
    // Minimum v0.1.0 Game Start: 1 cmd + 4 version + 0x138 GameInfo = 0x13D bytes.
    const MIN_LEN: usize = 0x13D;
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_GAME_START,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }

    let version = SlippiVersion {
        major: e[1],
        minor: e[2],
        build: e[3],
    };

    let mut raw_game_info = [0u8; GAME_INFO_SIZE];
    raw_game_info.copy_from_slice(&e[0x05..0x05 + GAME_INFO_SIZE]);
    let game_info = GameInfo::decode(&raw_game_info);

    let random_seed = if has(e, 0x13D, 4) { be32(e, 0x13D) } else { 0 };

    let mut ucf_toggles = [[0u32; 2]; MAX_PORTS];
    if has(e, 0x141, 0x20) {
        for (port, slot) in ucf_toggles.iter_mut().enumerate() {
            let base = 0x141 + port * 8;
            slot[0] = be32(e, base);
            slot[1] = be32(e, base + 4);
        }
    }

    let mut players: [PlayerStartInfo; MAX_PORTS] = std::array::from_fn(|_| PlayerStartInfo::default());
    if has(e, 0x161, 0x40) {
        for (port, p) in players.iter_mut().enumerate() {
            let base = 0x161 + port * 16;
            p.nametag = decode_slippi_text(&e[base..base + 16]);
        }
    }

    let is_pal = has(e, 0x1A1, 1) && e[0x1A1] != 0;
    let is_frozen_ps = has(e, 0x1A2, 1) && e[0x1A2] != 0;
    let minor_scene = if has(e, 0x1A3, 1) { e[0x1A3] } else { 0 };
    let major_scene = if has(e, 0x1A4, 1) { e[0x1A4] } else { 0 };

    if has(e, 0x1A5, 0x7C) {
        for (port, p) in players.iter_mut().enumerate() {
            let base = 0x1A5 + port * 31;
            p.display_name = decode_slippi_text(&e[base..base + 31]);
        }
    }
    if has(e, 0x221, 0x28) {
        for (port, p) in players.iter_mut().enumerate() {
            let base = 0x221 + port * 10;
            p.connect_code = decode_slippi_text(&e[base..base + 10]);
        }
    }
    if has(e, 0x249, 0x74) {
        for (port, p) in players.iter_mut().enumerate() {
            let base = 0x249 + port * 29;
            p.slippi_uid = decode_slippi_text(&e[base..base + 29]);
        }
    }

    let language = if has(e, 0x2BD, 1) { e[0x2BD] } else { 1 };
    let match_id = if has(e, 0x2BE, 51) {
        decode_slippi_text(&e[0x2BE..0x2BE + 51])
    } else {
        String::new()
    };
    let game_number = if has(e, 0x2F1, 4) { be32(e, 0x2F1) } else { 0 };
    let tiebreaker_number = if has(e, 0x2F5, 4) { be32(e, 0x2F5) } else { 0 };

    Ok(GameStart {
        version,
        game_info,
        raw_game_info,
        random_seed,
        ucf_toggles,
        players,
        is_pal,
        is_frozen_ps,
        minor_scene,
        major_scene,
        language,
        match_id,
        game_number,
        tiebreaker_number,
    })
}

fn parse_frame_start(e: &[u8], offset: usize, frames: &mut Vec<Frame>, max_frames: usize) -> Result<(), Error> {
    const MIN_LEN: usize = 0x09; // cmd + frame(4) + seed(4)
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_FRAME_START,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let frame_num = bei32(e, 0x01);
    let random_seed = be32(e, 0x05);
    let scene_frame_counter = has(e, 0x09, 4).then(|| be32(e, 0x09));

    let f = frame_mut(frames, frame_num, max_frames)?;
    f.start = Some(FrameStart {
        random_seed,
        scene_frame_counter,
    });
    Ok(())
}

fn parse_pre_frame(e: &[u8], offset: usize, frames: &mut Vec<Frame>, max_frames: usize) -> Result<(), Error> {
    // Minimum v0.1.0 Pre-Frame: through physical_r_trigger at 0x37..0x3B.
    const MIN_LEN: usize = 0x3B;
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_PRE_FRAME,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let frame_num = bei32(e, 0x01);
    let port = usize::from(e[0x05]);
    if port >= MAX_PORTS {
        return Ok(());
    }
    let follower = usize::from(e[0x06] != 0);

    let pre = PreFrame {
        random_seed: be32(e, 0x07),
        action_state: be16(e, 0x0B),
        x: bef(e, 0x0D),
        y: bef(e, 0x11),
        facing: bef(e, 0x15),
        joystick_x: bef(e, 0x19),
        joystick_y: bef(e, 0x1D),
        cstick_x: bef(e, 0x21),
        cstick_y: bef(e, 0x25),
        trigger: bef(e, 0x29),
        processed_buttons: be32(e, 0x2D),
        physical_buttons: be16(e, 0x31),
        physical_l: bef(e, 0x33),
        physical_r: bef(e, 0x37),
        raw_analog_x: has(e, 0x3B, 1).then(|| e[0x3B] as i8),
        percent: has(e, 0x3C, 4).then(|| bef(e, 0x3C)),
        raw_analog_y: has(e, 0x40, 1).then(|| e[0x40] as i8),
        raw_cstick_x: has(e, 0x41, 1).then(|| e[0x41] as i8),
        raw_cstick_y: has(e, 0x42, 1).then(|| e[0x42] as i8),
    };

    let f = frame_mut(frames, frame_num, max_frames)?;
    f.pre[port][follower] = Some(pre);
    Ok(())
}

fn parse_post_frame(e: &[u8], offset: usize, frames: &mut Vec<Frame>, max_frames: usize) -> Result<(), Error> {
    // Minimum v0.1.0 Post-Frame: through stocks_remaining at 0x21.
    const MIN_LEN: usize = 0x22;
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_POST_FRAME,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let frame_num = bei32(e, 0x01);
    let port = usize::from(e[0x05]);
    if port >= MAX_PORTS {
        return Ok(());
    }
    let follower = usize::from(e[0x06] != 0);

    let post = PostFrame {
        internal_character_id: e[0x07],
        action_state: be16(e, 0x08),
        x: bef(e, 0x0A),
        y: bef(e, 0x0E),
        facing: bef(e, 0x12),
        percent: bef(e, 0x16),
        shield_size: bef(e, 0x1A),
        last_attack_landed: e[0x1E],
        combo_count: e[0x1F],
        last_hit_by: e[0x20],
        stocks_remaining: e[0x21],
        action_state_frame: has(e, 0x22, 4).then(|| bef(e, 0x22)),
        state_bitflags: has(e, 0x26, 5).then(|| [e[0x26], e[0x27], e[0x28], e[0x29], e[0x2A]]),
        misc_as: has(e, 0x2B, 4).then(|| bef(e, 0x2B)),
        is_airborne: has(e, 0x2F, 1).then(|| e[0x2F] != 0),
        last_ground_id: has(e, 0x30, 2).then(|| be16(e, 0x30)),
        jumps_remaining: has(e, 0x32, 1).then(|| e[0x32]),
        l_cancel_status: has(e, 0x33, 1).then(|| e[0x33]),
        hurtbox_collision_state: has(e, 0x34, 1).then(|| e[0x34]),
        velocities: has(e, 0x35, 20).then(|| PostFrameVelocities {
            air_x: bef(e, 0x35),
            y: bef(e, 0x39),
            knockback_x: bef(e, 0x3D),
            knockback_y: bef(e, 0x41),
            ground_x: bef(e, 0x45),
        }),
        hitlag_remaining: has(e, 0x49, 4).then(|| bef(e, 0x49)),
        animation_index: has(e, 0x4D, 4).then(|| be32(e, 0x4D)),
        instance_hit_by: has(e, 0x51, 2).then(|| be16(e, 0x51)),
        instance_id: has(e, 0x53, 2).then(|| be16(e, 0x53)),
    };

    let f = frame_mut(frames, frame_num, max_frames)?;
    f.post[port][follower] = Some(post);
    Ok(())
}

fn parse_game_end(e: &[u8], offset: usize) -> Result<GameEnd, Error> {
    const MIN_LEN: usize = 0x02; // cmd + end_method
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_GAME_END,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let end_method = e[0x01];
    let lras_initiator = has(e, 0x02, 1).then(|| e[0x02] as i8);
    let placements = has(e, 0x03, 4).then(|| [e[0x03] as i8, e[0x04] as i8, e[0x05] as i8, e[0x06] as i8]);
    Ok(GameEnd {
        end_method,
        lras_initiator,
        placements,
    })
}

fn parse_frame_bookend(e: &[u8], offset: usize, frames: &mut Vec<Frame>, max_frames: usize) -> Result<(), Error> {
    const MIN_LEN: usize = 0x05; // cmd + frame(4)
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_FRAME_BOOKEND,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let frame_num = bei32(e, 0x01);
    let latest_finalized = has(e, 0x05, 4).then(|| bei32(e, 0x05));
    let f = frame_mut(frames, frame_num, max_frames)?;
    f.latest_finalized_frame = latest_finalized;
    Ok(())
}

fn parse_fod_info(e: &[u8], offset: usize, frames: &mut Vec<Frame>, max_frames: usize) -> Result<(), Error> {
    const MIN_LEN: usize = 0x0A; // cmd + frame(4) + platform(1) + height(4)
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_FOD_INFO,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let frame_num = bei32(e, 0x01);
    let platform = e[0x05];
    let height = bef(e, 0x06);
    if platform < 2 {
        let f = frame_mut(frames, frame_num, max_frames)?;
        if platform == 0 {
            f.fod.right = Some(height);
        } else {
            f.fod.left = Some(height);
        }
    }
    Ok(())
}

fn parse_dl_info(e: &[u8], offset: usize, frames: &mut Vec<Frame>, max_frames: usize) -> Result<(), Error> {
    const MIN_LEN: usize = 0x06; // cmd + frame(4) + direction(1)
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_DL_INFO,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let frame_num = bei32(e, 0x01);
    let direction = e[0x05];
    let f = frame_mut(frames, frame_num, max_frames)?;
    f.whispy_direction = Some(direction);
    Ok(())
}

fn parse_ps_info(e: &[u8], offset: usize, frames: &mut Vec<Frame>, max_frames: usize) -> Result<(), Error> {
    const MIN_LEN: usize = 0x09; // cmd + frame(4) + event(2) + type(2)
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_PS_INFO,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let frame_num = bei32(e, 0x01);
    let event = be16(e, 0x05);
    let transformation_type = be16(e, 0x07);
    let f = frame_mut(frames, frame_num, max_frames)?;
    f.stadium = Some(StadiumTransformation {
        event,
        transformation_type,
    });
    Ok(())
}

fn parse_split_message(
    e: &[u8],
    offset: usize,
    gecko_codes: &mut Vec<u8>,
    max_gecko_bytes: usize,
) -> Result<(), Error> {
    // cmd(1) + data(512) + size(2) + internal_cmd(1) + is_last(1) = 0x205 bytes.
    const MIN_LEN: usize = 0x205;
    if e.len() < MIN_LEN {
        return Err(Error::TruncatedEvent {
            command: CMD_SPLIT_MESSAGE,
            offset,
            expected: MIN_LEN,
            available: e.len(),
        });
    }
    let internal_cmd = e[0x203];
    if internal_cmd != CMD_GECKO_LIST {
        return Ok(());
    }
    let part_size = be16(e, 0x201);
    if part_size > SPLIT_MESSAGE_MAX_DATA {
        return Err(Error::InvalidSplitMessage {
            part_size,
            max_part_size: SPLIT_MESSAGE_MAX_DATA,
        });
    }
    let part_len = usize::from(part_size);
    let new_len = gecko_codes
        .len()
        .checked_add(part_len)
        .ok_or(Error::GeckoBufferExceeded {
            size: usize::MAX,
            limit: max_gecko_bytes,
        })?;
    if new_len > max_gecko_bytes {
        return Err(Error::GeckoBufferExceeded {
            size: new_len,
            limit: max_gecko_bytes,
        });
    }
    gecko_codes.extend_from_slice(&e[0x01..0x01 + part_len]);
    Ok(())
}
