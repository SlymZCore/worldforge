//! How a pile of sediment grew, bed after bed, over millions of years.
//!
//! The sea rises & falls with the orbit of the planet and the slow sinking of the crust. Mud settles
//! all the time, a few centimeters per thousand years; now & then a flood, a storm or an avalanche
//! under the sea lays down in one go anything from a film of sand to a bed as thick as a house. When
//! the sea falls, part of what was laid is worn away. The weight of what comes later squeezes it all.
//! Beds a few centimeters thick thus lie next to others of tens of meters.

use crate::rng::Rng64;
use crate::rock::Rock;
use crate::WorldSeed;

/// Thickness of a cell of the column (m), and number of cells: 819 m of rock.
pub const CELL_M: f32 = 0.025;
pub const CELLS: usize = 32_768;
/// Values of a cell: shade, warmth, hardness, joint (see [`Bed`]).
pub const CHANNELS: usize = 4;

/// One bed, once squeezed.
#[derive(Clone, Copy, Debug)]
pub struct Bed {
    pub thick_m: f32,
    /// Lighter (> 0) or darker than the mean of its rock, in `[-1, 1]`.
    pub shade: f32,
    /// Rusty (> 0) or bluish.
    pub warmth: f32,
    /// Juts out (> 0) or is hollowed out by the weather.
    pub hard: f32,
    /// How open the joint at its base is, in `[0, 1]`.
    pub joint: f32,
}

/// How a kind of rock is laid down.
struct Regime {
    /// Mud or lime settling between events (m per million years).
    calm: f32,
    /// Events per million years, their median thickness (m) & how widely it varies (log scale).
    events: f32,
    median_m: f32,
    spread: f32,
    /// Share of time spent in quiet spells that leave one massive bed, and in finely leaved ones.
    massive: f32,
    leaved: f32,
    /// Contrast between beds of high & low water, and pores squeezed out by the weight.
    contrast: f32,
    pores: f32,
    /// Wear when the sea falls (m).
    wear: f32,
}

fn regime(rock: Rock) -> Option<Regime> {
    use Rock::*;
    let r = |calm, events, median_m, spread, massive, leaved, contrast, pores, wear| {
        Some(Regime { calm, events, median_m, spread, massive, leaved, contrast, pores, wear })
    };
    match rock {
        // Rivers & dunes: thick beds cut into each other
        RedSandstone | Sandstone => r(3.0, 26.0, 0.55, 1.25, 0.42, 0.10, 0.75, 0.25, 9.0),
        Conglomerate => r(1.0, 14.0, 1.6, 1.0, 0.55, 0.0, 0.6, 0.15, 14.0),
        Siltstone => r(14.0, 90.0, 0.10, 1.1, 0.18, 0.40, 0.7, 0.4, 5.0),
        Shale => r(26.0, 40.0, 0.035, 1.2, 0.35, 0.55, 0.55, 0.6, 2.0),
        Clay => r(22.0, 9.0, 0.06, 1.3, 0.60, 0.20, 0.5, 0.6, 3.0),
        // Avalanches under the sea: sand, then mud, thousands of times
        Flysch => r(16.0, 210.0, 0.11, 1.25, 0.10, 0.25, 1.0, 0.4, 0.5),
        // Warm shallow seas: massive cliffs & thin marly beds, by the rhythm of the orbit
        Limestone | Reef => r(24.0, 34.0, 0.24, 1.15, 0.48, 0.14, 0.7, 0.2, 5.0),
        Dolomite => r(20.0, 22.0, 0.40, 1.1, 0.55, 0.10, 0.55, 0.15, 5.0),
        Chalk => r(28.0, 8.0, 0.05, 0.9, 0.70, 0.08, 0.4, 0.4, 2.0),
        Marl => r(24.0, 55.0, 0.09, 1.0, 0.25, 0.30, 0.8, 0.5, 2.0),
        Chert | IronFormation => r(4.0, 160.0, 0.045, 0.8, 0.08, 0.55, 1.0, 0.2, 0.3),
        Gypsum | RockSalt => r(30.0, 60.0, 0.14, 1.3, 0.35, 0.30, 0.8, 0.1, 6.0),
        Coal => r(18.0, 80.0, 0.04, 1.0, 0.25, 0.50, 0.8, 0.8, 1.0),
        Ooze => r(5.0, 6.0, 0.05, 1.0, 0.60, 0.10, 0.4, 0.6, 0.2),
        // Lavas & ashes: few eruptions, from a dusting to a flood
        Basalt => r(0.2, 9.0, 4.5, 0.9, 0.0, 0.0, 0.6, 0.0, 1.5),
        Andesite | Dacite | Rhyolite | Phonolite => r(0.3, 7.0, 3.5, 1.2, 0.0, 0.0, 0.5, 0.0, 4.0),
        Tuff => r(0.6, 60.0, 0.22, 1.5, 0.15, 0.10, 0.8, 0.3, 5.0),
        Ignimbrite => r(0.3, 5.0, 6.0, 1.0, 0.0, 0.0, 0.5, 0.2, 4.0),
        // Deep rocks & those remade by heat have no beds left.
        _ => return None,
    }
}

