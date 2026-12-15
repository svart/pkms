//! Multilevel force layout for the workspace graph worker.

use std::{cell::RefCell, mem};
mod charge;

type Point = [f32; 2];
type Edge = [u32; 2];
const UNASSIGNED: u32 = u32::MAX;
const GROUP_CAPACITY: u8 = 4;
const COARSE_NODES: usize = 1024;

struct Level {
    points: Vec<Point>,
    edges: Vec<Edge>,
    degree: Vec<u32>,
    mass: Vec<u32>,
    parents: Vec<u32>,
}

impl Level {
    fn new(points: Vec<Point>, edges: Vec<Edge>, mass: Vec<u32>) -> Self {
        let degree = vec![0; points.len()];
        Self {
            points,
            edges,
            degree,
            mass,
            parents: Vec::new(),
        }
    }

    fn count_degree(&mut self) {
        let nodes = self.points.len() as u32;
        self.edges
            .retain(|&[a, b]| a != b && a < nodes && b < nodes);
        for &[a, b] in &self.edges {
            self.degree[a as usize] += 1;
            self.degree[b as usize] += 1;
        }
    }

    fn coarsen(&mut self) -> Self {
        let nodes = self.points.len();
        let mut parents = vec![UNASSIGNED; nodes];
        let mut neighbors = vec![UNASSIGNED; nodes];
        let mut sizes = Vec::new();
        for &[a, b] in &self.edges {
            let (a, b) = (a as usize, b as usize);
            let (parent_a, parent_b) = (parents[a], parents[b]);
            match (parent_a, parent_b) {
                (UNASSIGNED, UNASSIGNED) => {
                    let group = sizes.len() as u32;
                    parents[a] = group;
                    parents[b] = group;
                    sizes.push(2);
                }
                (UNASSIGNED, group) => {
                    assign(a, b, group, &mut parents, &mut neighbors, &mut sizes)
                }
                (group, UNASSIGNED) => {
                    assign(b, a, group, &mut parents, &mut neighbors, &mut sizes)
                }
                _ => {}
            }
        }
        // Group the remaining leaves around their common neighbor. Isolates
        // share their own buckets, with no synthetic edges between them.
        let seed_groups = sizes.len();
        let mut overflow = vec![UNASSIGNED; seed_groups + 1];
        for (node, neighbor) in neighbors.into_iter().enumerate() {
            if parents[node] != UNASSIGNED {
                continue;
            }
            let key = if neighbor == UNASSIGNED {
                seed_groups
            } else {
                parents[neighbor as usize] as usize
            };
            let bucket = &mut overflow[key];
            if *bucket == UNASSIGNED || sizes[*bucket as usize] == GROUP_CAPACITY {
                *bucket = sizes.len() as u32;
                sizes.push(0);
            }
            parents[node] = *bucket;
            sizes[*bucket as usize] += 1;
        }
        let count = sizes.len();
        let mut mass = vec![0; count];
        for (&parent, &child_mass) in parents.iter().zip(&self.mass) {
            mass[parent as usize] += child_mass;
        }
        let mut edges = Vec::with_capacity(self.edges.len().min(count * 12));
        // Keep parallel edges as spring weights. Uniformly sample dense
        // contractions so repeated coarse passes have a linear edge budget.
        let crossing = self
            .edges
            .iter()
            .filter(|&&[a, b]| parents[a as usize] != parents[b as usize])
            .count();
        let budget = crossing.min(count * 12);
        let mut sampling = 0;
        for &[a, b] in &self.edges {
            let (a, b) = (parents[a as usize], parents[b as usize]);
            if a != b {
                sampling += budget;
                if sampling >= crossing {
                    edges.push([a, b]);
                    sampling -= crossing;
                }
            }
        }
        self.parents = parents;
        let mut level = Self::new(vec![[0.0; 2]; count], edges, mass);
        level.count_degree();
        level
    }
}

fn assign(
    node: usize,
    neighbor: usize,
    group: u32,
    parents: &mut [u32],
    neighbors: &mut [u32],
    sizes: &mut [u8],
) {
    if sizes[group as usize] < GROUP_CAPACITY {
        parents[node] = group;
        sizes[group as usize] += 1;
    } else {
        neighbors[node] = neighbor as u32;
    }
}

#[derive(Clone, Copy)]
struct Physics {
    repulsion: f32,
    links: f32,
    gravity: f32,
    settling: f32,
}

impl Default for Physics {
    fn default() -> Self {
        Self {
            repulsion: 910.0,
            links: 0.06,
            gravity: 0.01,
            settling: 0.016,
        }
    }
}

