//! Short-ID hex prefix bounds calculation for O(log N) UUID BLOB range lookups.

use crate::error::{Result, StorageError};

/// Compute inclusive `[min, max]` 16-byte BLOB bounds for a UUID hex prefix.
///
/// Accepts 1..=32 hex characters (ignoring hyphens). Rejects non-hex or empty input.
pub fn hex_prefix_bounds(prefix: &str) -> Result<([u8; 16], [u8; 16])> {
    let clean: String = prefix.chars().filter(|&c| c != '-').collect();
    if clean.is_empty() || clean.len() > 32 || !clean.bytes().all(|b| b.is_ascii_hexdigit()) {
        return Err(StorageError::InvalidPrefix(prefix.to_string()));
    }

    let mut min_bytes = [0x00u8; 16];
    let mut max_bytes = [0xFFu8; 16];

    let nibbles: Vec<u8> = clean
        .bytes()
        .map(|b| match b {
            b'0'..=b'9' => b - b'0',
            b'a'..=b'f' => b - b'a' + 10,
            b'A'..=b'F' => b - b'A' + 10,
            _ => 0,
        })
        .collect();

    for (idx, chunk) in nibbles.chunks(2).enumerate() {
        if chunk.len() == 2 {
            let byte = (chunk[0] << 4) | chunk[1];
            min_bytes[idx] = byte;
            max_bytes[idx] = byte;
        } else {
            let hi = chunk[0] << 4;
            min_bytes[idx] = hi;
            max_bytes[idx] = hi | 0x0F;
        }
    }

    Ok((min_bytes, max_bytes))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn computes_even_and_odd_prefix_bounds() {
        let (min, max) = hex_prefix_bounds("a1b2").unwrap();
        assert_eq!(min[0], 0xa1);
        assert_eq!(min[1], 0xb2);
        assert_eq!(min[2], 0x00);
        assert_eq!(max[0], 0xa1);
        assert_eq!(max[1], 0xb2);
        assert_eq!(max[2], 0xFF);

        let (min_odd, max_odd) = hex_prefix_bounds("a1b").unwrap();
        assert_eq!(min_odd[0], 0xa1);
        assert_eq!(max_odd[0], 0xa1);
        assert_eq!(min_odd[1], 0xb0);
        assert_eq!(max_odd[1], 0xbf);
        assert_eq!(min_odd[2], 0x00);
        assert_eq!(max_odd[2], 0xFF);

        assert!(hex_prefix_bounds("").is_err());
        assert!(hex_prefix_bounds("xyz").is_err());
    }
}
