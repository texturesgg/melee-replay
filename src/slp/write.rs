//! Streaming Slippi v3.17+ UBJSON `.slp` writer.
//!
//! Writes a valid `.slp` file (`{U\x03raw[$U#l<len><events>U\x08metadata{...}}`)
//! incrementally frame-by-frame, then backpatches the exact `raw` byte length
//! on [`SlpWriter::finish`].

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{BufWriter, Cursor, Seek, SeekFrom, Write};
use std::path::Path;

use crate::Error;
use crate::model::{Frame, GameEnd, GameStart, MAX_PORTS, PlayerMetadata, PostFrame, PreFrame, Replay, ReplayMetadata};
use crate::slp::ubjson::write_metadata;
use crate::slp::{
    CMD_DL_INFO, CMD_EVENT_PAYLOADS, CMD_FOD_INFO, CMD_FRAME_BOOKEND, CMD_FRAME_START, CMD_GAME_END, CMD_GAME_START,
    CMD_GECKO_LIST, CMD_ITEM_UPDATE, CMD_POST_FRAME, CMD_PRE_FRAME, CMD_PS_INFO, CMD_SPLIT_MESSAGE,
    DL_INFO_PAYLOAD_LEN, FOD_INFO_PAYLOAD_LEN, FRAME_BOOKEND_PAYLOAD_LEN, FRAME_START_PAYLOAD_LEN,
    GAME_END_PAYLOAD_LEN, GAME_START_PAYLOAD_LEN, ITEM_UPDATE_PAYLOAD_LEN, POST_FRAME_PAYLOAD_LEN,
    PRE_FRAME_PAYLOAD_LEN, PS_INFO_PAYLOAD_LEN, SLP_UBJSON_PREFIX, SPLIT_MESSAGE_MAX_DATA, SPLIT_MESSAGE_PAYLOAD_LEN,
    encode_connect_code, encode_fixed_cstr,
};

/// Streaming Slippi `.slp` writer over any `Write + Seek` sink.
pub struct SlpWriter<W: Write + Seek> {
    inner: W,
    raw_len_pos: u64,
    raw_start_pos: u64,
    wrote_game_start: bool,
    last_frame: Option<i32>,
    char_frames: [BTreeMap<u8, u32>; MAX_PORTS],
    player_names: [(Option<String>, Option<String>); MAX_PORTS],
}

impl SlpWriter<BufWriter<File>> {
    /// Creates a new `.slp` file at `path` and writes the UBJSON prefix and `0x35` table.
    pub fn create(path: impl AsRef<Path>) -> Result<Self, Error> {
        let path_ref = path.as_ref();
        let file = File::create(path_ref).map_err(|e| Error::io(path_ref, e))?;
        Self::new(BufWriter::new(file))
    }
}

impl SlpWriter<Cursor<Vec<u8>>> {
    /// Creates an in-memory `.slp` writer backed by a `Vec<u8>`.
    pub fn in_memory() -> Result<Self, Error> {
        Self::new(Cursor::new(Vec::new()))
    }

    /// Finalizes the in-memory replay and returns the complete `.slp` byte vector.
    pub fn finish_into_vec(self, metadata: Option<&ReplayMetadata>) -> Result<Vec<u8>, Error> {
        Ok(self.finish(metadata)?.into_inner())
    }
}

