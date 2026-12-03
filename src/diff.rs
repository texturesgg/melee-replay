//! Deterministic frame comparator / differ for *Super Smash Bros. Melee* replays.
//!
//! By default uses exact IEEE-754 bit comparison (`f32::to_bits()`) so even a
//! single-ULP float divergence is caught immediately during replay corpus sweeps,
//! with optional NaN equality, signed-zero equality, and epsilon tolerances.

use std::fmt;

use crate::model::{Frame, MAX_PORTS, PostFrame, Replay};

/// Configuration for deterministic replay and frame comparisons.
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DiffOptions {
    /// When `None` (default), floats are compared by exact IEEE-754 bit patterns
    /// (`f32::to_bits()`). When `Some(eps)`, finite floats match if `(a - b).abs() <= eps`.
    pub float_tolerance: Option<f32>,
    /// Treat two `NaN` values as equal (default `true`, matching Melee replay checks).
    pub nan_equal: bool,
    /// Treat `-0.0` and `+0.0` as equal in exact bit mode (default `false`).
    pub signed_zero_equal: bool,
    /// Compare per-frame RNG seeds when both frames have a [`crate::FrameStart`].
    pub compare_rng_seed: bool,
    /// Compare stage state (Fountain of Dreams platforms & Pokémon Stadium transformations).
    pub compare_stage_state: bool,
    /// Optional cap on the number of [`FrameDiff`] entries stored in [`DiffReport::diffs`].
    ///
    /// Note that [`DiffReport::frames_differing`] still counts all differing frames
    /// unless you stop early in a custom loop. Set `Some(1)` to record only the first
    /// divergent frame in detail.
    pub max_recorded_diffs: Option<usize>,
}

impl Default for DiffOptions {
    fn default() -> Self {
        Self {
            float_tolerance: None,
            nan_equal: true,
            signed_zero_equal: false,
            compare_rng_seed: true,
            compare_stage_state: true,
            max_recorded_diffs: None,
        }
    }
}

/// Specific field that diverged between an expected and actual frame.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DiffField {
    /// Frame Start (`0x3A`) RNG seed.
    RngSeed,
    /// Expected fighter was missing in the actual frame.
    MissingFighter,
    /// Unexpected fighter was present in the actual frame.
    UnexpectedFighter,
    /// Fighter internal character ID.
    InternalCharacter,
    /// Fighter action state ID.
    ActionState,
    /// Fighter X position.
    PositionX,
    /// Fighter Y position.
    PositionY,
    /// Fighter facing direction.
    Facing,
    /// Fighter damage percent.
    Percent,
    /// Fighter shield health.
    ShieldSize,
    /// Fighter remaining stock count.
    Stocks,
    /// Fighter action state animation frame.
    ActionStateFrame,
    /// Fighter airborne vs grounded flag.
    Airborne,
    /// Fighter remaining jumps.
    Jumps,
    /// Fighter self-induced air X velocity.
    AirVelocityX,
    /// Fighter self-induced Y velocity.
    VelocityY,
    /// Fighter attack-based knockback X velocity.
    KnockbackVelocityX,
    /// Fighter attack-based knockback Y velocity.
    KnockbackVelocityY,
    /// Fighter self-induced ground X velocity.
    GroundVelocityX,
    /// Fighter remaining hitlag frames.
    Hitlag,
    /// Fountain of Dreams right platform height.
    FodRightHeight,
    /// Fountain of Dreams left platform height.
    FodLeftHeight,
    /// Pokémon Stadium transformation event step.
    StadiumEvent,
    /// Pokémon Stadium transformation type.
    StadiumType,
}

impl DiffField {
    /// Returns a stable human-readable name for this field.
    #[must_use]
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::RngSeed => "rng_seed",
            Self::MissingFighter => "missing_fighter",
            Self::UnexpectedFighter => "unexpected_fighter",
            Self::InternalCharacter => "internal_character",
            Self::ActionState => "action_state",
            Self::PositionX => "x",
            Self::PositionY => "y",
            Self::Facing => "facing",
            Self::Percent => "percent",
            Self::ShieldSize => "shield",
            Self::Stocks => "stocks",
            Self::ActionStateFrame => "action_state_frame",
            Self::Airborne => "airborne",
            Self::Jumps => "jumps",
            Self::AirVelocityX => "air_vx",
            Self::VelocityY => "vy",
            Self::KnockbackVelocityX => "kb_vx",
            Self::KnockbackVelocityY => "kb_vy",
            Self::GroundVelocityX => "ground_vx",
            Self::Hitlag => "hitlag",
            Self::FodRightHeight => "fod_right",
            Self::FodLeftHeight => "fod_left",
            Self::StadiumEvent => "stadium_event",
            Self::StadiumType => "stadium_type",
        }
    }
}

