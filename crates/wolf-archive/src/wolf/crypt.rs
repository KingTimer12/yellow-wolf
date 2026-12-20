// Ported from UberWolf (MIT, Copyright (c) 2023 Sinflower), UberWolfLib/WolfCrypt/WolfCrypt.hpp
//! Wolf v3.x stream table (`initWolfCrypt`, `wolfCrypt`) and header address crypto.

use super::is_v35;
use crate::rng::MsvcRand;

/// Port of `cryptAddresses`: XORs the four table addresses (header bytes 8..40)
/// using the archive password (header bytes 49..64).
pub(crate) fn crypt_addresses(header: &mut [u8; 64], cv: u16) {
    let mut pwd = [0u8; 15];
    pwd.copy_from_slice(&header[49..64]);
    let p = |i: usize| u32::from(pwd[i]);
    let xor16 = |h: &mut [u8; 64], word: usize, v: u32| {
        let o = 8 + word * 2;
        let w = u16::from_le_bytes([h[o], h[o + 1]]) ^ (v as u16);
        h[o..o + 2].copy_from_slice(&w.to_le_bytes());
    };
    if is_v35(cv) {
        let mut r = MsvcRand::new(0xC + p(9) * p(10) + p(3));
        for field in 0..2 {
            for j in (0..4).rev() {
                xor16(header, field * 4 + j, r.next());
            }
        }
        let r0 = u64::from(r.next()) << 17;
        let r1 = u64::from(r.next()) << 31;
        let v0 = (r0 as u32) | (r1 as u32) | r.next();
        let v1 = ((r0 >> 32) | (r1 >> 32)) as u32;
        let lo = u32::from_le_bytes([header[24], header[25], header[26], header[27]]) ^ v0;
        let hi = u32::from_le_bytes([header[28], header[29], header[30], header[31]]) ^ v1;
        header[24..28].copy_from_slice(&lo.to_le_bytes());
        header[28..32].copy_from_slice(&hi.to_le_bytes());
        for j in (0..4).rev() {
            xor16(header, 12 + j, r.next());
        }
    } else {
        let mut r = MsvcRand::new(p(0) + p(7) * p(12));
        for field in 0..4 {
            for j in (0..4).rev() {
                xor16(header, field * 4 + j, r.next());
            }
        }
    }
}

/// The 768-byte table built by `initWolfCrypt`.
pub(crate) struct WolfTable {
    table: [u8; 768],
    cv: u16,
}

fn salt_of(key_string: &[u8]) -> [u8; 128] {
    let mut salt = [0u8; 128];
    if key_string.is_empty() {
        return salt;
    }
    let len = key_string.len();
    for (i, s) in salt.iter_mut().enumerate() {
        *s = ((i / len) as u8).wrapping_add(key_string[i % len]);
    }
    salt
}