#[derive(Clone, Copy, Default)]
struct Cell {
    x: f32,
    y: f32,
    mass: f32,
}

struct Grid {
    cells: Vec<Cell>,
    side: usize,
    extent: f32,
    cell_scale: f32,
    next_extent: f32,
}

impl Grid {
    fn new(nodes: usize, fine_nodes: usize, extent: f32) -> Self {
        let side = ((nodes as f32).sqrt() as usize).clamp(4, 512);
        let mut grid = Self {
            cells: vec![Cell::default(); side * side],
            side,
            extent,
            cell_scale: 0.0,
            next_extent: 0.0,
        };
        grid.reset(fine_nodes);
        grid
    }

    fn reset(&mut self, fine_nodes: usize) {
        let min_extent = 24.0 * (fine_nodes as f32).sqrt();
        self.extent = (self.extent * 0.95)
            .max(min_extent)
            .max(self.next_extent * 1.05);
        self.cell_scale = self.side as f32 / (2.0 * self.extent);
        self.next_extent = 0.0;
        self.cells.fill(Cell::default());
    }

    fn bin(&self, value: f32) -> usize {
        (((value + self.extent) * self.cell_scale) as usize).min(self.side - 1)
    }

    fn insert(&mut self, [x, y]: Point, mass: f32) {
        let index = self.bin(y) * self.side + self.bin(x);
        let cell = &mut self.cells[index];
        cell.mass += mass;
        cell.x += x * mass;
        cell.y += y * mass;
    }

    fn repel(&self, [x, y]: Point, mass: f32, scale: f32, node: usize) -> Point {
        let (col, row) = (self.bin(x), self.bin(y));
        let min_distance_squared = (24.0 * scale).powi(2);
        let mut force = [0.0; 2];
        for other_row in row.saturating_sub(1)..=(row + 1).min(self.side - 1) {
            for other_col in col.saturating_sub(1)..=(col + 1).min(self.side - 1) {
                let other = self.cells[other_row * self.side + other_col];
                let local = row == other_row && col == other_col;
                let other_mass = if local { other.mass - mass } else { other.mass };
                if other_mass <= 0.0 {
                    continue;
                }
                let [mut dx, mut dy] = [x * other.mass - other.x, y * other.mass - other.y];
                let inverse_mass = 1.0 / other_mass;
                dx *= inverse_mass;
                dy *= inverse_mass;
                // Coincident nodes need a direction even when their centroid
                // equals their position.
                if dx.abs() + dy.abs() < 0.01 {
                    [dx, dy] = jitter(node, 1.0);
                }
                let distance_squared = (dx * dx + dy * dy).max(min_distance_squared);
                let strength = other_mass / distance_squared;
                force[0] += dx * strength;
                force[1] += dy * strength;
            }
        }
        force
    }
}

#[derive(PartialEq, Eq)]
enum Phase {
    Grid,
    Links,
    Move,
    Project,
}

struct Layout {
    levels: Vec<Level>,
    physics: Physics,
    grid: Grid,
    velocity: Vec<Point>,
    forces: Vec<Point>,
    projected: Vec<Point>,
    scale: f32,
    max_speed: f32,
    fine_nodes: usize,
    cursor: usize,
    phase: Phase,
    ticks: u32,
    alpha: f32,
    pinned: Option<(usize, Point)>,
}

impl Layout {
    fn allocate(nodes: usize, edges: usize) -> Self {
        Self {
            levels: vec![Level::new(
                vec![[0.0; 2]; nodes],
                vec![[0; 2]; edges],
                vec![1; nodes],
            )],
            physics: Physics::default(),
            grid: Grid::new(0, nodes, 0.0),
            forces: Vec::new(),
            projected: Vec::new(),
            velocity: Vec::new(),
            scale: 1.0,
            max_speed: 36.0,
            fine_nodes: nodes,
            cursor: 0,
            phase: Phase::Grid,
            ticks: 0,
            alpha: 0.0,
            pinned: None,
        }
    }

    fn start(&mut self, heat: u32) {
        self.levels[0].count_degree();
        if heat == 1 {
            let mut active = &mut self.levels[0];
            while active.points.len() > COARSE_NODES {
                let coarse = active.coarsen();
                self.levels.push(coarse);
                active = self.levels.last_mut().expect("added a level");
            }
            // Weight the spiral by each group's leaf count so that the sample
            // starts at a comparable density on every graph size.
            if self.levels.len() > 1 {
                let active = self.levels.last_mut().expect("layout has a level");
                let mut leaves = 0;
                for (i, (&mass, point)) in active.mass.iter().zip(&mut active.points).enumerate() {
                    leaves += mass;
                    let radius = 42.0 * (leaves as f32 - mass as f32 * 0.5).sqrt();
                    let angle = i as f32 * 2.399_963_1;
                    *point = [radius * angle.cos(), radius * angle.sin()];
                }
            }
        }
        self.reset_level(heat);
        if heat == 2 {
            for (i, velocity) in self.velocity.iter_mut().enumerate() {
                *velocity = jitter(i, 2.0);
            }
        }
    }

