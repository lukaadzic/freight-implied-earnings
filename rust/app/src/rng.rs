//! numpy's `default_rng(seed)`: SeedSequence feeding PCG64, plus the two draws the pipeline uses,
//! `integers(0, n, size)` and `permutation`. Same seed, same stream, bit for bit.

const INIT_A: u32 = 0x43b0_d7e5;
const MULT_A: u32 = 0x931e_8875;
const INIT_B: u32 = 0x8b51_f9dd;
const MULT_B: u32 = 0x58f3_8ded;
const MIX_MULT_L: u32 = 0xca01_f9dd;
const MIX_MULT_R: u32 = 0x4973_f715;
const PCG_MULT: u128 = 0x2360_ed05_1fc6_5da4_4385_df64_9fcc_f645;

fn hashmix(value: u32, hash_const: &mut u32) -> u32 {
    let mut value = value ^ *hash_const;
    *hash_const = hash_const.wrapping_mul(MULT_A);
    value = value.wrapping_mul(*hash_const);
    value ^ (value >> 16)
}

fn mix(x: u32, y: u32) -> u32 {
    let r = MIX_MULT_L
        .wrapping_mul(x)
        .wrapping_sub(MIX_MULT_R.wrapping_mul(y));
    r ^ (r >> 16)
}

/// `SeedSequence(seed).generate_state(4, np.uint64)`, for a seed below 2**32.
fn seed_state(seed: u32) -> [u64; 4] {
    let mut hash_const = INIT_A;
    let mut pool = [0u32; 4];
    for (i, word) in pool.iter_mut().enumerate() {
        *word = hashmix(if i == 0 { seed } else { 0 }, &mut hash_const);
    }
    for src in 0..4 {
        for dst in 0..4 {
            if src != dst {
                let h = hashmix(pool[src], &mut hash_const);
                pool[dst] = mix(pool[dst], h);
            }
        }
    }
    let mut hash_const = INIT_B;
    let mut words = [0u32; 8];
    for (i, word) in words.iter_mut().enumerate() {
        let mut v = pool[i % 4] ^ hash_const;
        hash_const = hash_const.wrapping_mul(MULT_B);
        v = v.wrapping_mul(hash_const);
        *word = v ^ (v >> 16);
    }
    std::array::from_fn(|i| u64::from(words[2 * i]) | (u64::from(words[2 * i + 1]) << 32))
}

pub struct Rng {
    state: u128,
    inc: u128,
    /// PCG64 hands out 32-bit draws in pairs: the high half of a 64-bit draw waits here.
    spare: Option<u32>,
}

impl Rng {
    pub fn new(seed: u32) -> Rng {
        let s = seed_state(seed);
        let initstate = (u128::from(s[0]) << 64) | u128::from(s[1]);
        let initseq = (u128::from(s[2]) << 64) | u128::from(s[3]);
        let mut rng = Rng {
            state: 0,
            inc: (initseq << 1) | 1,
            spare: None,
        };
        rng.step();
        rng.state = rng.state.wrapping_add(initstate);
        rng.step();
        rng
    }

    fn step(&mut self) {
        self.state = self.state.wrapping_mul(PCG_MULT).wrapping_add(self.inc);
    }

    /// XSL-RR output of the next state.
    pub fn next_u64(&mut self) -> u64 {
        self.step();
        let s = self.state;
        ((s >> 64) as u64 ^ s as u64).rotate_right((s >> 122) as u32)
    }

    fn next_u32(&mut self) -> u32 {
        if let Some(v) = self.spare.take() {
            return v;
        }
        let next = self.next_u64();
        self.spare = Some((next >> 32) as u32);
        next as u32
    }

    /// `integers(0, n, size=count)`: Lemire's bounded draw on 32 bits, as numpy does for any
    /// range that fits.
    pub fn integers(&mut self, n: usize, count: usize) -> Vec<usize> {
        assert!((1..=1 << 32).contains(&n), "range must fit in 32 bits");
        let rng = (n - 1) as u32;
        (0..count)
            .map(|_| match rng {
                0 => 0,
                u32::MAX => self.next_u32() as usize,
                _ => {
                    let excl = u64::from(rng) + 1;
                    let mut m = u64::from(self.next_u32()) * excl;
                    if (m as u32 as u64) < excl {
                        let threshold = (u32::MAX - rng) as u64 % excl;
                        while (m as u32 as u64) < threshold {
                            m = u64::from(self.next_u32()) * excl;
                        }
                    }
                    (m >> 32) as usize
                }
            })
            .collect()
    }

    /// `random_interval`: uniform on 0..=max by masked rejection.
    fn interval(&mut self, max: usize) -> usize {
        if max == 0 {
            return 0;
        }
        let mask = u64::MAX >> (max as u64).leading_zeros();
        loop {
            let v = if max <= u32::MAX as usize {
                u64::from(self.next_u32()) & mask
            } else {
                self.next_u64() & mask
            };
            if v <= max as u64 {
                return v as usize;
            }
        }
    }

    /// `permutation(values)`: a shuffled copy, Fisher-Yates from the back.
    pub fn permutation<T: Copy>(&mut self, values: &[T]) -> Vec<T> {
        let mut out = values.to_vec();
        for i in (1..out.len()).rev() {
            let j = self.interval(i);
            out.swap(i, j);
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn matches_numpy_default_rng() {
        // np.random.default_rng(0).random()
        let mut rng = Rng::new(0);
        let x = (rng.next_u64() >> 11) as f64 * (1.0 / (1u64 << 53) as f64);
        assert_eq!(x, 0.6369616873214543);
    }
}
