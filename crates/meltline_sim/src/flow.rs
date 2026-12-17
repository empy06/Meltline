//! Flow fields: one shared field per destination and movement class, instead of A* per unit.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BinaryHeap};
use std::sync::Arc;

use bevy_ecs::prelude::*;
use bevy_tasks::{AsyncComputeTaskPool, Task, TaskPool, block_on};
use glam::Vec2;

use crate::terrain::{MAP_HALF, MAP_SIZE, Terrain};

pub const FLOW_CELL: f32 = 16.0;
pub const FLOW_N: usize = (MAP_SIZE / FLOW_CELL) as usize;

/// Cost of crossing each cell, in tenths of a flat cell. 0 means impassable.
pub struct CostMap(Vec<u16>);

impl CostMap {
    pub fn new(terrain: &Terrain, max_slope: f32) -> Self {
        let mut cost = Vec::with_capacity(FLOW_N * FLOW_N);
        for i in 0..FLOW_N * FLOW_N {
            let s = terrain.slope(cell_center(i));
            let edge = i % FLOW_N == 0 || i % FLOW_N == FLOW_N - 1 || i / FLOW_N == 0 || i / FLOW_N == FLOW_N - 1;
            cost.push(if s > max_slope || edge { 0 } else { (10.0 * (1.0 + 5.0 * s)) as u16 });
        }
        Self(cost)
    }

    /// The passable cell nearest to `p`.
    pub fn snap(&self, p: Vec2) -> Vec2 {
        (0..FLOW_N * FLOW_N)
            .filter(|&i| self.0[i] != 0 && self.0[i] < 16)
            .map(cell_center)
            .min_by(|a, b| a.distance_squared(p).total_cmp(&b.distance_squared(p)))
            .unwrap_or(p)
    }
}

fn cell_center(i: usize) -> Vec2 {
    Vec2::new((i % FLOW_N) as f32 + 0.5, (i / FLOW_N) as f32 + 0.5) * FLOW_CELL - MAP_HALF
}

fn cell_of(p: Vec2) -> usize {
    let g = ((p + MAP_HALF) / FLOW_CELL).clamp(Vec2::ZERO, Vec2::splat(FLOW_N as f32 - 1.0));
    g.y as usize * FLOW_N + g.x as usize
}

const NEIGHBOURS: [(i32, i32); 8] = [(1, 0), (0, 1), (-1, 0), (0, -1), (1, 1), (-1, 1), (-1, -1), (1, -1)];

pub struct FlowField {
    pub goal: Vec2,
    dirs: Vec<[i8; 2]>,
}

impl FlowField {
    /// Dijkstra outward from the goal, then each cell points at its cheapest neighbour.
    /// Integer costs and a cell-index tie-break keep the result identical on every run.
    pub fn build(cost: &CostMap, goal: Vec2) -> Self {
        const FAR: u32 = u32::MAX;
        let mut dist = vec![FAR; FLOW_N * FLOW_N];
        let mut heap = BinaryHeap::new();
        let start = cell_of(goal);
        dist[start] = 0;
        heap.push(Reverse((0u32, start as u32)));
        while let Some(Reverse((d, i))) = heap.pop() {
            let i = i as usize;
            if d > dist[i] {
                continue;
            }
            for (k, j) in neighbours(i) {
                let c = cost.0[j] as u32;
                if c == 0 {
                    continue;
                }
                let nd = d + if k < 4 { c * 10 } else { c * 14 };
                if nd < dist[j] {
                    dist[j] = nd;
                    heap.push(Reverse((nd, j as u32)));
                }
            }
        }
        let dirs = (0..FLOW_N * FLOW_N)
            .map(|i| {
                // Impassable cells also point at their best neighbour, so a unit pushed onto one gets off it.
                let best = neighbours(i).filter(|&(_, j)| dist[j] < dist[i]).min_by_key(|&(_, j)| (dist[j], j));
                match best {
                    Some((k, _)) if i != start => {
                        let (x, z) = NEIGHBOURS[k];
                        let v = Vec2::new(x as f32, z as f32).normalize() * 127.0;
                        [v.x as i8, v.y as i8]
                    }
                    _ => [0, 0],
                }
            })
            .collect();
        Self { goal, dirs }
    }

    /// Direction of travel at `p`, blended across the four nearest cells. Not normalised.
    #[inline]
    pub fn sample(&self, p: Vec2) -> Vec2 {
        let g = ((p + MAP_HALF) / FLOW_CELL - 0.5).clamp(Vec2::ZERO, Vec2::splat(FLOW_N as f32 - 1.001));
        let (x, z) = (g.x as usize, g.y as usize);
        let f = g - Vec2::new(x as f32, z as f32);
        let at = |x: usize, z: usize| {
            let d = self.dirs[z * FLOW_N + x];
            Vec2::new(d[0] as f32, d[1] as f32)
        };
        let a = at(x, z).lerp(at(x + 1, z), f.x);
        let b = at(x, z + 1).lerp(at(x + 1, z + 1), f.x);
        a.lerp(b, f.y) / 127.0
    }
}