impl<W: Write + Seek> SlpWriter<W> {
    /// Initializes a streaming `.slp` writer on `inner`, immediately writing the
    /// UBJSON `raw` header (with a placeholder length) and the `0x35` Event Payloads table.
    pub fn new(mut inner: W) -> Result<Self, Error> {
        inner.write_all(SLP_UBJSON_PREFIX).map_err(Error::io_plain)?;
        let raw_len_pos = inner.stream_position().map_err(Error::io_plain)?;
        inner.write_all(&0u32.to_be_bytes()).map_err(Error::io_plain)?;
        let raw_start_pos = inner.stream_position().map_err(Error::io_plain)?;

        // Write `0x35` Event Payloads table (12 event definitions => 1 + 12*3 = 37 bytes).
        const ENTRIES: [(u8, u16); 12] = [
            (CMD_GAME_START, GAME_START_PAYLOAD_LEN),
            (CMD_PRE_FRAME, PRE_FRAME_PAYLOAD_LEN),
            (CMD_POST_FRAME, POST_FRAME_PAYLOAD_LEN),
            (CMD_GAME_END, GAME_END_PAYLOAD_LEN),
            (CMD_FRAME_START, FRAME_START_PAYLOAD_LEN),
            (CMD_ITEM_UPDATE, ITEM_UPDATE_PAYLOAD_LEN),
            (CMD_FRAME_BOOKEND, FRAME_BOOKEND_PAYLOAD_LEN),
            (CMD_GECKO_LIST, 0),
            (CMD_SPLIT_MESSAGE, SPLIT_MESSAGE_PAYLOAD_LEN),
            (CMD_FOD_INFO, FOD_INFO_PAYLOAD_LEN),
            (CMD_DL_INFO, DL_INFO_PAYLOAD_LEN),
            (CMD_PS_INFO, PS_INFO_PAYLOAD_LEN),
        ];
        let mut table = [0u8; 2 + ENTRIES.len() * 3];
        table[0] = CMD_EVENT_PAYLOADS;
        table[1] = (1 + ENTRIES.len() * 3) as u8;
        for (i, &(cmd, size)) in ENTRIES.iter().enumerate() {
            let off = 2 + i * 3;
            table[off] = cmd;
            table[off + 1..off + 3].copy_from_slice(&size.to_be_bytes());
        }
        inner.write_all(&table).map_err(Error::io_plain)?;

        Ok(Self {
            inner,
            raw_len_pos,
            raw_start_pos,
            wrote_game_start: false,
            last_frame: None,
            char_frames: std::array::from_fn(|_| BTreeMap::new()),
            player_names: std::array::from_fn(|_| (None, None)),
        })
    }

    /// Writes the `0x36` Game Start event. Must be called once before frame events.
    pub fn write_game_start(&mut self, start: &GameStart) -> Result<(), Error> {
        if self.wrote_game_start {
            return Err(Error::InvalidWriterState(
                "Game Start (0x36) was already written".into(),
            ));
        }
        let mut buf = [0u8; 1 + GAME_START_PAYLOAD_LEN as usize];
        buf[0] = CMD_GAME_START;
        buf[1] = start.version.major;
        buf[2] = start.version.minor;
        buf[3] = start.version.build;
        buf[4] = 0;

        // Use encoded `game_info` if `raw_game_info` is all zeros, otherwise preserve raw bytes.
        let raw_info = if start.raw_game_info.iter().all(|&b| b == 0) {
            start.game_info.to_bytes()
        } else {
            start.raw_game_info
        };
        buf[0x05..0x13D].copy_from_slice(&raw_info);
        buf[0x13D..0x141].copy_from_slice(&start.random_seed.to_be_bytes());

        for (port, toggles) in start.ucf_toggles.iter().enumerate() {
            let base = 0x141 + port * 8;
            buf[base..base + 4].copy_from_slice(&toggles[0].to_be_bytes());
            buf[base + 4..base + 8].copy_from_slice(&toggles[1].to_be_bytes());
        }

        for (port, player) in start.players.iter().enumerate() {
            let base = 0x161 + port * 16;
            encode_fixed_cstr(&player.nametag, &mut buf[base..base + 16]);
        }

        buf[0x1A1] = u8::from(start.is_pal);
        buf[0x1A2] = u8::from(start.is_frozen_ps);
        buf[0x1A3] = start.minor_scene;
        buf[0x1A4] = start.major_scene;

        for port in 0..MAX_PORTS {
            let p = &start.players[port];
            let dn_base = 0x1A5 + port * 31;
            encode_fixed_cstr(&p.display_name, &mut buf[dn_base..dn_base + 31]);

            let cc_base = 0x221 + port * 10;
            encode_connect_code(&p.connect_code, &mut buf[cc_base..cc_base + 10]);

            let uid_base = 0x249 + port * 29;
            encode_fixed_cstr(&p.slippi_uid, &mut buf[uid_base..uid_base + 29]);

            if !p.display_name.is_empty() {
                self.player_names[port].0 = Some(p.display_name.clone());
            }
            if !p.connect_code.is_empty() {
                self.player_names[port].1 = Some(p.connect_code.clone());
            }
        }

        buf[0x2BD] = start.language;
        encode_fixed_cstr(&start.match_id, &mut buf[0x2BE..0x2BE + 51]);
        buf[0x2F1..0x2F5].copy_from_slice(&start.game_number.to_be_bytes());
        buf[0x2F5..0x2F9].copy_from_slice(&start.tiebreaker_number.to_be_bytes());

        self.inner.write_all(&buf).map_err(Error::io_plain)?;
        self.wrote_game_start = true;
        Ok(())
    }