impl fmt::Display for DiffField {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(self.as_str())
    }
}

/// Typed value recorded inside a [`FieldDiff`].
#[derive(Debug, Clone, Copy, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub enum DiffValue {
    /// Boolean value.
    Bool(bool),
    /// Unsigned 8-bit integer.
    U8(u8),
    /// Unsigned 16-bit integer.
    U16(u16),
    /// Unsigned 32-bit integer.
    U32(u32),
    /// Single-precision float together with its exact IEEE-754 bit pattern.
    F32 {
        /// Floating-point value.
        value: f32,
        /// Exact IEEE-754 bits (`value.to_bits()`).
        bits: u32,
    },
}

impl DiffValue {
    /// Constructs a [`DiffValue::F32`] capturing both the float and its exact bit pattern.
    #[must_use]
    pub const fn f32(value: f32) -> Self {
        Self::F32 {
            value,
            bits: value.to_bits(),
        }
    }
}

impl fmt::Display for DiffValue {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match *self {
            Self::Bool(v) => write!(f, "{v}"),
            Self::U8(v) => write!(f, "{v}"),
            Self::U16(v) => write!(f, "{v}"),
            Self::U32(v) => write!(f, "{v:#010X}"),
            Self::F32 { value, bits } => write!(f, "{value:.6} (0x{bits:08X})"),
        }
    }
}

/// Single field divergence between an expected (reference) and actual value.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FieldDiff {
    /// Controller port (`0..=3`) for fighter fields, or `None` for frame/stage fields.
    pub port: Option<u8>,
    /// `true` if this fighter is a follower (e.g. Nana).
    pub is_follower: bool,
    /// Divergent field identifier.
    pub field: DiffField,
    /// Reference / expected value.
    pub expected: DiffValue,
    /// Observed / actual value.
    pub actual: DiffValue,
}

/// All divergences detected on a single frame.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct FrameDiff {
    /// Signed Slippi frame number (`-123`, ...).
    pub frame: i32,
    /// Every field that differed on this frame.
    pub fields: Vec<FieldDiff>,
}

/// Aggregate comparison report across two replays.
#[derive(Debug, Clone, PartialEq)]
#[cfg_attr(feature = "serde", derive(serde::Serialize, serde::Deserialize))]
pub struct DiffReport {
    /// Number of overlapping frames compared.
    pub frames_compared: usize,
    /// Number of frames in `expected` (`expected.frames.len()`).
    pub expected_frame_count: usize,
    /// Number of frames in `actual` (`actual.frames.len()`).
    pub actual_frame_count: usize,
    /// Number of compared frames that contained at least one divergence.
    pub frames_differing: usize,
    /// Signed frame number of the first divergent frame, if any.
    pub first_divergent_frame: Option<i32>,
    /// Recorded per-frame diffs (bounded by [`DiffOptions::max_recorded_diffs`] if set).
    pub diffs: Vec<FrameDiff>,
}

impl DiffReport {
    /// Returns `true` if frame counts match and zero divergences were found.
    #[must_use]
    pub const fn is_match(&self) -> bool {
        self.frames_differing == 0 && self.expected_frame_count == self.actual_frame_count
    }
}

/// Compares two `f32` values according to [`DiffOptions`].
#[must_use]
pub fn floats_equal(a: f32, b: f32, options: &DiffOptions) -> bool {
    if a.is_nan() && b.is_nan() {
        return options.nan_equal;
    }
    if a.is_nan() || b.is_nan() {
        return false;
    }
    if let Some(tol) = options.float_tolerance {
        if a.is_infinite() || b.is_infinite() {
            return a == b;
        }
        return (a - b).abs() <= tol;
    }
    if options.signed_zero_equal && a == 0.0 && b == 0.0 {
        return true;
    }
    a.to_bits() == b.to_bits()
}

