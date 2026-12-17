//! Heightmap canyon: one 4 x 4 km sector. The canyon runs along X, the two armies meet near X = 0.

use bevy_ecs::prelude::*;
use glam::{Vec2, Vec3};

pub const MAP_SIZE: f32 = 4096.0;
pub const MAP_HALF: f32 = MAP_SIZE * 0.5;
pub const HEIGHT_CELL: f32 = 8.0;
pub const HEIGHT_N: usize = (MAP_SIZE / HEIGHT_CELL) as usize + 1;

/// World space is Y up; the ground plane is XZ and `Vec2` ground positions are `(x, z)`.
#[derive(Resource)]
pub struct Terrain {
    pub heights: Vec<f32>,
}

fn smoothstep(a: f32, b: f32, x: f32) -> f32 {
    let t = ((x - a) / (b - a)).clamp(0.0, 1.0);
    t * t * (3.0 - 2.0 * t)
}

fn lattice(seed: u64, x: i32, z: i32) -> f32 {
    let mut h = seed
        ^ (x as u32 as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15)
        ^ (z as u32 as u64).wrapping_mul(0xC2B2_AE3D_27D4_EB4F);
    h = (h ^ (h >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    h = (h ^ (h >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    ((h ^ (h >> 31)) >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
}

fn value_noise(seed: u64, p: Vec2) -> f32 {
    let c = p.floor();
    let f = p - c;
    let f = f * f * (Vec2::splat(3.0) - 2.0 * f);
    let (x, z) = (c.x as i32, c.y as i32);
    let a = lattice(seed, x, z);
    let b = lattice(seed, x + 1, z);
    let c = lattice(seed, x, z + 1);
    let d = lattice(seed, x + 1, z + 1);
    (a + (b - a) * f.x) * (1.0 - f.y) + (c + (d - c) * f.x) * f.y
}

pub fn canyon_center(x: f32) -> f32 {
    250.0 * (x / 700.0).sin() + 120.0 * (x / 310.0 + 1.3).sin()
}

impl Terrain {
    pub fn canyon(seed: u64) -> Self {
        let mut heights = Vec::with_capacity(HEIGHT_N * HEIGHT_N);
        for iz in 0..HEIGHT_N {
            for ix in 0..HEIGHT_N {
                let x = ix as f32 * HEIGHT_CELL - MAP_HALF;
                let z = iz as f32 * HEIGHT_CELL - MAP_HALF;
                let d = (z - canyon_center(x)).abs();
                let half_width = 430.0 + 80.0 * (x / 500.0).sin();
                // Walls are steep except at three ramps, where vehicles can climb to the plateau.
                let ramp = [-900.0f32, 0.0, 900.0]
                    .iter()
                    .map(|r| 1.0 - smoothstep(70.0, 190.0, (x - r).abs()))
                    .fold(0.0, f32::max);
                let run = 240.0 + 520.0 * ramp;
                let wall = smoothstep(half_width, half_width + run, d);
                let p = Vec2::new(x, z);
                let noise = value_noise(seed, p / 260.0)
                    + 0.5 * value_noise(seed ^ 1, p / 120.0)
                    + 0.2 * value_noise(seed ^ 2, p / 45.0);
                let river = 5.0 * (1.0 - smoothstep(14.0, 45.0, d));
                heights.push(wall * 170.0 + noise * (5.0 + 9.0 * wall) - river);
            }
        }
        Self { heights }
    }

    #[inline]
    pub fn height(&self, p: Vec2) -> f32 {
        let g = ((p + MAP_HALF) / HEIGHT_CELL).clamp(Vec2::ZERO, Vec2::splat((HEIGHT_N - 1) as f32 - 0.001));
        let (ix, iz) = (g.x as usize, g.y as usize);
        let (fx, fz) = (g.x - ix as f32, g.y - iz as f32);
        let i = iz * HEIGHT_N + ix;
        let h = &self.heights;
        let a = h[i] + (h[i + 1] - h[i]) * fx;
        let b = h[i + HEIGHT_N] + (h[i + HEIGHT_N + 1] - h[i + HEIGHT_N]) * fx;
        a + (b - a) * fz
    }

    pub fn normal(&self, p: Vec2) -> Vec3 {
        let e = HEIGHT_CELL;
        let dx = self.height(p + Vec2::new(e, 0.0)) - self.height(p - Vec2::new(e, 0.0));
        let dz = self.height(p + Vec2::new(0.0, e)) - self.height(p - Vec2::new(0.0, e));
        Vec3::new(-dx, 2.0 * e, -dz).normalize()
    }

    /// Rise over run.
    pub fn slope(&self, p: Vec2) -> f32 {
        let n = self.normal(p);
        (1.0 / (n.y * n.y) - 1.0).max(0.0).sqrt()
    }

    /// True if nothing on the heightmap blocks the straight line between two eye points.
    pub fn line_of_sight(&self, from: Vec3, to: Vec3) -> bool {
        let delta = to - from;
        let steps = (delta.length() / 14.0).ceil().max(1.0);
        let step = delta / steps;
        let mut p = from;
        for _ in 1..steps as u32 {
            p += step;
            if p.y < self.height(Vec2::new(p.x, p.z)) {
                return false;
            }
        }
        true
    }
}
