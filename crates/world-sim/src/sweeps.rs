//! Passes over all cells, again & again, each giving a cell a value that follows from those around it the pass before.

use rayon::prelude::*;

use world_core::SphereMesh;

/// Values of all cells after that many `passes`. `next` gives that of a cell from its own, those of its neighbors in the order
/// of `neighbors_of`, and how much the last one counts: 0 for the 12 cells that only have five, 1 for all others. Loops of a
/// fixed length take half of the time.
pub fn sweep<T: Copy + Send + Sync>(mesh: &SphereMesh, mut from: Vec<T>, passes: usize, next: impl Fn(usize, &T, [&T; 6], f32) -> T + Sync) -> Vec<T> {
    let pass = |from: &[T], i: usize| {
        let nbs = mesh.neighbors_of(i);
        let (last, count) = if nbs.len() < 6 { (i, 0.0) } else { (nbs[5] as usize, 1.0) };
        let around = [nbs[0] as usize, nbs[1] as usize, nbs[2] as usize, nbs[3] as usize, nbs[4] as usize, last];
        next(i, &from[i], around.map(|nb| &from[nb]), count)
    };
    // On a thread of the pool, each pass follows the one before at once.
    rayon::scope(|_| {
        let mut spare: Option<Vec<T>> = None;
        for _ in 0..passes {
            let to = match spare.take() {
                Some(mut to) => {
                    to.par_iter_mut().enumerate().for_each(|(i, to)| *to = pass(&from, i));
                    to
                }
                None => (0..from.len()).into_par_iter().map(|i| pass(&from, i)).collect(),
            };
            spare = Some(std::mem::replace(&mut from, to));
        }
    });
    from
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cells_with_five_neighbors_count_only_these() {
        let mesh = SphereMesh::generate(4);
        let values: Vec<f32> = mesh.positions.iter().map(|p| (p.x * 40.0).sin() + (p.y * p.z * 90.0).cos()).collect();
        let sums = sweep(&mesh, values.clone(), 2, |i, own, around, last| (0..6).fold(0.3 * own, |sum, k| sum + around[k] * if k < 5 { 1.0 } else { last }) + (i % 3) as f32);
        let mut plain = values;
        for _ in 0..2 {
            plain = (0..plain.len()).map(|i| mesh.neighbors_of(i).iter().fold(0.3 * plain[i], |sum, &nb| sum + plain[nb as usize]) + (i % 3) as f32).collect();
        }
        assert!(sums == plain);
    }
}
