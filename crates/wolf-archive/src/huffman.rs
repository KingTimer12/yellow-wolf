//! DxLib Huffman decoder (`Huffman_Decode`).

use crate::ArchiveError;

const ERR: ArchiveError = ArchiveError::Corrupt("huffman");
const ROOT: usize = 510;
/// Upper bound for preallocation; sizes come from untrusted data.
const MAX_PREALLOC: usize = 64 << 20;

/// MSB-first bit reader used for the Huffman header.
struct HeaderBits<'a> {
    buf: &'a [u8],
    bit: usize,
}

impl HeaderBits<'_> {
    fn read(&mut self, n: u32) -> Result<u64, ArchiveError> {
        let mut v = 0u64;
        for _ in 0..n {
            let byte = *self.buf.get(self.bit / 8).ok_or(ERR)?;
            v = (v << 1) | u64::from((byte >> (7 - (self.bit % 8))) & 1);
            self.bit += 1;
        }
        Ok(v)
    }

    fn bytes_used(&self) -> usize {
        self.bit.div_ceil(8)
    }
}

/// Decodes a DxLib Huffman block.
pub(crate) fn huffman_decode(src: &[u8]) -> Result<Vec<u8>, ArchiveError> {
    let mut hb = HeaderBits { buf: src, bit: 0 };
    let n = hb.read(6)? as u32 + 1;
    let original_size = usize::try_from(hb.read(n)?).map_err(|_| ERR)?;
    let n = hb.read(6)? as u32 + 1;
    let _press_size = hb.read(n)?;

    let mut weight = [0u64; 511];
    let mut prev: u16 = 0;
    for (i, w) in weight.iter_mut().take(256).enumerate() {
        let bits = (hb.read(3)? as u32 + 1) * 2;
        let minus = hb.read(1)? == 1;
        let delta = hb.read(bits)? as u16;
        prev = if i == 0 {
            delta
        } else if minus {
            prev.wrapping_sub(delta)
        } else {
            prev.wrapping_add(delta)
        };
        *w = u64::from(prev);
    }
    let payload = &src[hb.bytes_used()..];

    // Build the tree exactly like DxLib (strict `>` comparisons, ascending scan).
    let mut parent = [usize::MAX; 511];
    let mut child = [[0usize; 2]; 511];
    for next in 256..511 {
        let (mut min1, mut min2) = (usize::MAX, usize::MAX);
        for n in 0..next {
            if parent[n] != usize::MAX {
                continue;
            }
            if min1 == usize::MAX || weight[min1] > weight[n] {
                min2 = min1;
                min1 = n;
            } else if min2 == usize::MAX || weight[min2] > weight[n] {
                min2 = n;
            }
        }
        weight[next] = weight[min1] + weight[min2];
        child[next] = [min1, min2];
        parent[min1] = next;
        parent[min2] = next;
    }

    let mut out = Vec::with_capacity(original_size.min(MAX_PREALLOC));
    let mut bit = 0usize;
    while out.len() < original_size {
        if bit / 8 >= payload.len() {
            return Err(ERR);
        }
        let mut node = ROOT;
        while node > 255 {
            let byte = *payload.get(bit / 8).ok_or(ERR)?;
            node = child[node][usize::from((byte >> (bit % 8)) & 1)];
            bit += 1;
        }
        out.push(node as u8);
    }
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn huffman_huge_declared_size_is_error_not_abort() {
        // 6 bits = 63 (64-bit size), then 64 one-bits: original size = u64::MAX.
        let mut src = vec![0b1111_1111u8; 9];
        src.extend_from_slice(&[0u8; 300]);
        assert!(huffman_decode(&src).is_err());
    }

    #[test]
    fn huffman_truncated_is_error() {
        assert!(huffman_decode(&[0xFF]).is_err());
        assert!(huffman_decode(&[]).is_err());
    }
}