/// Compares a single fighter's expected and actual [`PostFrame`] snapshots.
#[must_use]
pub fn compare_post_frame(
    port: u8,
    is_follower: bool,
    expected: &PostFrame,
    actual: &PostFrame,
    options: &DiffOptions,
) -> Vec<FieldDiff> {
    let mut out = Vec::new();
    let mut push = |field: DiffField, exp: DiffValue, act: DiffValue| {
        out.push(FieldDiff {
            port: Some(port),
            is_follower,
            field,
            expected: exp,
            actual: act,
        });
    };

    if expected.internal_character_id != actual.internal_character_id {
        push(
            DiffField::InternalCharacter,
            DiffValue::U8(expected.internal_character_id),
            DiffValue::U8(actual.internal_character_id),
        );
    }
    if expected.action_state != actual.action_state {
        push(
            DiffField::ActionState,
            DiffValue::U16(expected.action_state),
            DiffValue::U16(actual.action_state),
        );
    }
    if !floats_equal(expected.x, actual.x, options) {
        push(
            DiffField::PositionX,
            DiffValue::f32(expected.x),
            DiffValue::f32(actual.x),
        );
    }
    if !floats_equal(expected.y, actual.y, options) {
        push(
            DiffField::PositionY,
            DiffValue::f32(expected.y),
            DiffValue::f32(actual.y),
        );
    }
    if !floats_equal(expected.facing, actual.facing, options) {
        push(
            DiffField::Facing,
            DiffValue::f32(expected.facing),
            DiffValue::f32(actual.facing),
        );
    }
    if !floats_equal(expected.percent, actual.percent, options) {
        push(
            DiffField::Percent,
            DiffValue::f32(expected.percent),
            DiffValue::f32(actual.percent),
        );
    }
    if !floats_equal(expected.shield_size, actual.shield_size, options) {
        push(
            DiffField::ShieldSize,
            DiffValue::f32(expected.shield_size),
            DiffValue::f32(actual.shield_size),
        );
    }
    if expected.stocks_remaining != actual.stocks_remaining {
        push(
            DiffField::Stocks,
            DiffValue::U8(expected.stocks_remaining),
            DiffValue::U8(actual.stocks_remaining),
        );
    }
    if let (Some(e), Some(a)) = (expected.action_state_frame, actual.action_state_frame)
        && !floats_equal(e, a, options)
    {
        push(DiffField::ActionStateFrame, DiffValue::f32(e), DiffValue::f32(a));
    }
    if let (Some(e), Some(a)) = (expected.is_airborne, actual.is_airborne)
        && e != a
    {
        push(DiffField::Airborne, DiffValue::Bool(e), DiffValue::Bool(a));
    }
    if let (Some(e), Some(a)) = (expected.jumps_remaining, actual.jumps_remaining)
        && e != a
    {
        push(DiffField::Jumps, DiffValue::U8(e), DiffValue::U8(a));
    }
    if let (Some(ev), Some(av)) = (expected.velocities, actual.velocities) {
        if !floats_equal(ev.air_x, av.air_x, options) {
            push(
                DiffField::AirVelocityX,
                DiffValue::f32(ev.air_x),
                DiffValue::f32(av.air_x),
            );
        }
        if !floats_equal(ev.y, av.y, options) {
            push(DiffField::VelocityY, DiffValue::f32(ev.y), DiffValue::f32(av.y));
        }
        if !floats_equal(ev.knockback_x, av.knockback_x, options) {
            push(
                DiffField::KnockbackVelocityX,
                DiffValue::f32(ev.knockback_x),
                DiffValue::f32(av.knockback_x),
            );
        }
        if !floats_equal(ev.knockback_y, av.knockback_y, options) {
            push(
                DiffField::KnockbackVelocityY,
                DiffValue::f32(ev.knockback_y),
                DiffValue::f32(av.knockback_y),
            );
        }
        if !floats_equal(ev.ground_x, av.ground_x, options) {
            push(
                DiffField::GroundVelocityX,
                DiffValue::f32(ev.ground_x),
                DiffValue::f32(av.ground_x),
            );
        }
    }
    if let (Some(e), Some(a)) = (expected.hitlag_remaining, actual.hitlag_remaining)
        && !floats_equal(e, a, options)
    {
        push(DiffField::Hitlag, DiffValue::f32(e), DiffValue::f32(a));
    }

    out
}

