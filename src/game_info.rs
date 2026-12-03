//! Console `0x138`-byte `StartMeleeData` / Game Info big-endian codec.
//!
//! Matches the exact console memory layout used by *Super Smash Bros. Melee*
//! (`StartMeleeData`, 312 bytes = `0x60` rules header + 6 × `0x24` player slots)
//! and recorded verbatim inside Slippi `0x36` Game Start events.

use crate::Error;

/// Exact byte length of the console `StartMeleeData` / Game Info block (`0x138`).
pub const GAME_INFO_SIZE: usize = 0x138;

/// Number of player init slots inside `StartMeleeData` (`Gm_Player_NumMax`).
pub const MAX_PLAYER_SLOTS: usize = 6;

const PLAYER_DATA_OFFSET: usize = 0x60;
const PLAYER_DATA_STRIDE: usize = 0x24;

/// Decoded console `StartMeleeData` (`0x138` bytes).
///
/// Preserves all known rules and player fields as well as unknown bitflags so
/// `decode` -> `encode` is lossless (aside from `0x38..0x60`, which holds console
/// function pointers/callbacks and is always zeroed on encode).
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct GameInfo {
    /// Match kind (`0` = time, `1` = stock, `2` = coin, `3` = bonus; 3-bit field).
    pub match_kind: u8,
    /// Unknown 3-bit field in byte `0x00` (bits 4..2; default `4`).
    pub x0_3: u8,
    /// Whether the match timer is enabled (`b[0x00]` bit 6 MSB-first).
    pub timer_enabled: bool,
    /// Whether the timer counts up instead of down (`b[0x00]` bit 7 MSB-first).
    pub timer_counts_up: bool,

    /// High 6 bits of byte `0x01` (bits 0..5 MSB-first, shifted to low 6 bits).
    pub flags_1_high: u8,
    /// Whether the timer displays hours (`b[0x01]` bit 6 MSB-first).
    pub timer_shows_hours: bool,
    /// Whether team attack / friendly fire is enabled (`b[0x01]` bit 7 MSB-first).
    pub friendly_fire: bool,

    /// Whether stock mode flags are active (`b[0x02]` bit 0 MSB-first).
    pub is_stock: bool,
    /// Whether single-button mode is enabled (`b[0x02]` bit 3 MSB-first).
    pub single_button: bool,
    /// Whether pausing is disabled (`b[0x02]` bit 4 MSB-first).
    pub disable_pausing: bool,
    /// Remaining bits of byte `0x02` (masked with `0b0110_0111`).
    pub flags_2_other: u8,

    /// Raw bitfield byte `0x03`.
    pub flags_3: u8,

    /// Whether this is a VS match (`b[0x04]` bit 1 MSB-first).
    pub is_vs: bool,
    /// Remaining bits of byte `0x04` (masked with `0b1011_1111`).
    pub flags_4_other: u8,

    /// Raw bitfield byte `0x05`.
    pub flags_5: u8,
    /// Raw byte `0x06`.
    pub x6: u8,
    /// Raw byte `0x07`.
    pub x7: u8,
    /// Whether teams mode is enabled (`b[0x08]`).
    pub is_teams: bool,
    /// Raw byte `0x09`.
    pub x9: u8,
    /// Raw byte `0x0A`.
    pub x_a: u8,
    /// Item spawn frequency (`-1` = off, `0` = very low .. `4` = very high).
    pub item_freq: i8,
    /// Self-destruct score penalty (`b[0x0C]`).
    pub sd_penalty: i8,
    /// Raw byte `0x0D` (default `110`).
    pub x_d: u8,
    /// External stage ID (`stkind`, big-endian `u16` at `0x0E`).
    pub stage_id: u16,
    /// Time limit in seconds (`0x10`, big-endian `u32`).
    pub time_limit: u32,
    /// Raw byte `0x14`.
    pub x14: u8,
    /// Raw `u32` at `0x18`.
    pub x18: u32,
    /// Raw `u32` at `0x1C`.
    pub x1c: u32,
    /// Item switch bitmask (`x20`, big-endian `u64` at `0x20`).
    pub item_switch_mask: u64,
    /// Forced/special item kind (`it_kind`, big-endian `u32` at `0x28`).
    pub item_kind: u32,
    /// Float rule field at `0x2C` (default `1.0`).
    pub x2c: f32,
    /// Damage / knockback ratio at `0x30` (default `1.0`).
    pub damage_ratio: f32,
    /// Game speed multiplier at `0x34` (default `1.0`).
    pub game_speed: f32,

    /// All 6 console player init slots (`0x60..0x138`).
    pub players: [PlayerInitData; MAX_PLAYER_SLOTS],
}

