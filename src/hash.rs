//! FNV-1a 64-bit content hash over raw bytes (no normalization).
//! Staleness contract: stat short-circuit on (mtime, size); hash only on mismatch.

pub const FNV_OFFSET: u64 = 0xcbf29ce484222325;
pub const FNV_PRIME: u64 = 0x100000001b3;

pub fn fnv1a64(bytes: &[u8]) -> u64 {
    let mut hash = FNV_OFFSET;
    // Eight independent XOR/multiply steps per iteration: the dependency
    // chain stays exact FNV-1a while the loop overhead shrinks on 1 MiB files.
    let (chunks, remainder) = bytes.as_chunks::<8>();
    for chunk in chunks {
        macro_rules! step {
            ($i:expr) => {{
                hash ^= u64::from(chunk[$i]);
                hash = hash.wrapping_mul(FNV_PRIME);
            }};
        }
        step!(0);
        step!(1);
        step!(2);
        step!(3);
        step!(4);
        step!(5);
        step!(6);
        step!(7);
    }
    for &b in remainder {
        hash ^= u64::from(b);
        hash = hash.wrapping_mul(FNV_PRIME);
    }
    hash
}
