use rand::{Rng, SeedableRng};
use rand_chacha::ChaCha8Rng;

/// A reproducible stream for one unit on one tick. Because the stream depends only on
/// (seed, tick, id), it does not matter which thread or in what order units are updated.
pub struct UnitRng(ChaCha8Rng);

impl UnitRng {
    pub fn new(seed: u64, tick: u32, id: u32) -> Self {
        let mut rng = ChaCha8Rng::seed_from_u64(seed ^ ((tick as u64) << 32));
        rng.set_stream(id as u64);
        Self(rng)
    }

    /// Uniform in [0, 1).
    pub fn unit(&mut self) -> f32 {
        (self.0.next_u32() >> 8) as f32 / (1u32 << 24) as f32
    }

    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.unit()
    }

    /// Roughly normal, mean 0, standard deviation about 1.
    pub fn bell(&mut self) -> f32 {
        (self.unit() + self.unit() + self.unit() + self.unit() - 2.0) * 1.73
    }
}