/// Rough bell-shaped number of mean 0 & deviation 1.
fn bell(rng: &mut Rng64) -> f32 {
    ((0..6).map(|_| rng.next_f32()).sum::<f32>() - 3.0) * 1.414
}

/// Rhythm of the sea at a time (million years), in about `[-1, 1]`: the orbit of the planet over
/// 0.02 to 0.4 million years, and the slow breathing of the crust.
fn sea_level(t: f32, phase: f32) -> f32 {
    let wave = |period: f32, shift: f32| (std::f32::consts::TAU * (t / period + phase * shift)).sin();
    0.42 * wave(2.9, 1.0) + 0.24 * wave(0.405, 2.3) + 0.16 * wave(0.1, 3.1) + 0.10 * wave(0.041, 4.7) + 0.08 * wave(0.021, 5.9)
}

#[derive(Clone, Copy, PartialEq)]
enum Spell {
    Mixed,
    Massive,
    Leaved,
}

/// Lays down `total_m` of a rock, oldest bed first. `None` for rocks without beds.
pub fn deposit(rock: Rock, seed: WorldSeed, total_m: f32) -> Option<Vec<Bed>> {
    let r = regime(rock)?;
    let mut rng = seed.stage(&format!("strata_{rock:?}"));
    let phase = rng.next_f32();
    let mut beds: Vec<Bed> = Vec::new();
    let (mut time, mut height) = (0.0f32, 0.0f32);
    let (mut spell, mut spell_end) = (Spell::Mixed, 0.0f32);
    let (mut before, mut mood) = (0.0f32, 0.0f32);
    let mut worn_low = false;
    // The most squeezed beds lie under the thickest pile.
    let squeeze = |height: f32| 1.0 - r.pores * (0.55 + 0.45 * (1.0 - height / total_m).clamp(0.0, 1.0));
    while height < total_m {
        if time >= spell_end {
            // The country changes for a few hundred thousand years, sometimes for millions.
            let draw = rng.next_f32();
            spell = if draw < r.massive { Spell::Massive } else if draw < r.massive + r.leaved { Spell::Leaved } else { Spell::Mixed };
            spell_end = time + 0.10 + 0.9 * (0.9 * bell(&mut rng)).exp().min(6.0);
            mood = 0.7 * mood + 0.5 * bell(&mut rng);
        }
        // Time until the next event
        let pace = r.events * match spell { Spell::Mixed => 1.0, Spell::Massive => 0.22, Spell::Leaved => 3.0 };
        let wait = -(1.0 - rng.next_f32()).max(1e-6).ln() / pace;
        time += wait;
        let sea = sea_level(time, phase);

        // 1. What settled meanwhile. In massive spells, burrowing animals leave no trace of joints.
        let calm = r.calm * wait * (1.0 + 0.7 * sea) * squeeze(height);
        if calm > 0.002 {
            let shade = r.contrast * (-0.55 * sea - 0.10 + 0.12 * bell(&mut rng)) + 0.18 * mood;
            let hard = if spell == Spell::Massive { 0.35 } else { -0.55 };
            let joint = if spell == Spell::Massive { 0.05 } else { 0.35 };
            push(&mut beds, Bed { thick_m: calm, shade, warmth: 0.3 * mood - 0.25 * sea, hard, joint }, spell == Spell::Massive);
            height += calm;
        }
        // 2. The event itself
        let size = r.spread * bell(&mut rng) + match spell { Spell::Mixed => 0.0, Spell::Massive => 1.1, Spell::Leaved => -1.3 };
        // Low water brings the sources of sand closer.
        let thick = r.median_m * (size - 0.45 * sea).exp() * (1.0 - 0.5 * r.pores);
        let thick = thick.min(45.0);
        let shade = r.contrast * (0.40 - 0.30 * sea + 0.28 * bell(&mut rng)) + 0.18 * mood;
        let warmth = 0.35 * mood + 0.30 * bell(&mut rng);
        // Burrows & roots of quiet times blur most events into the bed that is growing.
        let blurred = spell == Spell::Massive && thick < 1.5 && rng.next_f32() < 0.93;
        let joint = if blurred { 0.05 } else { 0.35 + 0.65 * rng.next_f32() };
        push(&mut beds, Bed { thick_m: thick, shade, warmth, hard: 0.35 + 0.25 * bell(&mut rng), joint }, blurred);
        height += thick;

        // 3. The sea falls: rain & waves plane off the top of the pile, then a crust hardens on it.
        if sea < -0.62 && before >= -0.62 && !worn_low {
            let mut wear = r.wear * (0.7 * bell(&mut rng)).exp();
            while wear > 0.0 {
                let Some(top) = beds.last_mut() else { break };
                if top.thick_m > wear {
                    top.thick_m -= wear;
                    height -= wear;
                    break;
                }
                wear -= top.thick_m;
                height -= top.thick_m;
                beds.pop();
            }
            beds.push(Bed { thick_m: 0.05 + 0.30 * rng.next_f32(), shade: -0.8 * r.contrast, warmth: 0.9, hard: 0.7, joint: 1.0 });
            worn_low = true;
        }
        if sea > -0.2 {
            worn_low = false;
        }
        before = sea;
    }
    Some(beds)
}