impl WolfTable {
    /// Port of `initWolfCrypt`. `other = true` builds the whole-file pre-pass
    /// table (with salt rewrite); `other = false` the table for archive reads.
    pub(crate) fn new(cv: u16, pwd: &[u8; 15], key_string: &[u8], other: bool, key2: Option<&[u8; 4]>) -> WolfTable {
        let mut s3: u8 = 0;
        let (len, rot) = if other { (pwd[8] / 4, 2) } else { (pwd[11] / 3, 3) };
        for i in 0..len {
            s3 = i ^ (s3 ^ pwd[usize::from(i) % 15]).rotate_right(rot);
        }
        let seed = u32::from(pwd[2]) * u32::from(pwd[5]) + u32::from(pwd[12]) + u32::from(s3);
        let mut r = MsvcRand::new(seed);
        let mut fac = [0u8; 3];
        fac[usize::from(s3 % 3)] = (r.next() % 256) as u8;
        if !other && is_v35(cv) {
            fac[1] = (r.next() % 0xFB) as u8;
        }
        let mut t = [0u8; 768];
        for i in 0..256 {
            let rn = r.next();
            t[i] = fac[0] ^ (r.next() as u8);
            t[i + 256] = fac[1] ^ ((rn >> 8) as u8);
            t[i + 512] = fac[2] ^ (rn as u8);
        }
        if let Some(k2) = key2 {
            for j in 0..128 {
                let rn = r.next();
                t[j] ^= s3 ^ k2[2] ^ ((rn >> 8) as u8);
                t[j + 256] ^= s3 ^ k2[0] ^ (rn as u8);
            }
        }
        if other {
            let salt = if cv == 0x15E { salt_of(b"958") } else { salt_of(key_string) };
            let mut mod_factor: u32 = 7;
            if is_v35(cv) {
                s3 = s3.wrapping_add(0x22);
                mod_factor = 16;
            }
            let old_rules = cv < 0x154 || (cv > 0x3E8 && cv < 0x3FC);
            for i in 0..3usize {
                let mut tt = i32::from(s3);
                for j in 0..256usize {
                    let cur_s = salt[j & 0x7F];
                    let cur_s2 = salt[(j + i) % 0x80];
                    let cur_k = t[i * 256 + j];
                    let s_x_k = cur_s ^ cur_k;
                    let round = ((u32::from(cur_s2) | (u32::from(cur_s) << 8)) % mod_factor) as u8;
                    let mut new_k = s_x_k;
                    let mut skip = false;
                    match round {
                        1 if cur_s2 % 0xB == 0 => new_k = cur_k,
                        2 if cur_s % 0x1D == 0 => new_k = !s_x_k,
                        3 if (usize::from(round) + j) % 0x25 == 0 => new_k = cur_s2 ^ s_x_k,
                        4 if (u32::from(cur_s) + u32::from(cur_s2)) % 97 == 0 => new_k = cur_s.wrapping_add(s_x_k),
                        5 if (j * usize::from(round)) % 0x7B == 0 => new_k = s_x_k ^ (tt as u8),
                        6 if cur_s == 0xFF && cur_s2 == 0 => {
                            new_k = 0;
                            skip = true;
                        }
                        7 if !old_rules && ((usize::from(round) + j) % 0x33 == 0 || cv >= 0x3FC) => new_k ^= cur_s,
                        8 if !old_rules && (cur_s % 0x1D == 0 || cv >= 0x3FC) => new_k ^= cur_s,
                        _ => {}
                    }
                    if (j + i) % (usize::from(cur_s % 5) + 1) == 0 {
                        new_k ^= tt as u8;
                    } else if skip {
                        new_k = !s_x_k;
                    }
                    t[i * 256 + j] = new_k;
                    tt += i as i32;
                }
            }
        }
        WolfTable { table: t, cv }
    }

    /// Port of `wolfCrypt`: XORs `data`, which starts at stream position `pos`.
    pub(crate) fn xor(&self, data: &mut [u8], pos: u64) {
        let t = &self.table;
        let mut a = (pos % 256) as usize;
        let mut b = (pos / 256 % 256) as usize;
        if is_v35(self.cv) {
            let mut m = [0u8; 512];
            for (i, v) in m.iter_mut().enumerate() {
                *v = t[i % 256] ^ ((7 * i) as u8);
            }
            for d in data {
                *d ^= m[a] ^ m[b + 256];
                a += 1;
                if a == 256 {
                    a = 0;
                    b = (b + 1) % 256;
                }
            }
        } else {
            let mut c = (pos / 0x10000 % 256) as usize;
            for d in data {
                *d ^= t[a] ^ t[b + 256] ^ t[c + 512];
                a += 1;
                if a == 256 {
                    a = 0;
                    b += 1;
                    if b == 256 {
                        b = 0;
                        c = (c + 1) % 256;
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wolf_table_xor_is_involution() {
        for cv in [0x14B, 0x15E] {
            let t = WolfTable::new(cv, &[7u8; 15], b"abc", false, None);
            let mut d = vec![1u8; 300];
            t.xor(&mut d, 1000);
            assert_ne!(d, vec![1u8; 300]);
            t.xor(&mut d, 1000);
            assert_eq!(d, vec![1u8; 300]);
        }
    }

    #[test]
    fn wolf_table_xor_is_positional() {
        let t = WolfTable::new(0x14B, &[3u8; 15], b"abc", true, None);
        let mut whole = vec![0u8; 600];
        t.xor(&mut whole, 70_000);
        let mut tail = vec![0u8; 100];
        t.xor(&mut tail, 70_500);
        assert_eq!(&whole[500..], &tail[..]);
    }

    #[test]
    fn crypt_addresses_is_involution_and_keeps_rest() {
        let mut h = [0u8; 64];
        for (i, b) in h.iter_mut().enumerate() {
            *b = i as u8;
        }
        let orig = h;
        crypt_addresses(&mut h, 0x14B);
        assert_eq!(&h[..8], &orig[..8]);
        assert_eq!(&h[40..], &orig[40..]);
        assert_ne!(&h[8..40], &orig[8..40]);
        crypt_addresses(&mut h, 0x14B);
        assert_eq!(h, orig);
    }
}
