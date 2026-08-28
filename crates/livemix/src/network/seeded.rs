//! A source of nonsense that is the same nonsense every time.
//!
//! The two places livemix reads bytes it did not write — the datagram parser and
//! the handover — are worth throwing rubbish at, and a fuzzer is the usual way. It
//! is also a dependency, a separate build, and a machine somebody has to be
//! watching. This runs with every other test in milliseconds: what it gives up is
//! the coverage-guided search, and what it buys is that a failure comes with a
//! seed and reproduces exactly.
//!
//! If a real fuzzer is ever wanted, the shapes here are what it should generate.

/// A counter-based generator, so a value depends on where it is in the sequence
/// rather than on how the last one turned out.
pub(crate) struct Seeded(u64);

impl Seeded {
    pub(crate) fn new(seed: u64) -> Self {
        // Offset so that a seed of zero is not a sequence of zeroes, which is
        // the one seed somebody types by hand.
        Seeded(seed.wrapping_mul(0x9e37_79b9_7f4a_7c15).wrapping_add(1))
    }

    /// The next value, mixed so that neighbouring seeds do not produce
    /// neighbouring sequences.
    pub(crate) fn next(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9e37_79b9_7f4a_7c15);

        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
        z ^ (z >> 31)
    }

    /// A value below `end`, or zero where there is no room for one.
    pub(crate) fn below(&mut self, end: usize) -> usize {
        match end {
            0 => 0,
            end => (self.next() % end as u64) as usize,
        }
    }

    /// One byte.
    pub(crate) fn byte(&mut self) -> u8 {
        self.next() as u8
    }

    /// `len` bytes of nothing in particular.
    pub(crate) fn bytes(&mut self, len: usize) -> Vec<u8> {
        (0..len).map(|_| self.byte()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::Seeded;

    /// **The same seed is the same sequence**, which is the whole of what this
    /// is for: a failure that cannot be reproduced is a failure nobody can fix.
    #[test]
    fn a_seed_is_a_sequence() {
        let one = Seeded::new(7).bytes(64);
        let two = Seeded::new(7).bytes(64);

        assert_eq!(one, two);
    }

    /// And two seeds are two sequences, including two that are next to each
    /// other — which a generator that only added would get wrong, and which is
    /// what makes a loop over seeds worth running.
    #[test]
    fn two_seeds_are_two_sequences() {
        assert_ne!(Seeded::new(7).bytes(64), Seeded::new(8).bytes(64));
        assert_ne!(Seeded::new(0).bytes(64), Seeded::new(1).bytes(64));

        // Not a sequence of zeroes, which is the one seed somebody types.
        assert!(Seeded::new(0).bytes(64).iter().any(|&byte| byte != 0));
    }

    /// A value below the end, and an end of nothing answered rather than
    /// divided by.
    #[test]
    fn a_value_below_the_end() {
        let mut seeded = Seeded::new(1);

        for _ in 0..1000 {
            assert!(seeded.below(10) < 10);
        }

        assert_eq!(seeded.below(0), 0);
    }
}