    fn reset_level(&mut self, heat: u32) {
        let points = &self.levels.last().expect("layout has a level").points;
        let nodes = points.len();
        let extent = points
            .iter()
            .map(|&[x, y]| x.abs().max(y.abs()))
            .fold(0.0, f32::max);
        self.grid = Grid::new(nodes, self.fine_nodes, extent * 1.05);
        self.velocity.clear();
        self.velocity.resize(nodes, [0.0; 2]);
        self.forces.resize(nodes, [0.0; 2]);
        self.scale = (self.fine_nodes as f32 / nodes.max(1) as f32).sqrt();
        self.phase = Phase::Grid;
        self.cursor = 0;
        self.alpha = match heat {
            1 => 1.0,
            2 => 0.07,
            _ => 0.25,
        };
        self.max_speed = self.scale * if heat == 2 { 2.0 } else { 36.0 };
        let base = match nodes {
            0..=1024 => 42,
            1025..=8192 => 24,
            8193..=65536 => 14,
            _ => 6,
        };
        let limit = if heat == 2 { 10 } else { base };
        self.ticks = self.cooling_ticks(limit);
    }

    fn cooling_ticks(&self, base: u32) -> u32 {
        let factor = (0.016 / self.physics.settling).sqrt().clamp(0.5, 2.0);
        (base as f32 * factor).ceil() as u32
    }

    fn pin(&mut self, index: usize, point: Point) {
        if index >= self.fine_nodes || point.iter().any(|coordinate| !coordinate.is_finite()) {
            return;
        }
        if self.levels.len() > 1 {
            // The browser is still displaying its input positions during
            // coarsening. Switch to that level before applying the drag.
            self.levels.truncate(1);
            self.levels[0].parents = Vec::new();
            self.projected = Vec::new();
            self.reset_level(0);
        }
        self.levels[0].points[index] = point;
        self.velocity[index] = [0.0; 2];
        self.pinned = Some((index, point));
        self.reheat();
    }

    fn reheat(&mut self) {
        if self.levels.len() == 1 {
            self.alpha = self.alpha.max(0.25);
            self.max_speed = self.scale * 36.0;
            self.ticks = self.cooling_ticks(if self.fine_nodes > 65536 { 6 } else { 14 });
        }
    }

    fn step(&mut self, budget: usize) -> u32 {
        if self.phase == Phase::Project {
            self.project(budget);
        } else if self.ticks > 0 || self.pinned.is_some() {
            self.solve(budget);
        }
        if self.levels.len() > 1 {
            0 // Coarse positions are not suitable for display as fine nodes.
        } else if self.ticks > 0 || self.pinned.is_some() {
            1
        } else {
            2
        }
    }