/// One console `PlayerInitData` slot (`0x24` = 36 bytes).
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct PlayerInitData {
    /// External CSS character ID (`CKIND_*`, byte `0x00`).
    pub character_id: u8,
    /// Slot kind (`0` = Human, `1` = CPU, `2` = Demo, `3` = Empty/NA; byte `0x01`).
    pub slot_type: u8,
    /// Starting stock count (byte `0x02`).
    pub stocks: u8,
    /// Costume / color index (byte `0x03`).
    pub costume: u8,
    /// Controller slot index (byte `0x04`).
    pub slot: u8,
    /// Spawn position index (byte `0x05`).
    pub spawn_pos: i8,
    /// Initial facing direction (byte `0x06`).
    pub spawn_dir: i8,
    /// Team shade / sub-color (byte `0x07`).
    pub sub_color: u8,
    /// Handicap value (byte `0x08`).
    pub handicap: i8,
    /// Team index (`0` = Red, `1` = Blue, `2` = Green; byte `0x09`).
    pub team: u8,
    /// In-game nametag slot ID (`0x78` = none; byte `0x0A`).
    pub nametag_slot: u8,
    /// Raw byte `0x0B`.
    pub x_b: u8,
    /// Rumble enabled (`p[0x0C]` bit 0 MSB-first).
    pub rumble_enabled: bool,
    /// Metal mode enabled (`p[0x0C]` bit 2 MSB-first).
    pub vs_metal: bool,
    /// Invisible mode enabled (`p[0x0C]` bit 4 MSB-first).
    pub vs_invisible: bool,
    /// Remaining bits of byte `0x0C` (masked with `0b0101_0111`).
    pub flags_c_other: u8,
    /// Raw bitfield byte `0x0D`.
    pub flags_d: u8,
    /// CPU behavior kind (byte `0x0E`).
    pub cpu_kind: u8,
    /// CPU level `1..=9` (byte `0x0F`).
    pub cpu_level: u8,
    /// Starting damage (`0x10`, big-endian `u16`).
    pub damage: u16,
    /// Secondary damage field (`0x12`, big-endian `u16`).
    pub damage1: u16,
    /// Stamina HP (`0x14`, big-endian `u16`).
    pub hp: u16,
    /// Offense / attack ratio (`0x18`, big-endian `f32`, default `1.0`).
    pub attack_ratio: f32,
    /// Defense ratio (`0x1C`, big-endian `f32`, default `1.0`).
    pub defense_ratio: f32,
    /// Model scale (`0x20`, big-endian `f32`, default `1.0`).
    pub model_scale: f32,
}

impl Default for PlayerInitData {
    fn default() -> Self {
        Self {
            character_id: 0,
            slot_type: 3, // Empty / NA
            stocks: 4,
            costume: 0,
            slot: 0,
            spawn_pos: -1,
            spawn_dir: 0,
            sub_color: 0,
            handicap: 9,
            team: 0,
            nametag_slot: 0x78,
            x_b: 0,
            rumble_enabled: false,
            vs_metal: false,
            vs_invisible: false,
            flags_c_other: 0,
            flags_d: 0,
            cpu_kind: 0,
            cpu_level: 1,
            damage: 0,
            damage1: 0,
            hp: 0,
            attack_ratio: 1.0,
            defense_ratio: 1.0,
            model_scale: 1.0,
        }
    }
}

impl PlayerInitData {
    /// Returns `true` if this player slot is occupied (`slot_type != 3`).
    #[must_use]
    pub const fn is_active(&self) -> bool {
        self.slot_type != 3
    }
}

impl Default for GameInfo {
    fn default() -> Self {
        Self {
            match_kind: 1, // Stock
            x0_3: 4,
            timer_enabled: true,
            timer_counts_up: false,
            flags_1_high: 0,
            timer_shows_hours: false,
            friendly_fire: true,
            is_stock: true,
            single_button: false,
            disable_pausing: false,
            flags_2_other: 0b0000_0110, // x2_5 | x2_6
            flags_3: 0b0100_1100,       // x3_1 | x3_4 | x3_5
            is_vs: true,
            flags_4_other: 0b1000_0011, // x4_0 | x4_6 | x4_7
            flags_5: 0,
            x6: 0,
            x7: 0,
            is_teams: false,
            x9: 0,
            x_a: 0,
            item_freq: -1,
            sd_penalty: 0,
            x_d: 110,
            stage_id: 31, // Battlefield
            time_limit: 480,
            x14: 0,
            x18: 0,
            x1c: 0,
            item_switch_mask: 0,
            item_kind: 0,
            x2c: 1.0,
            damage_ratio: 1.0,
            game_speed: 1.0,
            players: [PlayerInitData::default(); MAX_PLAYER_SLOTS],
        }
    }
}

