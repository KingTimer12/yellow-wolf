//! Deterministic RNGs used by Wolf RPG crypto. State is explicit (no globals).

/// MSVC CRT `srand`/`rand` (LCG, 15-bit output).
#[derive(Debug, Clone)]
pub(crate) struct MsvcRand {
    state: u32,
}

impl MsvcRand {
    pub(crate) fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    pub(crate) fn next(&mut self) -> u32 {
        self.state = self.state.wrapping_mul(214_013).wrapping_add(2_531_011);
        (self.state >> 16) & 0x7FFF
    }
}

/// Standard 32-bit Mersenne Twister (`std::mt19937`).
#[derive(Clone)]
pub(crate) struct Mt19937 {
    mt: [u32; 624],
    index: usize,
}

impl Mt19937 {
    pub(crate) fn new(seed: u32) -> Self {
        let mut mt = [0u32; 624];
        mt[0] = seed;
        for i in 1..624 {
            mt[i] = 1_812_433_253u32
                .wrapping_mul(mt[i - 1] ^ (mt[i - 1] >> 30))
                .wrapping_add(i as u32);
        }
        Self { mt, index: 624 }
    }

    pub(crate) fn next_u32(&mut self) -> u32 {
        if self.index >= 624 {
            for i in 0..624 {
                let y = (self.mt[i] & 0x8000_0000) | (self.mt[(i + 1) % 624] & 0x7FFF_FFFF);
                let mut v = self.mt[(i + 397) % 624] ^ (y >> 1);
                if y & 1 != 0 {
                    v ^= 0x9908_B0DF;
                }
                self.mt[i] = v;
            }
            self.index = 0;
        }
        let mut y = self.mt[self.index];
        self.index += 1;
        y ^= y >> 11;
        y ^= (y << 7) & 0x9D2C_5680;
        y ^= (y << 15) & 0xEFC6_0000;
        y ^ (y >> 18)
    }
}

/// xorshift32 as used by Wolf v3.5 crypto. `new(seed)` mirrors UberWolf's
/// `xorshift32(seed)` reset; every `next` advances one step.
#[derive(Debug, Clone)]
pub(crate) struct XorShift32 {
    state: u32,
}

impl XorShift32 {
    pub(crate) fn new(seed: u32) -> Self {
        Self { state: seed }
    }

    pub(crate) fn next(&mut self) -> u32 {
        self.state ^= self.state << 0xB;
        self.state ^= self.state >> 0x13;
        self.state ^= self.state << 0x7;
        self.state
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn msvc_rand_matches_crt() {
        let mut r = MsvcRand::new(1);
        assert_eq!([r.next(), r.next(), r.next()], [41, 18467, 6334]);
    }

    #[test]
    fn mt19937_reference() {
        let mut m = Mt19937::new(5489);
        assert_eq!(m.next_u32(), 3499211612);
    }
}