    fn solve(&mut self, budget: usize) {
        let active = self.levels.last_mut().expect("layout has a level");
        let len = if self.phase == Phase::Links {
            active.edges.len()
        } else {
            active.points.len()
        };
        let end = (self.cursor + budget).min(len);
        let range = self.cursor..end;
        match self.phase {
            Phase::Grid => {
                for i in range {
                    self.grid.insert(active.points[i], active.mass[i] as f32);
                    self.forces[i] = [0.0; 2];
                }
            }
            Phase::Links => {
                for &[a, b] in &active.edges[range] {
                    let (a, b) = (a as usize, b as usize);
                    let [x, y] = active.points[a];
                    let [dx, dy] = [active.points[b][0] - x, active.points[b][1] - y];
                    let distance = (dx * dx + dy * dy).sqrt().max(0.01);
                    let length = 30.0 * ((active.mass[a] + active.mass[b]) as f32 * 0.5).sqrt();
                    let strength = (1.0 - length / distance) * self.physics.links;
                    let a_strength = strength / active.degree[a] as f32;
                    let b_strength = strength / active.degree[b] as f32;
                    self.forces[a][0] += dx * a_strength;
                    self.forces[a][1] += dy * a_strength;
                    self.forces[b][0] -= dx * b_strength;
                    self.forces[b][1] -= dy * b_strength;
                }
            }
            Phase::Move => {
                for i in range {
                    if let Some((index, point)) = self.pinned
                        && i == index
                    {
                        active.points[i] = point;
                        continue;
                    }
                    let position = &mut active.points[i];
                    let push = self
                        .grid
                        .repel(*position, active.mass[i] as f32, self.scale, i);
                    for axis in 0..2 {
                        // The coarse grid omits distant repulsion. Limit the
                        // opposing center force on large graphs accordingly.
                        let gravity = self.physics.gravity
                            * position[axis].clamp(-450.0 * self.scale, 450.0 * self.scale);
                        let force =
                            self.forces[i][axis] + push[axis] * self.physics.repulsion - gravity;
                        let speed = (self.velocity[i][axis] + force * self.alpha) * 0.72;
                        self.velocity[i][axis] = speed.clamp(-self.max_speed, self.max_speed);
                        position[axis] += self.velocity[i][axis];
                        self.grid.next_extent = self.grid.next_extent.max(position[axis].abs());
                    }
                }
            }
            Phase::Project => unreachable!(),
        }
        self.cursor = end;
        if end == len {
            self.cursor = 0;
            self.phase = match self.phase {
                Phase::Grid => Phase::Links,
                Phase::Links => Phase::Move,
                Phase::Move => {
                    self.alpha *= 1.0 - self.physics.settling;
                    if self.pinned.is_some() {
                        self.alpha = self.alpha.max(0.15);
                    } else {
                        self.ticks -= 1;
                    }
                    if self.ticks == 0 && self.levels.len() > 1 {
                        Phase::Project
                    } else {
                        self.grid.reset(self.fine_nodes);
                        Phase::Grid
                    }
                }
                Phase::Project => unreachable!(),
            };
        }
    }

    fn project(&mut self, budget: usize) {
        let coarse_index = self.levels.len() - 1;
        let (rest, coarse) = self.levels.split_at_mut(coarse_index);
        let fine = &mut rest[coarse_index - 1];
        let end = (self.cursor + budget).min(fine.points.len());
        // Keep the worker's input positions intact if a drag interrupts the
        // final projection. Intermediate levels have no displayed positions.
        let output = if coarse_index == 1 {
            self.projected.resize(fine.points.len(), [0.0; 2]);
            &mut self.projected
        } else {
            &mut fine.points
        };
        for (i, point) in output.iter_mut().enumerate().take(end).skip(self.cursor) {
            let parent = fine.parents[i] as usize;
            let [x, y] = coarse[0].points[parent];
            let [dx, dy] = jitter(i, 24.0 * (fine.mass[i] as f32).sqrt());
            *point = [x + dx, y + dy];
        }
        self.cursor = end;
        if end == fine.points.len() {
            if coarse_index == 1 {
                fine.points = mem::take(&mut self.projected);
            }
            fine.parents = Vec::new();
            self.levels.pop();
            self.reset_level(1);
        }
    }
}

fn jitter(node: usize, radius: f32) -> Point {
    let mut bits = (node as u32).wrapping_add(1);
    bits = (bits ^ (bits >> 16)).wrapping_mul(0x7feb_352d);
    bits = (bits ^ (bits >> 15)).wrapping_mul(0x846c_a68b);
    bits ^= bits >> 16;
    let angle = bits as f32 * (std::f32::consts::TAU / u32::MAX as f32);
    [radius * angle.cos(), radius * angle.sin()]
}

thread_local! {
    static LAYOUT: RefCell<Option<Layout>> = const { RefCell::new(None) };
}

fn with_layout<T>(f: impl FnOnce(&mut Layout) -> T) -> T {
    LAYOUT.with_borrow_mut(|state| f(state.as_mut().expect("allocate the layout first")))
}

// The worker writes interleaved pairs to the input pointers before start.
// Fetch memory.buffer after calls that may allocate and grow WASM memory.
#[unsafe(no_mangle)]
pub extern "C" fn layout_allocate(nodes: u32, edges: u32) {
    LAYOUT.with_borrow_mut(|state| *state = Some(Layout::allocate(nodes as usize, edges as usize)));
}

