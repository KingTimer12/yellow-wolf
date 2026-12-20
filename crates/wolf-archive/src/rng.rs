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
}
