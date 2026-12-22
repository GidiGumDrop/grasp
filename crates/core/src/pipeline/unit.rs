//! Files whose facts are evaluated together: those that have facts about one symbol, such as a
//! Go package, or a Rust type with `impl`s in several files. Most files are alone.

use crate::pipeline::store::Row;

/// Each file's unit, by the number of its first file. `symbols` are sorted.
pub(crate) fn units(symbols: &[Row], files: usize) -> Vec<usize> {
    let mut first: Vec<usize> = (0..files).collect();
    for w in symbols.windows(2) {
        if w[0].0 == w[1].0 {
            let (a, b) = (root(&mut first, w[0].1), root(&mut first, w[1].1));
            first[a.max(b)] = a.min(b);
        }
    }
    (0..files).map(|i| root(&mut first, i as u32)).collect()
}

fn root(first: &mut [usize], file: u32) -> usize {
    let mut i = file as usize;
    while first[i] != i {
        first[i] = first[first[i]];
        i = first[i];
    }
    i
}

/// Whether each unit now has the files it had, given what files were called: `was[i]` is the
/// old number of file `i`.
pub(crate) fn same(now: &[usize], old: &[usize], was: &[Option<usize>]) -> Vec<bool> {
    let mut old_size = vec![0; old.len()];
    old.iter().for_each(|&u| old_size[u] += 1);
    let mut size = vec![0; now.len()];
    let mut same = vec![true; now.len()];
    for (i, &u) in now.iter().enumerate() {
        size[u] += 1;
        let unit = |i: usize| was[i].map(|o| old[o]);
        same[u] &= unit(i).is_some() && unit(i) == unit(u);
    }
    for (u, ok) in same.iter_mut().enumerate() {
        *ok &= was[u].is_some_and(|o| old_size[old[o]] == size[u]);
    }
    now.iter().map(|&u| same[u]).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(xs: &[(u64, u32)]) -> Vec<Row> {
        let mut v: Vec<Row> = xs.iter().map(|&(h, f)| (h, f, (0, 0))).collect();
        v.sort_unstable();
        v
    }

    #[test]
    fn files_that_share_a_symbol_are_one_unit() {
        let r = rows(&[(1, 0), (2, 1), (3, 2), (1, 3), (3, 3), (4, 4)]);
        assert_eq!(units(&r, 5), [0, 1, 0, 0, 4]);
    }

    #[test]
    fn a_unit_is_the_same_with_the_same_files_only() {
        // Files 0 and 1 were one unit, 2 and 3 another; now 1 left, and 2 and 3 stayed.
        let was = [Some(0), Some(1), Some(2), Some(3)];
        assert_eq!(
            same(&[0, 1, 2, 2], &[0, 0, 2, 2], &was),
            [false, false, true, true]
        );
        // One of the old unit's files is gone.
        assert_eq!(same(&[0], &[0, 0], &[Some(0)]), [false]);
        // A new file joined.
        assert_eq!(same(&[0, 0], &[0], &[Some(0), None]), [false, false]);
        // Two units became one.
        assert_eq!(same(&[0, 0], &[0, 1], &[Some(0), Some(1)]), [false, false]);
        // Renumbered.
        assert_eq!(
            same(&[0, 1, 1], &[0, 0], &[None, Some(0), Some(1)]),
            [false, true, true]
        );
    }
}
