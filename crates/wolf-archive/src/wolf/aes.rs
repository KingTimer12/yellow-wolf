// Ported from UberWolf (MIT, Copyright (c) 2023 Sinflower), UberWolfLib/WolfCrypt/WolfAes.hpp
//! AES-128 with Wolf's modified key expansion, used in CTR mode.

use super::is_v35;

#[rustfmt::skip]
const SBOX: [u8; 256] = [0x63, 0x7C, 0x77, 0x7B, 0xF2, 0x6B, 0x6F, 0xC5, 0x30, 0x01, 0x67, 0x2B, 0xFE, 0xD7, 0xAB, 0x76, 0xCA, 0x82, 0xC9, 0x7D, 0xFA, 0x59, 0x47, 0xF0, 0xAD, 0xD4, 0xA2, 0xAF, 0x9C, 0xA4, 0x72, 0xC0, 0xB7, 0xFD, 0x93, 0x26, 0x36, 0x3F, 0xF7, 0xCC, 0x34, 0xA5, 0xE5, 0xF1, 0x71, 0xD8, 0x31, 0x15, 0x04, 0xC7, 0x23, 0xC3, 0x18, 0x96, 0x05, 0x9A, 0x07, 0x12, 0x80, 0xE2, 0xEB, 0x27, 0xB2, 0x75, 0x09, 0x83, 0x2C, 0x1A, 0x1B, 0x6E, 0x5A, 0xA0, 0x52, 0x3B, 0xD6, 0xB3, 0x29, 0xE3, 0x2F, 0x84, 0x53, 0xD1, 0x00, 0xED, 0x20, 0xFC, 0xB1, 0x5B, 0x6A, 0xCB, 0xBE, 0x39, 0x4A, 0x4C, 0x58, 0xCF, 0xD0, 0xEF, 0xAA, 0xFB, 0x43, 0x4D, 0x33, 0x85, 0x45, 0xF9, 0x02, 0x7F, 0x50, 0x3C, 0x9F, 0xA8, 0x51, 0xA3, 0x40, 0x8F, 0x92, 0x9D, 0x38, 0xF5, 0xBC, 0xB6, 0xDA, 0x21, 0x10, 0xFF, 0xF3, 0xD2, 0xCD, 0x0C, 0x13, 0xEC, 0x5F, 0x97, 0x44, 0x17, 0xC4, 0xA7, 0x7E, 0x3D, 0x64, 0x5D, 0x19, 0x73, 0x60, 0x81, 0x4F, 0xDC, 0x22, 0x2A, 0x90, 0x88, 0x46, 0xEE, 0xB8, 0x14, 0xDE, 0x5E, 0x0B, 0xDB, 0xE0, 0x32, 0x3A, 0x0A, 0x49, 0x06, 0x24, 0x5C, 0xC2, 0xD3, 0xAC, 0x62, 0x91, 0x95, 0xE4, 0x79, 0xE7, 0xC8, 0x37, 0x6D, 0x8D, 0xD5, 0x4E, 0xA9, 0x6C, 0x56, 0xF4, 0xEA, 0x65, 0x7A, 0xAE, 0x08, 0xBA, 0x78, 0x25, 0x2E, 0x1C, 0xA6, 0xB4, 0xC6, 0xE8, 0xDD, 0x74, 0x1F, 0x4B, 0xBD, 0x8B, 0x8A, 0x70, 0x3E, 0xB5, 0x66, 0x48, 0x03, 0xF6, 0x0E, 0x61, 0x35, 0x57, 0xB9, 0x86, 0xC1, 0x1D, 0x9E, 0xE1, 0xF8, 0x98, 0x11, 0x69, 0xD9, 0x8E, 0x94, 0x9B, 0x1E, 0x87, 0xE9, 0xCE, 0x55, 0x28, 0xDF, 0x8C, 0xA1, 0x89, 0x0D, 0xBF, 0xE6, 0x42, 0x68, 0x41, 0x99, 0x2D, 0x0F, 0xB0, 0x54, 0xBB, 0x16];
const RCON: [u8; 11] = [0x8D, 0x01, 0x02, 0x04, 0x08, 0x10, 0x20, 0x40, 0x80, 0x1B, 0x36];
const PW_SIZE: usize = 15;
const ROUNDS: usize = 10;

/// AES-128-CTR keyed from an archive password (header reserve bytes).
pub(crate) struct WolfAes {
    round_key: [u8; 176],
    iv: [u8; 16],
}

fn key_expansion(key: &[u8; 16]) -> [u8; 176] {
    let mut rk = [0u8; 176];
    rk[..16].copy_from_slice(key);
    for i in 4..44 {
        let k = (i - 1) * 4;
        let mut t = [rk[k], rk[k + 1], rk[k + 2], rk[k + 3]];
        if i % 4 == 0 {
            t.rotate_left(1);
            t[0] = SBOX[usize::from(t[0])] ^ RCON[i / 4];
            t[1] = SBOX[usize::from(t[1])] >> 4;
            t[2] = !SBOX[usize::from(t[2])];
            t[3] = SBOX[usize::from(t[3])].rotate_right(7);
        }
        let (j, k) = (i * 4, (i - 4) * 4);
        for n in 0..4 {
            rk[j + n] = rk[k + n] ^ t[n];
        }
    }
    rk
}

fn xtime(x: u8) -> u8 {
    (x << 1) ^ (((x >> 7) & 1) * 0x1B)
}