#[inline]
fn bit_msb(byte: u8, k: u8) -> bool {
    ((byte >> (7 - k)) & 1) != 0
}

#[inline]
fn be16(b: &[u8], off: usize) -> u16 {
    u16::from_be_bytes([b[off], b[off + 1]])
}

#[inline]
fn be32(b: &[u8], off: usize) -> u32 {
    u32::from_be_bytes([b[off], b[off + 1], b[off + 2], b[off + 3]])
}

#[inline]
fn be64(b: &[u8], off: usize) -> u64 {
    u64::from_be_bytes([
        b[off],
        b[off + 1],
        b[off + 2],
        b[off + 3],
        b[off + 4],
        b[off + 5],
        b[off + 6],
        b[off + 7],
    ])
}

#[inline]
fn bef(b: &[u8], off: usize) -> f32 {
    f32::from_bits(be32(b, off))
}

impl GameInfo {
    /// Decodes a `0x138`-byte console `StartMeleeData` buffer.
    #[must_use]
    pub fn decode(b: &[u8; GAME_INFO_SIZE]) -> Self {
        let mut players = [PlayerInitData::default(); MAX_PLAYER_SLOTS];
        for (i, pl) in players.iter_mut().enumerate() {
            let p = &b[PLAYER_DATA_OFFSET + i * PLAYER_DATA_STRIDE..][..PLAYER_DATA_STRIDE];
            *pl = PlayerInitData {
                character_id: p[0x00],
                slot_type: p[0x01],
                stocks: p[0x02],
                costume: p[0x03],
                slot: p[0x04],
                spawn_pos: p[0x05] as i8,
                spawn_dir: p[0x06] as i8,
                sub_color: p[0x07],
                handicap: p[0x08] as i8,
                team: p[0x09],
                nametag_slot: p[0x0A],
                x_b: p[0x0B],
                rumble_enabled: bit_msb(p[0x0C], 0),
                vs_metal: bit_msb(p[0x0C], 2),
                vs_invisible: bit_msb(p[0x0C], 4),
                flags_c_other: p[0x0C] & 0b0101_0111,
                flags_d: p[0x0D],
                cpu_kind: p[0x0E],
                cpu_level: p[0x0F],
                damage: be16(p, 0x10),
                damage1: be16(p, 0x12),
                hp: be16(p, 0x14),
                attack_ratio: bef(p, 0x18),
                defense_ratio: bef(p, 0x1C),
                model_scale: bef(p, 0x20),
            };
        }

        Self {
            match_kind: b[0x00] >> 5,
            x0_3: (b[0x00] >> 2) & 0x07,
            timer_enabled: bit_msb(b[0x00], 6),
            timer_counts_up: bit_msb(b[0x00], 7),
            flags_1_high: b[0x01] >> 2,
            timer_shows_hours: bit_msb(b[0x01], 6),
            friendly_fire: bit_msb(b[0x01], 7),
            is_stock: bit_msb(b[0x02], 0),
            single_button: bit_msb(b[0x02], 3),
            disable_pausing: bit_msb(b[0x02], 4),
            flags_2_other: b[0x02] & 0b0110_0111,
            flags_3: b[0x03],
            is_vs: bit_msb(b[0x04], 1),
            flags_4_other: b[0x04] & 0b1011_1111,
            flags_5: b[0x05],
            x6: b[0x06],
            x7: b[0x07],
            is_teams: b[0x08] != 0,
            x9: b[0x09],
            x_a: b[0x0A],
            item_freq: b[0x0B] as i8,
            sd_penalty: b[0x0C] as i8,
            x_d: b[0x0D],
            stage_id: be16(b, 0x0E),
            time_limit: be32(b, 0x10),
            x14: b[0x14],
            x18: be32(b, 0x18),
            x1c: be32(b, 0x1C),
            item_switch_mask: be64(b, 0x20),
            item_kind: be32(b, 0x28),
            x2c: bef(b, 0x2C),
            damage_ratio: bef(b, 0x30),
            game_speed: bef(b, 0x34),
            players,
        }
    }

    /// Decodes a `StartMeleeData` slice, returning an error if its length is not [`GAME_INFO_SIZE`].
    pub fn decode_slice(bytes: &[u8]) -> Result<Self, Error> {
        let arr: &[u8; GAME_INFO_SIZE] = bytes
            .try_into()
            .map_err(|_| Error::InvalidGameInfoLength { actual: bytes.len() })?;
        Ok(Self::decode(arr))
    }