#[unsafe(no_mangle)]
pub extern "C" fn layout_coordinates() -> *mut Point {
    with_layout(|layout| layout.levels[0].points.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn layout_endpoints() -> *mut Edge {
    with_layout(|layout| layout.levels[0].edges.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn layout_start(heat: u32) {
    with_layout(|layout| layout.start(heat));
}

#[unsafe(no_mangle)]
pub extern "C" fn layout_configure(repulsion: f32, links: f32, gravity: f32, settling: f32) {
    with_layout(|layout| {
        layout.physics = Physics {
            repulsion: repulsion.clamp(0.0, 2000.0),
            links: links.clamp(0.0, 0.5),
            gravity: gravity.clamp(0.0, 0.12),
            settling: settling.clamp(0.004, 0.08),
        };
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn layout_step(budget: u32) -> u32 {
    with_layout(|layout| layout.step(budget as usize))
}

#[unsafe(no_mangle)]
pub extern "C" fn layout_pin(node: u32, x: f32, y: f32) {
    with_layout(|layout| layout.pin(node as usize, [x, y]));
}

#[unsafe(no_mangle)]
pub extern "C" fn layout_release() {
    with_layout(|layout| {
        layout.pinned = None;
        layout.reheat();
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn layout_reheat() {
    with_layout(Layout::reheat);
}

#[cfg(test)]
mod tests {
    use super::{COARSE_NODES, Layout, Level, Phase, Point};

    fn ring(nodes: usize) -> Layout {
        let mut layout = Layout::allocate(nodes, nodes);
        let initial = &mut layout.levels[0];
        for (i, (point, edge)) in initial
            .points
            .iter_mut()
            .zip(&mut initial.edges)
            .enumerate()
        {
            *point = [(i % 40) as f32 * 40.0, (i / 40) as f32 * 40.0];
            *edge = [i as u32, ((i + 1) % nodes) as u32];
        }
        layout
    }

    fn finish(layout: &mut Layout) {
        for _ in 0..10_000 {
            if layout.step(1024) == 2 {
                return;
            }
        }
        panic!("layout did not settle");
    }

    fn distance(a: Point, b: Point) -> f32 {
        (a[0] - b[0]).hypot(a[1] - b[1])
    }

    #[test]
    fn contraction_preserves_mass_and_keeps_stars_bounded() {
        let nodes = 257;
        let edges = (1..nodes).map(|node| [0, node]).collect();
        let mut level = Level::new(
            vec![[0.0; 2]; nodes as usize],
            edges,
            vec![1; nodes as usize],
        );
        let coarse = level.coarsen();
        assert_eq!(coarse.points.len(), (nodes as usize).div_ceil(4));
        assert_eq!(coarse.mass.iter().sum::<u32>(), nodes);
        assert!(coarse.mass.iter().all(|&mass| mass <= 4));
        assert!(coarse.edges.iter().all(|edge| edge[0] == level.parents[0]));
    }

    #[test]
    fn fine_refinement_is_finite_and_retains_topology() {
        let nodes = COARSE_NODES * 2;
        let mut layout = ring(nodes);
        layout.start(1);
        assert!(layout.levels.len() > 1);
        finish(&mut layout);
        let positions = &layout.levels[0].points;
        assert_eq!(positions.len(), nodes);
        assert!(positions.iter().flatten().all(|value| value.is_finite()));
        let linked = positions
            .windows(2)
            .map(|pair| distance(pair[0], pair[1]))
            .sum::<f32>();
        let arbitrary = positions
            .iter()
            .enumerate()
            .map(|(i, &point)| distance(point, positions[(i + 233) % nodes]))
            .sum::<f32>();
        assert!(
            linked < arbitrary * 0.6,
            "linked {linked}, arbitrary {arbitrary}"
        );
    }

    #[test]
    fn pin_interrupts_projection_and_release_settles() {
        let mut layout = ring(COARSE_NODES + 1);
        let before = layout.levels[0].points[0];
        layout.start(1);
        while layout.phase != Phase::Project {
            assert_eq!(layout.step(512), 0);
        }
        layout.step(32);
        layout.pin(1, [125.0, -525.0]);
        assert_eq!(layout.levels[0].points[0], before);
        for _ in 0..100 {
            assert_eq!(layout.step(1024), 1);
            assert_eq!(layout.levels[0].points[1], [125.0, -525.0]);
        }
        layout.pinned = None;
        layout.reheat();
        finish(&mut layout);
    }

    #[test]
    fn update_uses_previous_coordinates_and_nudges_nodes() {
        let mut layout = ring(COARSE_NODES + 1);
        let before = layout.levels[0].points.clone();
        layout.start(2);
        assert_eq!(layout.levels.len(), 1);
        assert_eq!(layout.levels[0].points, before);
        finish(&mut layout);
        let motion = layout.levels[0]
            .points
            .iter()
            .zip(before)
            .map(|(&after, before)| distance(after, before))
            .sum::<f32>();
        assert!(motion > 100.0 && motion < 30_000.0, "motion {motion}");
    }
}