    /// Writes a Gecko codelist using `0x10` Message Splitter packets (`0x3D` internal command).
    pub fn write_gecko_codes(&mut self, gecko: &[u8]) -> Result<(), Error> {
        if gecko.is_empty() {
            return Ok(());
        }
        let chunk_cap = usize::from(SPLIT_MESSAGE_MAX_DATA);
        let chunks = gecko.chunks(chunk_cap);
        let total_chunks = chunks.len();
        for (idx, chunk) in chunks.enumerate() {
            let mut buf = [0u8; 1 + SPLIT_MESSAGE_PAYLOAD_LEN as usize];
            buf[0] = CMD_SPLIT_MESSAGE;
            buf[1..1 + chunk.len()].copy_from_slice(chunk);
            buf[0x201..0x203].copy_from_slice(&(chunk.len() as u16).to_be_bytes());
            buf[0x203] = CMD_GECKO_LIST;
            buf[0x204] = u8::from(idx + 1 == total_chunks);
            self.inner.write_all(&buf).map_err(Error::io_plain)?;
        }
        Ok(())
    }

    /// Writes a `0x3A` Frame Start event.
    pub fn write_frame_start(&mut self, frame: i32, random_seed: u32, scene_frame_counter: u32) -> Result<(), Error> {
        self.record_frame_number(frame);
        let mut buf = [0u8; 1 + FRAME_START_PAYLOAD_LEN as usize];
        buf[0] = CMD_FRAME_START;
        buf[0x01..0x05].copy_from_slice(&frame.to_be_bytes());
        buf[0x05..0x09].copy_from_slice(&random_seed.to_be_bytes());
        buf[0x09..0x0D].copy_from_slice(&scene_frame_counter.to_be_bytes());
        self.inner.write_all(&buf).map_err(Error::io_plain)
    }

    /// Writes a `0x37` Pre-Frame Update event.
    pub fn write_pre_frame(&mut self, frame: i32, port: u8, is_follower: bool, pre: &PreFrame) -> Result<(), Error> {
        if usize::from(port) >= MAX_PORTS {
            return Err(Error::InvalidWriterState(format!("invalid controller port {port}")));
        }
        self.record_frame_number(frame);
        let mut buf = [0u8; 1 + PRE_FRAME_PAYLOAD_LEN as usize];
        buf[0] = CMD_PRE_FRAME;
        buf[0x01..0x05].copy_from_slice(&frame.to_be_bytes());
        buf[0x05] = port;
        buf[0x06] = u8::from(is_follower);
        buf[0x07..0x0B].copy_from_slice(&pre.random_seed.to_be_bytes());
        buf[0x0B..0x0D].copy_from_slice(&pre.action_state.to_be_bytes());
        buf[0x0D..0x11].copy_from_slice(&pre.x.to_bits().to_be_bytes());
        buf[0x11..0x15].copy_from_slice(&pre.y.to_bits().to_be_bytes());
        buf[0x15..0x19].copy_from_slice(&pre.facing.to_bits().to_be_bytes());
        buf[0x19..0x1D].copy_from_slice(&pre.joystick_x.to_bits().to_be_bytes());
        buf[0x1D..0x21].copy_from_slice(&pre.joystick_y.to_bits().to_be_bytes());
        buf[0x21..0x25].copy_from_slice(&pre.cstick_x.to_bits().to_be_bytes());
        buf[0x25..0x29].copy_from_slice(&pre.cstick_y.to_bits().to_be_bytes());
        buf[0x29..0x2D].copy_from_slice(&pre.trigger.to_bits().to_be_bytes());
        buf[0x2D..0x31].copy_from_slice(&pre.processed_buttons.to_be_bytes());
        buf[0x31..0x33].copy_from_slice(&pre.physical_buttons.to_be_bytes());
        buf[0x33..0x37].copy_from_slice(&pre.physical_l.to_bits().to_be_bytes());
        buf[0x37..0x3B].copy_from_slice(&pre.physical_r.to_bits().to_be_bytes());
        buf[0x3B] = pre
            .raw_analog_x
            .unwrap_or_else(|| (pre.joystick_x * 80.0).round() as i8) as u8;
        buf[0x3C..0x40].copy_from_slice(&pre.percent.unwrap_or(0.0).to_bits().to_be_bytes());
        buf[0x40] = pre
            .raw_analog_y
            .unwrap_or_else(|| (pre.joystick_y * 80.0).round() as i8) as u8;
        buf[0x41] = pre.raw_cstick_x.unwrap_or_else(|| (pre.cstick_x * 80.0).round() as i8) as u8;
        buf[0x42] = pre.raw_cstick_y.unwrap_or_else(|| (pre.cstick_y * 80.0).round() as i8) as u8;
        self.inner.write_all(&buf).map_err(Error::io_plain)
    }