    /// Encodes this `GameInfo` into a `0x138`-byte console `StartMeleeData` buffer.
    ///
    /// Bytes `0x38..0x60` (console callbacks/pointers) are always zeroed.
    pub fn encode(&self, b: &mut [u8; GAME_INFO_SIZE]) {
        b.fill(0);
        b[0x00] = ((self.match_kind & 0x07) << 5)
            | ((self.x0_3 & 0x07) << 2)
            | (u8::from(self.timer_enabled) << 1)
            | u8::from(self.timer_counts_up);
        b[0x01] =
            ((self.flags_1_high & 0x3F) << 2) | (u8::from(self.timer_shows_hours) << 1) | u8::from(self.friendly_fire);
        b[0x02] = (u8::from(self.is_stock) << 7)
            | (u8::from(self.single_button) << 4)
            | (u8::from(self.disable_pausing) << 3)
            | (self.flags_2_other & 0b0110_0111);
        b[0x03] = self.flags_3;
        b[0x04] = (u8::from(self.is_vs) << 6) | (self.flags_4_other & 0b1011_1111);
        b[0x05] = self.flags_5;
        b[0x06] = self.x6;
        b[0x07] = self.x7;
        b[0x08] = u8::from(self.is_teams);
        b[0x09] = self.x9;
        b[0x0A] = self.x_a;
        b[0x0B] = self.item_freq as u8;
        b[0x0C] = self.sd_penalty as u8;
        b[0x0D] = self.x_d;
        b[0x0E..0x10].copy_from_slice(&self.stage_id.to_be_bytes());
        b[0x10..0x14].copy_from_slice(&self.time_limit.to_be_bytes());
        b[0x14] = self.x14;
        b[0x18..0x1C].copy_from_slice(&self.x18.to_be_bytes());
        b[0x1C..0x20].copy_from_slice(&self.x1c.to_be_bytes());
        b[0x20..0x28].copy_from_slice(&self.item_switch_mask.to_be_bytes());
        b[0x28..0x2C].copy_from_slice(&self.item_kind.to_be_bytes());
        b[0x2C..0x30].copy_from_slice(&self.x2c.to_bits().to_be_bytes());
        b[0x30..0x34].copy_from_slice(&self.damage_ratio.to_bits().to_be_bytes());
        b[0x34..0x38].copy_from_slice(&self.game_speed.to_bits().to_be_bytes());

        for (i, pl) in self.players.iter().enumerate() {
            let p = &mut b[PLAYER_DATA_OFFSET + i * PLAYER_DATA_STRIDE..][..PLAYER_DATA_STRIDE];
            p[0x00] = pl.character_id;
            p[0x01] = pl.slot_type;
            p[0x02] = pl.stocks;
            p[0x03] = pl.costume;
            p[0x04] = pl.slot;
            p[0x05] = pl.spawn_pos as u8;
            p[0x06] = pl.spawn_dir as u8;
            p[0x07] = pl.sub_color;
            p[0x08] = pl.handicap as u8;
            p[0x09] = pl.team;
            p[0x0A] = pl.nametag_slot;
            p[0x0B] = pl.x_b;
            p[0x0C] = (u8::from(pl.rumble_enabled) << 7)
                | (u8::from(pl.vs_metal) << 5)
                | (u8::from(pl.vs_invisible) << 3)
                | (pl.flags_c_other & 0b0101_0111);
            p[0x0D] = pl.flags_d;
            p[0x0E] = pl.cpu_kind;
            p[0x0F] = pl.cpu_level;
            p[0x10..0x12].copy_from_slice(&pl.damage.to_be_bytes());
            p[0x12..0x14].copy_from_slice(&pl.damage1.to_be_bytes());
            p[0x14..0x16].copy_from_slice(&pl.hp.to_be_bytes());
            p[0x18..0x1C].copy_from_slice(&pl.attack_ratio.to_bits().to_be_bytes());
            p[0x1C..0x20].copy_from_slice(&pl.defense_ratio.to_bits().to_be_bytes());
            p[0x20..0x24].copy_from_slice(&pl.model_scale.to_bits().to_be_bytes());
        }
    }

    /// Encodes this `GameInfo` into a freshly allocated `[u8; GAME_INFO_SIZE]` array.
    #[must_use]
    pub fn to_bytes(&self) -> [u8; GAME_INFO_SIZE] {
        let mut out = [0u8; GAME_INFO_SIZE];
        self.encode(&mut out);
        out
    }

    /// Counts active players across the first 4 controller ports (`slot_type != 3`).
    #[must_use]
    pub fn active_port_count(&self) -> usize {
        self.players[..4].iter().filter(|p| p.is_active()).count()
    }
}