/// Adds a bed, or thickens the last one if both look the same.
fn push(beds: &mut Vec<Bed>, bed: Bed, merge: bool) {
    let bed = Bed { shade: bed.shade.clamp(-1.0, 1.0), warmth: bed.warmth.clamp(-1.0, 1.0), hard: bed.hard.clamp(-1.0, 1.0), ..bed };
    if merge {
        if let Some(last) = beds.last_mut().filter(|l| l.joint < 0.1) {
            let sum = last.thick_m + bed.thick_m;
            last.shade += (bed.shade - last.shade) * bed.thick_m / sum;
            last.warmth += (bed.warmth - last.warmth) * bed.thick_m / sum;
            last.thick_m = sum;
            return;
        }
    }
    beds.push(bed);
}

/// Cells of a column from the top down, `CHANNELS` bytes each, 128 being the mean of the rock.
/// Beds thinner than a cell count for their share of it.
pub fn column(beds: &[Bed]) -> Vec<u8> {
    let total = CELLS as f32 * CELL_M;
    let mut sums = vec![[0.0f32; CHANNELS]; CELLS];
    let mut depth = 0.0f32;
    for bed in beds.iter().rev() {
        if depth >= total {
            break;
        }
        let (from, to) = (depth / CELL_M, ((depth + bed.thick_m) / CELL_M).min(CELLS as f32));
        let mut at = from;
        while at < to {
            let cell = (at as usize).min(CELLS - 1);
            let end = ((cell + 1) as f32).min(to);
            // A step too small for single precision still has to move on.
            let end = if end > at { end } else { at + 1e-2 };
            for (s, v) in sums[cell].iter_mut().zip([bed.shade, bed.warmth, bed.hard, 0.0]) {
                *s += v * (end - at);
            }
            at = end;
        }
        // The joint is at most a few centimeters wide.
        let joint = ((to as usize).min(CELLS - 1), bed.joint);
        sums[joint.0][3] = sums[joint.0][3].max(joint.1);
        depth += bed.thick_m;
    }
    // Colors vary around the mean of the rock, which the maps already show.
    let mean: [f32; 3] = std::array::from_fn(|k| sums.iter().map(|s| s[k]).sum::<f32>() / CELLS as f32);
    sums.iter()
        .flat_map(|s| {
            let v = |k: usize| (128.0 + 100.0 * (s[k] - mean[k]).clamp(-1.25, 1.25)) as u8;
            [v(0), v(1), v(2), (255.0 * s[3].clamp(0.0, 1.0)) as u8]
        })
        .collect()
}

