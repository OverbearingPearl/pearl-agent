//! id --- a stable identity for a node, surviving serialization and resume.

use std::sync::OnceLock;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// The identity of one node. It is a UUID so a queue written to disk and read
/// back keeps the same nodes, and a resumed run refers to the same work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NodeId(Uuid);

/// A process-local seed, drawn once from the OS, and a serial that makes every
/// id this process hands out distinct. Calling `Uuid::new_v4` per id pays for
/// a fresh OS random draw on every queue placement; the seed keeps the same
/// 128 bits of cross-process randomness while the serial makes the 16 bytes
/// cheap to mint. The version and variant nibbles are still set, so a log or
/// queue written here reads as an ordinary random UUID anywhere else.
static SEED: OnceLock<u128> = OnceLock::new();
static SERIAL: AtomicU64 = AtomicU64::new(0);

fn fresh_uuid() -> Uuid {
    let seed = *SEED.get_or_init(|| u128::from_le_bytes(*Uuid::new_v4().as_bytes()));
    let n = u128::from(SERIAL.fetch_add(1, Ordering::Relaxed));
    // Multiplying the serial by an odd constant and adding it to the seed is a
    // bijection on u128, so no two serials share a state. The splitmix64 final
    // mix spreads the bits so the text does not read like a counter.
    let mut x = seed.wrapping_add(n.wrapping_mul(0x9e37_79b9_7f4a_7c15_9e37_79b9_7f4a_7c15));
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9_bf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb_94d0_49bb_1331_11eb);
    x ^= x >> 31;
    let mut bytes = x.to_le_bytes();
    bytes[6] = (bytes[6] & 0x0f) | 0x40;
    bytes[8] = (bytes[8] & 0x3f) | 0x80;
    Uuid::from_bytes(bytes)
}

impl NodeId {
    pub fn new() -> Self {
        Self(fresh_uuid())
    }
}

impl Default for NodeId {
    fn default() -> Self {
        Self::new()
    }
}

/// The name a log stamps an entry with, read back as the node it belongs to.
impl std::str::FromStr for NodeId {
    type Err = uuid::Error;

    fn from_str(s: &str) -> Result<Self, Self::Err> {
        Uuid::parse_str(s).map(Self)
    }
}

impl std::fmt::Display for NodeId {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}", self.0)
    }
}
