//! SHA-1, implemented from the spec (FIPS 180-1 / RFC 3174).
//!
//! The algorithm in one paragraph: pad the message to a multiple of 64
//! bytes, then feed it through a compression function one 64-byte block at
//! a time. The compression function expands each block into 80 32-bit
//! words, and runs 80 rounds that mix those words into five running state
//! words `a..e` using rotations, additions, and one of four bit-twiddling
//! functions. The final state, concatenated, is the 160-bit digest.
//!
//! SHA-1 is broken for collision resistance and must not be used for
//! signatures or certificates today. The assignment asks for it as an
//! exercise; `password.rs` explains how real password storage differs.

/// The 160-bit digest of `data`.
pub fn sha1(data: &[u8]) -> [u8; 20] {
    // Initial state: five magic constants from the spec.
    let mut h: [u32; 5] = [0x67452301, 0xEFCDAB89, 0x98BADCFE, 0x10325476, 0xC3D2E1F0];

    // --- Padding -----------------------------------------------------
    // Append a single 1 bit (0x80), then zeros until the length is 56 mod
    // 64, then the original length in *bits* as a 64-bit big-endian int.
    // This makes the padded length a multiple of 64 and means no two
    // different messages pad to the same thing.
    let bit_len = (data.len() as u64).wrapping_mul(8);
    let mut msg = Vec::with_capacity(data.len() + 72);
    msg.extend_from_slice(data);
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_be_bytes());

    // --- Compression, one 512-bit block at a time ----------------------
    for block in msg.as_chunks::<64>().0 {
        // Message schedule: 16 words straight from the block, then 64
        // more derived from earlier ones. The rotate-left-by-1 is the
        // only difference between SHA-1 and its weaker predecessor SHA-0.
        let mut w = [0u32; 80];
        for (i, word) in block.as_chunks::<4>().0.iter().enumerate() {
            w[i] = u32::from_be_bytes(*word);
        }
        for t in 16..80 {
            w[t] = (w[t - 3] ^ w[t - 8] ^ w[t - 14] ^ w[t - 16]).rotate_left(1);
        }

        let [mut a, mut b, mut c, mut d, mut e] = h;

        for (t, &wt) in w.iter().enumerate() {
            // Four phases of 20 rounds, each with its own mixing function
            // and additive constant.
            let (f, k) = match t {
                0..=19 => ((b & c) | (!b & d), 0x5A827999),          // "choose"
                20..=39 => (b ^ c ^ d, 0x6ED9EBA1),                  // "parity"
                40..=59 => ((b & c) | (b & d) | (c & d), 0x8F1BBCDC), // "majority"
                _ => (b ^ c ^ d, 0xCA62C1D6),                        // "parity"
            };
            // All arithmetic is mod 2^32; `wrapping_add` says so explicitly
            // (plain `+` would panic on overflow in debug builds).
            let temp = a
                .rotate_left(5)
                .wrapping_add(f)
                .wrapping_add(e)
                .wrapping_add(k)
                .wrapping_add(wt);
            e = d;
            d = c;
            c = b.rotate_left(30);
            b = a;
            a = temp;
        }

        // Fold the block's result into the running state.
        h[0] = h[0].wrapping_add(a);
        h[1] = h[1].wrapping_add(b);
        h[2] = h[2].wrapping_add(c);
        h[3] = h[3].wrapping_add(d);
        h[4] = h[4].wrapping_add(e);
    }

    // Serialise the five state words big-endian.
    let mut out = [0u8; 20];
    for (i, word) in h.iter().enumerate() {
        out[i * 4..i * 4 + 4].copy_from_slice(&word.to_be_bytes());
    }
    out
}

/// Lowercase hex string of the digest — what gets stored in the data file.
pub fn sha1_hex(data: &[u8]) -> String {
    sha1(data).iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // Standard test vectors (RFC 3174 and the usual suspects).
    #[test]
    fn known_digests() {
        assert_eq!(sha1_hex(b""), "da39a3ee5e6b4b0d3255bfef95601890afd80709");
        assert_eq!(sha1_hex(b"abc"), "a9993e364706816aba3e25717850c26c9cd0d89d");
        assert_eq!(
            sha1_hex(b"abcdbcdecdefdefgefghfghighijhijkijkljklmklmnlmnomnopnopq"),
            "84983e441c3bd26ebaae4aa1f95129e5e54670f1"
        );
        assert_eq!(
            sha1_hex(b"The quick brown fox jumps over the lazy dog"),
            "2fd4e1c67a2d28fced849ee1bb76e7391b93eb12"
        );
    }

    /// Lengths around the 56-byte padding boundary are where padding bugs
    /// hide: 55 bytes fits in one block, 56 needs a second block.
    #[test]
    fn padding_boundaries() {
        assert_eq!(sha1_hex(&[b'a'; 55]), "c1c8bbdc22796e28c0e15163d20899b65621d65a");
        assert_eq!(sha1_hex(&[b'a'; 56]), "c2db330f6083854c99d4b5bfb6e8f29f201be699");
        assert_eq!(sha1_hex(&[b'a'; 64]), "0098ba824b5c16427bd7a1122a5a442a25ec644d");
    }

    #[test]
    fn million_a() {
        let data = vec![b'a'; 1_000_000];
        assert_eq!(sha1_hex(&data), "34aa973cd4c4daa4f61eeb2bdbad27316534016f");
    }
}