/// Columns of all the rocks that have beds, for a world.
pub fn columns(seed: WorldSeed) -> Vec<(Rock, Vec<u8>)> {
    let total = CELLS as f32 * CELL_M * 1.02;
    Rock::ALL.iter().filter_map(|&r| Some((r, column(&deposit(r, seed, total)?)))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn seed() -> WorldSeed {
        WorldSeed::from_str("terra-001")
    }

    #[test]
    fn beds_range_from_centimeters_to_tens_of_meters() {
        for rock in [Rock::Sandstone, Rock::RedSandstone, Rock::Limestone, Rock::Shale, Rock::Flysch, Rock::Siltstone, Rock::Marl, Rock::Tuff] {
            let beds = deposit(rock, seed(), 820.0).unwrap();
            let mut t: Vec<f32> = beds.iter().map(|b| b.thick_m).collect();
            t.sort_by(f32::total_cmp);
            let (thin, mid, thick) = (t[t.len() / 20], t[t.len() / 2], t[t.len() - 1]);
            println!("{rock:?}: {} beds, 5 % under {:.3} m, half under {:.2} m, thickest {:.1} m", t.len(), thin, mid, thick);
            assert!(thin < 0.25, "{rock:?}: thin beds of {thin} m");
            assert!(thick > 5.0 && thick > 25.0 * mid, "{rock:?}: thickest bed of {thick} m for a median of {mid} m");
            assert!(beds.iter().all(|b| b.thick_m > 0.0 && b.thick_m.is_finite()));
        }
    }

    #[test]
    fn beds_of_a_pile_are_not_all_alike() {
        // Mean thickness over stretches of 30 m: thick & thin ones must alternate.
        let beds = deposit(Rock::Limestone, seed(), 820.0).unwrap();
        let (mut means, mut sum, mut n) = (Vec::new(), 0.0f32, 0);
        for b in &beds {
            sum += b.thick_m;
            n += 1;
            if sum > 30.0 {
                means.push(sum / n as f32);
                (sum, n) = (0.0, 0);
            }
        }
        let (low, high) = means.iter().fold((f32::MAX, 0.0f32), |(l, h), &m| (l.min(m), h.max(m)));
        assert!(high > 6.0 * low, "From {low} m to {high} m");
    }

    #[test]
    fn worlds_have_their_own_history_and_deep_rocks_none() {
        assert!(deposit(Rock::Granite, seed(), 100.0).is_none() && deposit(Rock::Gneiss, seed(), 100.0).is_none());
        let (a, b) = (columns(seed()), columns(seed()));
        assert!(a.iter().zip(&b).all(|(a, b)| a == b));
        assert_ne!(a[0].1, columns(WorldSeed::from_str("autre"))[0].1);
        assert!(a.len() >= 20 && a.iter().all(|c| c.1.len() == CELLS * CHANNELS));
    }
}
