//! Clean, lean, zero-Apache-Arrow *Super Smash Bros. Melee* replay library.
//!
//! `melee-replay` supports Slippi **`.slp`** replays today and is built around a
//! format-extensible core ([`ReplayFormat`], [`detect_format`], [`parse_replay`])
//! ready for Gelee's upcoming replay format and future open specs (MEP-4).
//!
//! ## Highlights
//! - **Hardened `.slp` reader** ([`slp::parse_slp`], [`parse_replay`]): safe
//!   UBJSON framing, `0x35` payload table validation, explicit minimum-size
//!   checks on every Slippi event, bounded Gecko message reassembly, and capped
//!   frame indexing to prevent OOM DoS on malformed inputs.
//! - **Streaming `.slp` writer** ([`SlpWriter`], [`write_slp_to_vec`]): writes
//!   Slippi v3.17+ UBJSON `.slp` replays and backpatches the `raw` length on
//!   [`SlpWriter::finish`].
//! - **Console `0x138`-byte `StartMeleeData` codec** ([`GameInfo`],
//!   [`PlayerInitData`]): lossless bidirectional big-endian codec matching the
//!   console's match initialization block.
//! - **Overflow-safe Gecko codelist walker** ([`GeckoCodeList`], [`GeckoCode`],
//!   [`gecko_has_write`]): checked length arithmetic with zero 32-bit wraparound.
//! - **Deterministic frame comparator** ([`compare_replays`], [`compare_frames`],
//!   [`compare_post_frame`]): exact IEEE-754 bit comparison (`f32::to_bits()`)
//!   with optional NaN equality and configurable tolerances.
//! - **WASM-ready core**: compiles cleanly for `wasm32-unknown-unknown` with
//!   `--no-default-features` and forbids `unsafe` across all Rust core modules.
//! - **Opt-in C99/C++17 ABI** (`c-api` feature + `bindings/c`): zero-`bool`
//!   opaque handle API safe under `-Dbool=int`.

#![cfg_attr(not(feature = "c-api"), forbid(unsafe_code))]

#[forbid(unsafe_code)]
mod diff;
/// Optional C99/C++17 FFI bindings (`c-api` feature).
#[cfg(feature = "c-api")]
pub mod ffi;
#[forbid(unsafe_code)]
mod game_info;
#[forbid(unsafe_code)]
mod gecko;
#[forbid(unsafe_code)]
mod model;
/// Slippi `.slp` format reader and streaming writer.
#[forbid(unsafe_code)]
pub mod slp;

use std::path::{Path, PathBuf};

pub use diff::{
    DiffField, DiffOptions, DiffReport, DiffValue, FieldDiff, FrameDiff, compare_frames, compare_post_frame,
    compare_replays, floats_equal,
};
#[cfg(feature = "c-api")]
pub use ffi::C_HEADER;
pub use game_info::{GAME_INFO_SIZE, GameInfo, MAX_PLAYER_SLOTS, PlayerInitData};
pub use gecko::{GeckoCode, GeckoCodeList, GeckoIter, gecko_has_write};
pub use model::{
    DEFAULT_MAX_FRAMES, DEFAULT_MAX_GECKO_BYTES, FIRST_FRAME, FodPlatforms, Frame, FrameStart, GameEnd, GameStart,
    MAX_PORTS, ParseOptions, PlayerMetadata, PlayerStartInfo, PostFrame, PostFrameVelocities, PreFrame, Replay,
    ReplayFormat, ReplayMetadata, SlippiVersion, StadiumTransformation,
};
pub use slp::{SlpWriter, write_slp_to_vec};