    /// Writes a `0x38` Post-Frame Update event.
    pub fn write_post_frame(&mut self, frame: i32, port: u8, is_follower: bool, post: &PostFrame) -> Result<(), Error> {
        if usize::from(port) >= MAX_PORTS {
            return Err(Error::InvalidWriterState(format!("invalid controller port {port}")));
        }
        self.record_frame_number(frame);
        if !is_follower {
            *self.char_frames[usize::from(port)]
                .entry(post.internal_character_id)
                .or_insert(0) += 1;
        }
        let mut buf = [0u8; 1 + POST_FRAME_PAYLOAD_LEN as usize];
        buf[0] = CMD_POST_FRAME;
        buf[0x01..0x05].copy_from_slice(&frame.to_be_bytes());
        buf[0x05] = port;
        buf[0x06] = u8::from(is_follower);
        buf[0x07] = post.internal_character_id;
        buf[0x08..0x0A].copy_from_slice(&post.action_state.to_be_bytes());
        buf[0x0A..0x0E].copy_from_slice(&post.x.to_bits().to_be_bytes());
        buf[0x0E..0x12].copy_from_slice(&post.y.to_bits().to_be_bytes());
        buf[0x12..0x16].copy_from_slice(&post.facing.to_bits().to_be_bytes());
        buf[0x16..0x1A].copy_from_slice(&post.percent.to_bits().to_be_bytes());
        buf[0x1A..0x1E].copy_from_slice(&post.shield_size.to_bits().to_be_bytes());
        buf[0x1E] = post.last_attack_landed;
        buf[0x1F] = post.combo_count;
        buf[0x20] = post.last_hit_by;
        buf[0x21] = post.stocks_remaining;
        buf[0x22..0x26].copy_from_slice(&post.action_state_frame.unwrap_or(0.0).to_bits().to_be_bytes());
        if let Some(flags) = post.state_bitflags {
            buf[0x26..0x2B].copy_from_slice(&flags);
        }
        buf[0x2B..0x2F].copy_from_slice(&post.misc_as.unwrap_or(0.0).to_bits().to_be_bytes());
        buf[0x2F] = u8::from(post.is_airborne.unwrap_or(false));
        buf[0x30..0x32].copy_from_slice(&post.last_ground_id.unwrap_or(0).to_be_bytes());
        buf[0x32] = post.jumps_remaining.unwrap_or(0);
        buf[0x33] = post.l_cancel_status.unwrap_or(0);
        buf[0x34] = post.hurtbox_collision_state.unwrap_or(0);
        if let Some(vel) = post.velocities {
            buf[0x35..0x39].copy_from_slice(&vel.air_x.to_bits().to_be_bytes());
            buf[0x39..0x3D].copy_from_slice(&vel.y.to_bits().to_be_bytes());
            buf[0x3D..0x41].copy_from_slice(&vel.knockback_x.to_bits().to_be_bytes());
            buf[0x41..0x45].copy_from_slice(&vel.knockback_y.to_bits().to_be_bytes());
            buf[0x45..0x49].copy_from_slice(&vel.ground_x.to_bits().to_be_bytes());
        }
        buf[0x49..0x4D].copy_from_slice(&post.hitlag_remaining.unwrap_or(0.0).to_bits().to_be_bytes());
        buf[0x4D..0x51].copy_from_slice(&post.animation_index.unwrap_or(0).to_be_bytes());
        buf[0x51..0x53].copy_from_slice(&post.instance_hit_by.unwrap_or(0).to_be_bytes());
        buf[0x53..0x55].copy_from_slice(&post.instance_id.unwrap_or(0).to_be_bytes());
        self.inner.write_all(&buf).map_err(Error::io_plain)
    }