fn encrypt_block(state: &mut [u8; 16], rk: &[u8; 176]) {
    let add = |s: &mut [u8; 16], r: usize| {
        for i in 0..16 {
            s[i] ^= rk[r * 16 + i];
        }
    };
    let sub = |s: &mut [u8; 16]| {
        for b in s.iter_mut() {
            *b = SBOX[usize::from(*b)];
        }
    };
    let shift = |s: &mut [u8; 16]| {
        let o = *s;
        for c in 0..4 {
            for r in 0..4 {
                s[c * 4 + r] = o[((c + r) % 4) * 4 + r];
            }
        }
    };
    let mix = |s: &mut [u8; 16]| {
        for c in s.as_chunks_mut::<4>().0 {
            let t = c[0];
            let tmp = c[0] ^ c[1] ^ c[2] ^ c[3];
            c[0] ^= tmp ^ xtime(c[0] ^ c[1]);
            c[1] ^= tmp ^ xtime(c[1] ^ c[2]);
            c[2] ^= tmp ^ xtime(c[2] ^ c[3]);
            c[3] ^= tmp ^ xtime(c[3] ^ t);
        }
    };
    add(state, 0);
    for round in 1..ROUNDS {
        sub(state);
        shift(state);
        mix(state);
        add(state, round);
    }
    sub(state);
    shift(state);
    add(state, ROUNDS);
}

impl WolfAes {
    /// Port of `initAES128`. `pro_key` is all zeros outside Wolf Pro.
    pub(crate) fn new(pwd: &[u8; 15], cv: u16, pro_key: [u8; 4]) -> WolfAes {
        let mut key = [0u8; 16];
        let mut iv = [0u8; 16];
        let pw = |i: usize| u32::from(pwd[i]);
        let pk = |i: usize| u32::from(pro_key[i]);
        for i in 0..PW_SIZE {
            let iu = i as u32;
            if is_v35(cv) {
                let elem = pk(i % 4);
                let idx_key = (((iu * (elem % 5 + 7)) ^ (3 * pw(i))) % 15) as usize;
                let idx_iv = (((iu * ((pk((i + 1) % 4) % 7) + 0xB)) ^ (5 * pw((i + 3) % 15))) % 15) as usize;
                key[i] ^= (((iu ^ elem) + (pw(idx_key) << (i % 3))) % 0xFB) as u8;
                iv[i] ^= (((pw(idx_iv) >> (i % 2)) + ((iu * iu) ^ pk((i + 2) % 4))) % 0xF6) as u8;
                key[PW_SIZE] ^= ((7 * (pw(i) + ((iu + 1) ^ elem))) % 0xFD) as u8;
                let v = pw(i).wrapping_sub((iu * 2) ^ pk((i + 2) % 4)) as u16;
                iv[PW_SIZE] ^= ((11 * u32::from(v)) % 0x100) as u8;
            } else if cv == 0x3F2 {
                key[i] ^= (pw((i * 7) % 15) + pk(i & 3)).wrapping_mul(iu * iu) as u8;
                iv[i] ^= (pw((i * 11) % 15) + pk((i + 2) % 4)).wrapping_sub(iu * iu) as u8;
                key[PW_SIZE] ^= (iu * 3 + pw(i) + pk(i & 3)) as u8;
                iv[PW_SIZE] ^= (iu * 5 + pw(i) + pk((i + 2) % 4)) as u8;
            } else {
                key[i] ^= (pw((i * 7) % 15) + iu * iu) as u8;
                iv[i] ^= pw((i * 11) % 15).wrapping_sub(iu * iu) as u8;
                key[PW_SIZE] ^= (pw(i) + iu * 3) as u8;
                iv[PW_SIZE] ^= (pw(i) + iu * 5) as u8;
            }
        }
        key[0] ^= pro_key[0];
        iv[10] ^= pro_key[0];
        key[4] ^= pro_key[1];
        iv[1] ^= pro_key[1];
        key[8] ^= pro_key[2];
        iv[4] ^= pro_key[2];
        key[12] ^= pro_key[3];
        iv[7] ^= pro_key[3];
        WolfAes { round_key: key_expansion(&key), iv }
    }

    /// CTR keystream XOR. Like UberWolf's `aesCtrXCrypt`, every call starts a
    /// fresh block from the current counter (leftover keystream is dropped).
    pub(crate) fn ctr_apply(&mut self, data: &mut [u8]) {
        for chunk in data.chunks_mut(16) {
            let mut block = self.iv;
            encrypt_block(&mut block, &self.round_key);
            for b in self.iv.iter_mut().rev() {
                *b = b.wrapping_add(1);
                if *b != 0 {
                    break;
                }
            }
            for (d, k) in chunk.iter_mut().zip(block) {
                *d ^= k;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ctr_is_involution() {
        let pwd = [9u8; 15];
        let mut d: Vec<u8> = (0..100u8).collect();
        WolfAes::new(&pwd, 0x14B, [0; 4]).ctr_apply(&mut d);
        assert_ne!(d, (0..100u8).collect::<Vec<_>>());
        WolfAes::new(&pwd, 0x14B, [0; 4]).ctr_apply(&mut d);
        assert_eq!(d, (0..100u8).collect::<Vec<_>>());
    }

    #[test]
    fn ctr_restarts_block_on_each_call() {
        // 20 bytes in one call == 16 + 4 split? No: each call begins a fresh block
        // from the advanced counter, so bytes 16..20 match between both ways,
        // but a 10 + 10 split differs from one 20-byte call at bytes 10..16.
        let pwd = [1u8; 15];
        let mut one = vec![0u8; 32];
        WolfAes::new(&pwd, 0x14B, [0; 4]).ctr_apply(&mut one);
        let mut a = WolfAes::new(&pwd, 0x14B, [0; 4]);
        let mut first = vec![0u8; 10];
        let mut second = vec![0u8; 16];
        a.ctr_apply(&mut first);
        a.ctr_apply(&mut second);
        assert_eq!(&first[..], &one[..10]);
        assert_eq!(&second[..], &one[16..32]);
    }
}