/// Errors returned when detecting, parsing, encoding, or writing Melee replays.
#[derive(Debug, thiserror::Error)]
pub enum Error {
    /// Underlying I/O error.
    #[error("I/O error: {source}")]
    Io {
        /// Optional path associated with the error.
        path: Option<PathBuf>,
        /// Underlying I/O error.
        #[source]
        source: std::io::Error,
    },
    /// Input bytes did not match any supported replay format.
    #[error("unsupported or unrecognized replay format")]
    UnsupportedFormat,
    /// Malformed outer container (such as invalid UBJSON framing).
    #[error("invalid replay container: {0}")]
    InvalidContainer(String),
    /// Malformed Slippi `0x35` Event Payloads table.
    #[error("invalid event payload table: {0}")]
    InvalidEventTable(String),
    /// Event payload was shorter than required for its command byte.
    #[error("truncated event 0x{command:02X} at offset {offset}: expected at least {expected} bytes, got {available}")]
    TruncatedEvent {
        /// Slippi event command byte.
        command: u8,
        /// Byte offset within the raw event stream.
        offset: usize,
        /// Minimum required event size (including command byte).
        expected: usize,
        /// Actual available event size.
        available: usize,
    },
    /// Replay contained no `0x36` Game Start event.
    #[error("replay is missing a Game Start (0x36) event")]
    MissingGameStart,
    /// Frame number fell below [`FIRST_FRAME`] or exceeded [`ParseOptions::max_frames`].
    #[error("frame number {frame} is outside allowed range [{FIRST_FRAME}..+{max_frames})")]
    FrameOutOfRange {
        /// Offending signed frame index.
        frame: i32,
        /// Configured maximum frame count.
        max_frames: usize,
    },
    /// Message Splitter (`0x10`) declared a chunk length greater than `0x200` (512 bytes).
    #[error("invalid 0x10 split message size {part_size} (maximum {max_part_size})")]
    InvalidSplitMessage {
        /// Declared chunk size in bytes.
        part_size: u16,
        /// Maximum valid chunk size (`0x200`).
        max_part_size: u16,
    },
    /// Assembled Gecko codelist exceeded [`ParseOptions::max_gecko_bytes`].
    #[error("assembled Gecko codelist size {size} exceeds limit of {limit} bytes")]
    GeckoBufferExceeded {
        /// Attempted total byte size.
        size: usize,
        /// Configured byte cap.
        limit: usize,
    },
    /// Invalid streaming writer state or argument.
    #[error("invalid replay writer state: {0}")]
    InvalidWriterState(String),
    /// Console `GameInfo` slice did not match [`GAME_INFO_SIZE`] (`0x138`).
    #[error("invalid console GameInfo length {actual} (expected {GAME_INFO_SIZE})")]
    InvalidGameInfoLength {
        /// Actual byte slice length.
        actual: usize,
    },
}

impl Error {
    pub(crate) fn io(path: impl Into<PathBuf>, source: std::io::Error) -> Self {
        Self::Io {
            path: Some(path.into()),
            source,
        }
    }

    pub(crate) fn io_plain(source: std::io::Error) -> Self {
        Self::Io { path: None, source }
    }
}

/// Sniffs `bytes` to identify its [`ReplayFormat`].
///
/// Designed as a single dispatch point so future replay formats (such as Gelee
/// and MEP-4) can be added cleanly alongside `.slp`.
#[must_use]
pub fn detect_format(bytes: &[u8]) -> Option<ReplayFormat> {
    if bytes.starts_with(b"{U\x03raw") || bytes.starts_with(b"{U\x08metadata") {
        return Some(ReplayFormat::Slp);
    }
    None
}

/// Detects the replay format of `bytes` and parses it using default [`ParseOptions`].
pub fn parse_replay(bytes: &[u8]) -> Result<Replay, Error> {
    parse_replay_with_options(bytes, &ParseOptions::default())
}

/// Detects the replay format of `bytes` and parses it using custom [`ParseOptions`].
pub fn parse_replay_with_options(bytes: &[u8], options: &ParseOptions) -> Result<Replay, Error> {
    match detect_format(bytes) {
        Some(ReplayFormat::Slp) => slp::parse_slp_with_options(bytes, options),
        None => Err(Error::UnsupportedFormat),
    }
}

/// Reads a replay file from disk and parses it using default [`ParseOptions`].
pub fn parse_replay_file(path: impl AsRef<Path>) -> Result<Replay, Error> {
    parse_replay_file_with_options(path, &ParseOptions::default())
}

/// Reads a replay file from disk and parses it using custom [`ParseOptions`].
pub fn parse_replay_file_with_options(path: impl AsRef<Path>, options: &ParseOptions) -> Result<Replay, Error> {
    let path_ref = path.as_ref();
    let bytes = std::fs::read(path_ref).map_err(|e| Error::io(path_ref, e))?;
    parse_replay_with_options(&bytes, options)
}