    /// Writes a `0x3F` Fountain of Dreams platform height event (`is_left`: `false` = right, `true` = left).
    pub fn write_fod_platform(&mut self, frame: i32, is_left: bool, height: f32) -> Result<(), Error> {
        self.record_frame_number(frame);
        let mut buf = [0u8; 1 + FOD_INFO_PAYLOAD_LEN as usize];
        buf[0] = CMD_FOD_INFO;
        buf[0x01..0x05].copy_from_slice(&frame.to_be_bytes());
        buf[0x05] = u8::from(is_left);
        buf[0x06..0x0A].copy_from_slice(&height.to_bits().to_be_bytes());
        self.inner.write_all(&buf).map_err(Error::io_plain)
    }

    /// Writes a `0x40` Dream Land Whispy wind direction event.
    pub fn write_whispy(&mut self, frame: i32, direction: u8) -> Result<(), Error> {
        self.record_frame_number(frame);
        let mut buf = [0u8; 1 + DL_INFO_PAYLOAD_LEN as usize];
        buf[0] = CMD_DL_INFO;
        buf[0x01..0x05].copy_from_slice(&frame.to_be_bytes());
        buf[0x05] = direction;
        self.inner.write_all(&buf).map_err(Error::io_plain)
    }

    /// Writes a `0x41` Pokémon Stadium transformation event.
    pub fn write_stadium_transformation(
        &mut self,
        frame: i32,
        event: u16,
        transformation_type: u16,
    ) -> Result<(), Error> {
        self.record_frame_number(frame);
        let mut buf = [0u8; 1 + PS_INFO_PAYLOAD_LEN as usize];
        buf[0] = CMD_PS_INFO;
        buf[0x01..0x05].copy_from_slice(&frame.to_be_bytes());
        buf[0x05..0x07].copy_from_slice(&event.to_be_bytes());
        buf[0x07..0x09].copy_from_slice(&transformation_type.to_be_bytes());
        self.inner.write_all(&buf).map_err(Error::io_plain)
    }

    /// Writes a `0x3C` Frame Bookend event.
    pub fn write_frame_bookend(&mut self, frame: i32, latest_finalized_frame: i32) -> Result<(), Error> {
        self.record_frame_number(frame);
        let mut buf = [0u8; 1 + FRAME_BOOKEND_PAYLOAD_LEN as usize];
        buf[0] = CMD_FRAME_BOOKEND;
        buf[0x01..0x05].copy_from_slice(&frame.to_be_bytes());
        buf[0x05..0x09].copy_from_slice(&latest_finalized_frame.to_be_bytes());
        self.inner.write_all(&buf).map_err(Error::io_plain)
    }

    /// Writes all populated events of a [`Frame`] in canonical Slippi order.
    pub fn write_frame(&mut self, frame: &Frame) -> Result<(), Error> {
        if let Some(start) = frame.start {
            self.write_frame_start(frame.index, start.random_seed, start.scene_frame_counter.unwrap_or(0))?;
        }
        for port in 0..MAX_PORTS {
            for follower in 0..2 {
                if let Some(pre) = &frame.pre[port][follower] {
                    self.write_pre_frame(frame.index, port as u8, follower != 0, pre)?;
                }
            }
        }
        for port in 0..MAX_PORTS {
            for follower in 0..2 {
                if let Some(post) = &frame.post[port][follower] {
                    self.write_post_frame(frame.index, port as u8, follower != 0, post)?;
                }
            }
        }
        if let Some(right) = frame.fod.right {
            self.write_fod_platform(frame.index, false, right)?;
        }
        if let Some(left) = frame.fod.left {
            self.write_fod_platform(frame.index, true, left)?;
        }
        if let Some(dir) = frame.whispy_direction {
            self.write_whispy(frame.index, dir)?;
        }
        if let Some(ps) = frame.stadium {
            self.write_stadium_transformation(frame.index, ps.event, ps.transformation_type)?;
        }
        if let Some(finalized) = frame.latest_finalized_frame {
            self.write_frame_bookend(frame.index, finalized)?;
        }
        Ok(())
    }

