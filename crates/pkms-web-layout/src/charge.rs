//! Two-dimensional Barnes–Hut traversal for the viewer's D3 force engine.

use std::cell::RefCell;

#[derive(Clone, Copy, Default)]
#[repr(C)]
pub struct ChargeCell {
    x: f64,
    y: f64,
    strength: f64,
    threshold: f64,
    subtree_end: f64,
    // A branch is -1, a coincident leaf chain is -2, and an ordinary leaf
    // stores its node index.
    leaf: f64,
}

type Body = [f64; 4];

#[derive(Default)]
struct Charge {
    bodies: Vec<Body>,
    cells: Vec<ChargeCell>,
}

thread_local! {
    static CHARGE: RefCell<Charge> = RefCell::new(Charge::default());
}

#[unsafe(no_mangle)]
pub extern "C" fn charge_allocate(bodies: u32, cells: u32) {
    CHARGE.with_borrow_mut(|charge| {
        charge.bodies.resize(bodies as usize, Body::default());
        charge.cells.resize(cells as usize, ChargeCell::default());
    });
}

#[unsafe(no_mangle)]
pub extern "C" fn charge_bodies() -> *mut Body {
    CHARGE.with_borrow_mut(|charge| charge.bodies.as_mut_ptr())
}

#[unsafe(no_mangle)]
pub extern "C" fn charge_cells() -> *mut ChargeCell {
    CHARGE.with_borrow_mut(|charge| charge.cells.as_mut_ptr())
}

#[derive(Clone, Copy)]
struct Force {
    alpha: f64,
    strength: f64,
    min_squared: f64,
    max_squared: f64,
}

#[unsafe(no_mangle)]
pub extern "C" fn charge_apply(alpha: f64, strength: f64, min_squared: f64, max_squared: f64) {
    let force = Force {
        alpha,
        strength,
        min_squared,
        max_squared,
    };
    CHARGE.with_borrow_mut(|charge| {
        for (index, body) in charge.bodies.iter_mut().enumerate() {
            apply(body, index, &charge.cells, force);
        }
    });
}

fn apply(body: &mut Body, index: usize, cells: &[ChargeCell], force: Force) {
    let Force {
        alpha,
        strength,
        min_squared,
        max_squared,
    } = force;
    let [x, y, mut vx, mut vy] = *body;
    let mut at = 0;
    while let Some(cell) = cells.get(at) {
        let next = cell.subtree_end as usize;
        if cell.strength == 0.0 {
            at = next;
            continue;
        }
        let dx = cell.x - x;
        let dy = cell.y - y;
        let mut squared = dx * dx + dy * dy;
        let approximate = cell.threshold < squared;
        at = if approximate { next } else { at + 1 };
        if squared >= max_squared
            || (!approximate && (cell.leaf == -1.0 || cell.leaf == index as f64))
        {
            continue;
        }
        if dx == 0.0 || dy == 0.0 || (!approximate && cell.leaf == -2.0) {
            // D3 handles these cases with its shared random source or its
            // linked list of coincident leaves, in the original node order.
            body[2] = f64::NAN;
            return;
        }
        if squared < min_squared {
            squared = (min_squared * squared).sqrt();
        }
        if approximate {
            vx += dx * cell.strength * alpha / squared;
            vy += dy * cell.strength * alpha / squared;
        } else {
            let weight = strength * alpha / squared;
            vx += dx * weight;
            vy += dy * weight;
        }
    }
    body[2] = vx;
    body[3] = vy;
}