fn neighbours(i: usize) -> impl Iterator<Item = (usize, usize)> {
    let (x, z) = ((i % FLOW_N) as i32, (i / FLOW_N) as i32);
    NEIGHBOURS.iter().enumerate().filter_map(move |(k, &(dx, dz))| {
        let (nx, nz) = (x + dx, z + dz);
        let n = FLOW_N as i32;
        (nx >= 0 && nz >= 0 && nx < n && nz < n).then_some((k, (nz * n + nx) as usize))
    })
}

pub const LANES: usize = 8;

/// Every destination the stand-in order of battle uses: three columns of eight lanes
/// (west rear, centre, east rear), each with an infantry field and a vehicle field.
#[derive(Resource)]
pub struct FlowFields {
    fields: Vec<FlowField>,
}

pub const COLUMN_X: [f32; 3] = [-950.0, 0.0, 950.0];
pub const CENTRE: usize = 1;

impl FlowFields {
    pub fn build(terrain: &Terrain) -> Self {
        let costs = [CostMap::new(terrain, 0.95), CostMap::new(terrain, 0.42)];
        let mut slots: Vec<Option<FlowField>> = (0..3 * LANES * 2).map(|_| None).collect();
        let workers = std::thread::available_parallelism().map_or(4, |n| n.get());
        let per = slots.len().div_ceil(workers);
        std::thread::scope(|s| {
            for (c, chunk) in slots.chunks_mut(per).enumerate() {
                let costs = &costs;
                s.spawn(move || {
                    for (k, slot) in chunk.iter_mut().enumerate() {
                        let i = c * per + k;
                        let (column, lane, vehicle) = (i / (LANES * 2), i / 2 % LANES, i % 2);
                        let z = (lane as f32 + 0.5) / LANES as f32 * 3600.0 - 1800.0;
                        let goal = costs[1].snap(Vec2::new(COLUMN_X[column], z));
                        *slot = Some(FlowField::build(&costs[vehicle], goal));
                    }
                });
            }
        });
        Self { fields: slots.into_iter().flatten().collect() }
    }

    #[inline]
    pub fn get(&self, column: usize, lane: usize, vehicle: bool) -> &FlowField {
        &self.fields[column * LANES * 2 + lane * 2 + vehicle as usize]
    }
}

/// Flow fields for wherever commanders send companies. A field is built on a background thread while the order is
/// still travelling down the chain of command, and is waited for, if it must be, on the tick the order lands.
/// The tick it becomes usable is therefore fixed by the order's delay and never by how fast the thread ran.
#[derive(Resource)]
pub struct FlowCache {
    costs: Arc<[CostMap; 2]>,
    by_goal: BTreeMap<(i32, i32, bool), u32>,
    slots: Vec<CacheSlot>,
}

enum CacheSlot {
    Building(Task<FlowField>),
    Ready(FlowField),
}

/// Goals are rounded to this grid, so nearby orders share a field.
const GOAL_GRID: f32 = 40.0;

impl FlowCache {
    pub fn new(terrain: &Terrain) -> Self {
        AsyncComputeTaskPool::get_or_init(TaskPool::default);
        Self {
            costs: Arc::new([CostMap::new(terrain, 0.95), CostMap::new(terrain, 0.42)]),
            by_goal: BTreeMap::new(),
            slots: Vec::new(),
        }
    }

    /// Starts building a field if there is none for this goal yet.
    pub fn request(&mut self, goal: Vec2, vehicle: bool) -> u32 {
        let cell = (goal / GOAL_GRID).round();
        let (slots, costs) = (&mut self.slots, &self.costs);
        *self.by_goal.entry((cell.x as i32, cell.y as i32, vehicle)).or_insert_with(|| {
            let costs = costs.clone();
            slots.push(CacheSlot::Building(AsyncComputeTaskPool::get().spawn(async move {
                // Both classes aim for the same vehicle-passable spot, so a company does not split up.
                let goal = costs[1].snap(cell * GOAL_GRID);
                FlowField::build(&costs[vehicle as usize], goal)
            })));
            slots.len() as u32 - 1
        })
    }

    /// Must be called before `get`.
    pub fn finish(&mut self, index: u32) {
        let slot = &mut self.slots[index as usize];
        if let CacheSlot::Building(task) = slot {
            *slot = CacheSlot::Ready(block_on(task));
        }
    }

    #[inline]
    pub fn get(&self, index: u32) -> &FlowField {
        match &self.slots[index as usize] {
            CacheSlot::Ready(field) => field,
            CacheSlot::Building(_) => unreachable!("orders finish their fields before they take effect"),
        }
    }

    pub fn len(&self) -> usize {
        self.slots.len()
    }

    pub fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }
}
