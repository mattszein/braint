//! Hybrid Logical Clock wire types and field-level LWW stamps.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use uuid::Uuid;

/// Stable identifier for a `braint` device / peer instance.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct DeviceId(pub Uuid);

impl DeviceId {
    /// Generate a new random/time-ordered device identifier.
    pub fn generate() -> Self {
        Self(Uuid::now_v7())
    }
}

impl std::fmt::Display for DeviceId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.fmt(f)
    }
}

/// Packed 64-bit Hybrid Logical Clock timestamp.
///
/// Layout: upper **48 bits** UTC-0 Unix epoch milliseconds, lower **16 bits**
/// logical counter. Unsigned `u64` ordering matches chronological + causal order.
#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
#[serde(transparent)]
pub struct Hlc(pub u64);

impl Hlc {
    /// Number of bits reserved for the logical counter.
    pub const LOGICAL_BITS: u32 = 16;
    /// Bitmask for the 16-bit logical counter.
    pub const LOGICAL_MASK: u64 = 0xFFFF;
    /// Maximum representable 48-bit physical millisecond value.
    pub const MAX_PHYSICAL_MS: u64 = (1u64 << 48) - 1;
    /// Zero sentinel HLC.
    pub const ZERO: Hlc = Hlc(0);

    /// Pack a 48-bit physical millisecond timestamp and 16-bit logical counter.
    pub const fn pack(physical_ms: u64, logical: u16) -> Self {
        Self((physical_ms << Self::LOGICAL_BITS) | (logical as u64))
    }

    /// Extract the upper 48-bit UTC-0 epoch milliseconds.
    pub const fn physical_ms(self) -> u64 {
        self.0 >> Self::LOGICAL_BITS
    }

    /// Extract the lower 16-bit logical counter.
    pub const fn logical(self) -> u16 {
        (self.0 & Self::LOGICAL_MASK) as u16
    }

    /// Raw packed `u64` value.
    pub const fn as_u64(self) -> u64 {
        self.0
    }

    /// Signed `i64` representation for SQLite `INTEGER` storage (bit-preserving).
    pub const fn as_i64(self) -> i64 {
        self.0 as i64
    }

    /// Reconstruct from a SQLite `INTEGER` column (bit-preserving).
    pub const fn from_i64(raw: i64) -> Self {
        Self(raw as u64)
    }
}

impl std::fmt::Display for Hlc {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}:{}", self.physical_ms(), self.logical())
    }
}

/// Total-order timestamp combining an [`Hlc`] with its originating [`DeviceId`].
///
/// Derived `Ord` compares `hlc` first, then `device` lexicographically.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub struct HlcStamp {
    pub hlc: Hlc,
    pub device: DeviceId,
}

/// Per-field LWW timestamps (`"kind"`, `"title"`, `"body"`, `"status"`) stored on entries.
pub type FieldHlcs = BTreeMap<String, HlcStamp>;
