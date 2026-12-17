//! Spatial hash, rebuilt every tick with a counting sort so cell contents are always in unit-id order.

use glam::Vec2;

use crate::terrain::{MAP_HALF, MAP_SIZE};

#[derive(Clone, Copy, Default)]
pub struct GridEntry {
    pub pos: Vec2,
    pub id: u32,
}

pub struct Grid {
    cell: f32,
    n: usize,
    starts: Vec<u32>,
    entries: Vec<GridEntry>,
}

impl Grid {
    pub fn new(cell: f32) -> Self {
        let n = (MAP_SIZE / cell).ceil() as usize;
        Self { cell, n, starts: vec![0; n * n + 1], entries: Vec::new() }
    }

    fn axis(&self, v: f32) -> usize {
        (((v + MAP_HALF) / self.cell).max(0.0) as usize).min(self.n - 1)
    }

    pub fn rebuild(&mut self, items: impl Iterator<Item = GridEntry> + Clone) {
        self.starts.fill(0);
        let mut count = 0;
        for e in items.clone() {
            let c = self.axis(e.pos.y) * self.n + self.axis(e.pos.x);
            self.starts[c + 1] += 1;
            count += 1;
        }
        for i in 1..self.starts.len() {
            self.starts[i] += self.starts[i - 1];
        }
        self.entries.resize(count, GridEntry::default());
        // Use starts[c] as the write cursor, then shift back.
        for e in items {
            let c = self.axis(e.pos.y) * self.n + self.axis(e.pos.x);
            self.entries[self.starts[c] as usize] = e;
            self.starts[c] += 1;
        }
        self.starts.copy_within(0..self.n * self.n, 1);
        self.starts[0] = 0;
    }

    /// Visits every entry in the cells touching the box. Callers do their own exact distance test.
    #[inline]
    pub fn for_each_in_box(&self, min: Vec2, max: Vec2, mut f: impl FnMut(&GridEntry)) {
        let (x0, x1) = (self.axis(min.x), self.axis(max.x));
        for z in self.axis(min.y)..=self.axis(max.y) {
            // Cells in a row are contiguous in memory.
            let a = self.starts[z * self.n + x0] as usize;
            let b = self.starts[z * self.n + x1 + 1] as usize;
            self.entries[a..b].iter().for_each(&mut f);
        }
    }
}