    /// Writes the `0x39` Game End event.
    pub fn write_game_end(&mut self, end: &GameEnd) -> Result<(), Error> {
        let mut buf = [0u8; 1 + GAME_END_PAYLOAD_LEN as usize];
        buf[0] = CMD_GAME_END;
        buf[0x01] = end.end_method;
        buf[0x02] = end.lras_initiator.unwrap_or(-1) as u8;
        let placements = end.placements.unwrap_or([-1; MAX_PORTS]);
        for port in 0..MAX_PORTS {
            buf[0x03 + port] = placements[port] as u8;
        }
        self.inner.write_all(&buf).map_err(Error::io_plain)
    }

    /// Finalizes the `.slp` file: appends UBJSON `metadata` and closing `}`,
    /// seeks back to backpatch the `raw` byte-array length, and flushes `inner`.
    pub fn finish(mut self, metadata: Option<&ReplayMetadata>) -> Result<W, Error> {
        if !self.wrote_game_start {
            return Err(Error::InvalidWriterState(
                "cannot finish .slp before writing Game Start (0x36)".into(),
            ));
        }
        let raw_end_pos = self.inner.stream_position().map_err(Error::io_plain)?;
        let raw_len = u32::try_from(raw_end_pos.saturating_sub(self.raw_start_pos))
            .map_err(|_| Error::InvalidWriterState("raw event stream exceeds 4 GiB UBJSON limit".into()))?;

        let derived_meta = self.build_metadata(metadata);
        write_metadata(&mut self.inner, &derived_meta).map_err(Error::io_plain)?;
        self.inner.write_all(b"}").map_err(Error::io_plain)?;
        let file_end_pos = self.inner.stream_position().map_err(Error::io_plain)?;

        self.inner
            .seek(SeekFrom::Start(self.raw_len_pos))
            .map_err(Error::io_plain)?;
        self.inner.write_all(&raw_len.to_be_bytes()).map_err(Error::io_plain)?;
        self.inner
            .seek(SeekFrom::Start(file_end_pos))
            .map_err(Error::io_plain)?;
        self.inner.flush().map_err(Error::io_plain)?;

        Ok(self.inner)
    }

    fn record_frame_number(&mut self, frame: i32) {
        self.last_frame = Some(self.last_frame.map_or(frame, |prev| prev.max(frame)));
    }

    fn build_metadata(&self, provided: Option<&ReplayMetadata>) -> ReplayMetadata {
        let mut meta = provided.cloned().unwrap_or_default();
        if meta.last_frame.is_none() {
            meta.last_frame = self.last_frame;
        }
        for port in 0..MAX_PORTS {
            if meta.players[port].is_none() && !self.char_frames[port].is_empty() {
                let characters = self.char_frames[port].iter().map(|(&k, &v)| (k, v)).collect();
                meta.players[port] = Some(PlayerMetadata {
                    characters,
                    netplay_name: self.player_names[port].0.clone(),
                    connect_code: self.player_names[port].1.clone(),
                });
            }
        }
        meta
    }
}

/// Serializes an entire [`Replay`] into a standard Slippi `.slp` byte vector.
pub fn write_slp_to_vec(replay: &Replay) -> Result<Vec<u8>, Error> {
    let mut writer = SlpWriter::in_memory()?;
    writer.write_game_start(&replay.start)?;
    writer.write_gecko_codes(&replay.gecko_codes)?;
    for frame in &replay.frames {
        writer.write_frame(frame)?;
    }
    if let Some(end) = &replay.end {
        writer.write_game_end(end)?;
    }
    writer.finish_into_vec(replay.metadata.as_ref())
}
