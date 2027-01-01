//! The one place this crate starts threads.
//!
//! A job list goes in, results come out in job order. What the jobs are must
//! not depend on the number of cores: this module decides only who runs them,
//! so output never depends on the machine.

use std::sync::{Mutex, MutexGuard, OnceLock, PoisonError};

/// Cores this process may use, asked for once. 1 where threads do not exist.
pub(crate) fn cores() -> usize {
    static CORES: OnceLock<usize> = OnceLock::new();
    *CORES.get_or_init(|| std::thread::available_parallelism().map_or(1, |n| n.get()))
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Run `work` on every job, on up to one thread per core. The calling thread
/// takes jobs too, so a target without threads (wasm32), or a system that
/// refuses to start one, runs everything here instead of failing.
pub(crate) fn run<J: Send, R: Send>(jobs: Vec<J>, work: impl Fn(J) -> R + Sync) -> Vec<R> {
    let n = jobs.len();
    let workers = cores().min(n);
    if workers <= 1 {
        return jobs.into_iter().map(work).collect();
    }
    let queue = Mutex::new(jobs.into_iter().enumerate());
    let done = Mutex::new(Vec::with_capacity(n));
    let turn = || loop {
        let next = lock(&queue).next();
        let Some((i, job)) = next else { break };
        let result = work(job);
        lock(&done).push((i, result));
    };
    std::thread::scope(|scope| {
        for _ in 1..workers {
            if std::thread::Builder::new()
                .spawn_scoped(scope, turn)
                .is_err()
            {
                break;
            }
        }
        turn();
    });
    let mut done = done.into_inner().unwrap_or_else(PoisonError::into_inner);
    done.sort_unstable_by_key(|&(i, _)| i);
    done.into_iter().map(|(_, r)| r).collect()
}

/// `rows` split into `parts` runs of nearly equal length, as `(start, end)`.
pub(crate) fn split(rows: usize, parts: usize) -> Vec<(usize, usize)> {
    let parts = parts.clamp(1, rows.max(1));
    (0..parts)
        .map(|k| (rows * k / parts, rows * (k + 1) / parts))
        .collect()
}

/// Cut `out` into one band per row range, `row_len` elements a row; the last
/// band may be short. Returns `(start, end, band)` jobs for [`run`].
pub(crate) fn bands<'a, T>(
    mut out: &'a mut [T],
    ranges: &[(usize, usize)],
    row_len: usize,
) -> Vec<(usize, usize, &'a mut [T])> {
    ranges
        .iter()
        .map(|&(start, end)| {
            let len = ((end - start) * row_len).min(out.len());
            let (band, rest) = std::mem::take(&mut out).split_at_mut(len);
            out = rest;
            (start, end, band)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn results_keep_job_order() {
        for n in [0usize, 1, 2, 7, 1000] {
            let got = run((0..n).collect(), |i| i * 3);
            assert_eq!(got, (0..n).map(|i| i * 3).collect::<Vec<_>>());
        }
    }

    #[test]
    fn split_covers_every_row_once() {
        for rows in 1..200 {
            for parts in [1, 2, 3, 16, 500] {
                let s = split(rows, parts);
                assert_eq!(s.len(), parts.min(rows));
                assert_eq!((s[0].0, s[s.len() - 1].1), (0, rows));
                assert!(s.windows(2).all(|w| w[0].1 == w[1].0));
                assert!(s.iter().all(|r| r.1 > r.0));
            }
        }
    }

    #[test]
    fn bands_partition_the_output() {
        let mut out = [0u8; 23];
        let jobs = bands(&mut out, &split(6, 4), 4);
        let lens: Vec<_> = jobs.iter().map(|j| j.2.len()).collect();
        assert_eq!(lens, [4, 8, 4, 7]);
    }
}