/// Compares two complete [`Frame`] snapshots, returning `Some(FrameDiff)` if any field differs.
#[must_use]
pub fn compare_frames(expected: &Frame, actual: &Frame, options: &DiffOptions) -> Option<FrameDiff> {
    let mut fields = Vec::new();

    if options.compare_rng_seed
        && let (Some(es), Some(as_)) = (expected.start, actual.start)
        && es.random_seed != as_.random_seed
    {
        fields.push(FieldDiff {
            port: None,
            is_follower: false,
            field: DiffField::RngSeed,
            expected: DiffValue::U32(es.random_seed),
            actual: DiffValue::U32(as_.random_seed),
        });
    }

    for port in 0..MAX_PORTS {
        for follower in 0..2 {
            let is_follower = follower != 0;
            match (&expected.post[port][follower], &actual.post[port][follower]) {
                (Some(ep), Some(ap)) => {
                    fields.extend(compare_post_frame(port as u8, is_follower, ep, ap, options));
                }
                (Some(_), None) => {
                    fields.push(FieldDiff {
                        port: Some(port as u8),
                        is_follower,
                        field: DiffField::MissingFighter,
                        expected: DiffValue::Bool(true),
                        actual: DiffValue::Bool(false),
                    });
                }
                (None, Some(_)) => {
                    fields.push(FieldDiff {
                        port: Some(port as u8),
                        is_follower,
                        field: DiffField::UnexpectedFighter,
                        expected: DiffValue::Bool(false),
                        actual: DiffValue::Bool(true),
                    });
                }
                (None, None) => {}
            }
        }
    }

    if options.compare_stage_state {
        if let (Some(er), Some(ar)) = (expected.fod.right, actual.fod.right)
            && !floats_equal(er, ar, options)
        {
            fields.push(FieldDiff {
                port: None,
                is_follower: false,
                field: DiffField::FodRightHeight,
                expected: DiffValue::f32(er),
                actual: DiffValue::f32(ar),
            });
        }
        if let (Some(el), Some(al)) = (expected.fod.left, actual.fod.left)
            && !floats_equal(el, al, options)
        {
            fields.push(FieldDiff {
                port: None,
                is_follower: false,
                field: DiffField::FodLeftHeight,
                expected: DiffValue::f32(el),
                actual: DiffValue::f32(al),
            });
        }
        if let (Some(es), Some(as_)) = (expected.stadium, actual.stadium) {
            if es.event != as_.event {
                fields.push(FieldDiff {
                    port: None,
                    is_follower: false,
                    field: DiffField::StadiumEvent,
                    expected: DiffValue::U16(es.event),
                    actual: DiffValue::U16(as_.event),
                });
            }
            if es.transformation_type != as_.transformation_type {
                fields.push(FieldDiff {
                    port: None,
                    is_follower: false,
                    field: DiffField::StadiumType,
                    expected: DiffValue::U16(es.transformation_type),
                    actual: DiffValue::U16(as_.transformation_type),
                });
            }
        }
    }

    if fields.is_empty() {
        None
    } else {
        Some(FrameDiff {
            frame: expected.index,
            fields,
        })
    }
}

/// Compares two full [`Replay`]s frame by frame using [`DiffOptions`].
#[must_use]
pub fn compare_replays(expected: &Replay, actual: &Replay, options: &DiffOptions) -> DiffReport {
    let overlap = expected.frames.len().min(actual.frames.len());
    let mut frames_differing = 0usize;
    let mut first_divergent_frame = None;
    let mut diffs = Vec::new();

    for i in 0..overlap {
        if let Some(frame_diff) = compare_frames(&expected.frames[i], &actual.frames[i], options) {
            frames_differing += 1;
            if first_divergent_frame.is_none() {
                first_divergent_frame = Some(frame_diff.frame);
            }
            if options.max_recorded_diffs.is_none_or(|cap| diffs.len() < cap) {
                diffs.push(frame_diff);
            }
        }
    }

    DiffReport {
        frames_compared: overlap,
        expected_frame_count: expected.frames.len(),
        actual_frame_count: actual.frames.len(),
        frames_differing,
        first_divergent_frame,
        diffs,
    }
}
