//! One plates call of a window cut into horizontal strips asked at once.
//!
//!
//!
//!

use std::panic::resume_unwind;
use std::time::{Duration, Instant};

use crate::work::Strips;
use crate::{DrawError, Failure, Region, TILE_SIDE};

/// The least area of a strip in the mean, pixels: two squares of 512 × 512. A call under two such
/// strips stays one.
const LEAST: u64 = 2 * 512 * 512;

/// The fewest threads of a strip: the engine's page record serves only a render with more than
/// one.
const THREADS: usize = 2;

/// The strips of `region`, on the tile grid, for a call granted `threads`: whole rows of tiles,
/// from the top, as equal as can be; at most `most` of them, each of [`THREADS`] and [`LEAST`].
/// At least one, then the region itself.
pub(crate) fn cut(region: Region, most: usize, threads: usize) -> Vec<Region> {
    let bottom = region.y.saturating_add(region.height);
    let first = region.y / TILE_SIDE;
    let rows = bottom.div_ceil(TILE_SIDE).saturating_sub(first);
    let area = u64::from(region.width) * u64::from(region.height);
    let count = [threads / THREADS, rows as usize, (area / LEAST) as usize]
        .into_iter()
        .fold(most, usize::min)
        .max(1) as u32;
    let edge = |index: u32| (first + rows * index / count).saturating_mul(TILE_SIDE);
    (0..count)
        .map(|index| {
            let top = edge(index).max(region.y);
            Region {
                y: top,
                height: edge(index + 1).min(bottom).saturating_sub(top),
                ..region
            }
        })
        .collect()
}

/// The answer of `call` for the region `whole` through its `parts` ([`cut`]) at once, the first on
/// the calling thread, `threads` shared among them; one part: one call. Once every part has ended:
/// - all well: what they drew, in their order, and the strips made;
/// - one canceled: canceled; one refused for its spot planes or for the size of an image: that
///   refusal, for the caller to ask the whole again under another limit;
/// - one refused for anything else: the whole in one call at `threads`, its answer the call's and
///   no strips, unless the request is `canceled` by then;
/// - a panic goes on in the calling thread with its own message.
pub(crate) fn run<T: Send>(
    whole: Region,
    parts: &[Region],
    threads: usize,
    canceled: impl Fn() -> bool,
    call: impl Fn(Region, usize) -> Result<T, Failure> + Sync,
) -> (Result<Vec<T>, Failure>, Option<Strips>) {
    let one = || (call(whole, threads).map(|drawn| vec![drawn]), None);
    let (first, rest) = match parts.split_first() {
        Some((first, rest)) if !rest.is_empty() => (first, rest),
        _ => return one(),
    };
    let share = threads / parts.len();
    let timed = |part: Region| {
        let started = Instant::now();
        (call(part, share), started.elapsed())
    };
    let ended = std::thread::scope(|scope| {
        let others: Vec<_> = (rest.iter())
            .map(|&part| scope.spawn(move || timed(part)))
            .collect();
        let first = timed(*first);
        // All joined before a panic goes on, so that it is the strip's own.
        let others: Vec<_> = others.into_iter().map(|other| other.join()).collect();
        std::iter::once(first)
            .chain((others.into_iter()).map(|other| other.unwrap_or_else(|p| resume_unwind(p))))
            .collect::<Vec<_>>()
    });
    let took: Duration = ended.iter().map(|(_, took)| *took).sum();
    let strips = Strips {
        count: parts.len(),
        each: took / parts.len() as u32,
    };
    let (mut drawn, mut again, mut refused) = (Vec::with_capacity(parts.len()), None, false);
    for (answer, _) in ended {
        match answer {
            Ok(part) => drawn.push(part),
            Err(Failure::Other(DrawError::Canceled)) => return (stopped(), None),
            Err(error @ (Failure::Spots(_) | Failure::Image(..))) => again = Some(error),
            Err(Failure::Other(_)) => refused = true,
        }
    }
    match again {
        Some(error) => (Err(error), None),
        None if !refused => (Ok(drawn), Some(strips)),
        None if canceled() => (stopped(), None),
        None => {
            drop(drawn);
            one()
        }
    }
}

/// A canceled call's answer.
fn stopped<T>() -> Result<T, Failure> {
    Err(Failure::Other(DrawError::Canceled))
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;
    use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};

    use super::{cut, run};
    use crate::{DrawError, Failure, Region, TILE_SIDE, refused};

    /// `rows` rows of 8 tiles from the grid's row 2, the last row cut by the raster's edge.
    fn window(rows: u32) -> Region {
        Region {
            x: 256,
            y: 512,
            width: 8 * TILE_SIDE,
            height: rows * TILE_SIDE - 100,
        }
    }

    /// How a test's strip ends.
    #[derive(Clone, Copy)]
    enum End {
        Well,
        Refused,
        Spots,
        Canceled,
    }

    fn end(region: Region, how: End) -> Result<Region, Failure> {
        match how {
            End::Well => Ok(region),
            End::Refused => Err(refused("render.limit", "a strip's memory").into()),
            End::Spots => Err(Failure::Spots(refused("render.limit", "spots"))),
            End::Canceled => Err(DrawError::Canceled.into()),
        }
    }




    #[test]
    fn a_strip_that_fails() {
        const GRANT: usize = 9;
        let whole = window(8);
        let parts = cut(whole, 4, GRANT);
        assert_eq!(parts.len(), 4);
        // The answer, the strips made and the calls beyond the four, for the second strip's end
        // and the whole call's.
        let ask = |second: End, all: End| {
            let calls = Mutex::new(Vec::new());
            let (answer, strips) = run(
                whole,
                &parts,
                GRANT,
                || false,
                |region, threads| {
                    calls.lock().unwrap().push((region, threads));
                    let how = if region == whole {
                        all
                    } else if region == parts[1] {
                        second
                    } else {
                        End::Well
                    };
                    end(region, how)
                },
            );
            let mut calls = calls.into_inner().unwrap();
            let more = calls.split_off(4);
            assert!(calls.iter().all(|(region, _)| parts.contains(region)));
            (answer, strips.map(|strips| strips.count), more)
        };

        let (answer, strips, more) = ask(End::Well, End::Well);
        assert!(answer.is_ok_and(|drawn| drawn == parts), "in their order");
        assert_eq!((strips, more), (Some(4), vec![]));

        let (answer, strips, more) = ask(End::Refused, End::Well);
        assert!(answer.is_ok_and(|drawn| drawn == [whole]), "one call's");
        assert_eq!((strips, more), (None, vec![(whole, GRANT)]));
        let (answer, strips, more) = ask(End::Refused, End::Spots);
        assert!(matches!(answer, Err(Failure::Spots(_))), "one call's error");
        assert_eq!((strips, more), (None, vec![(whole, GRANT)]));

        let (answer, strips, more) = ask(End::Canceled, End::Well);
        assert!(matches!(answer, Err(Failure::Other(DrawError::Canceled))));
        assert_eq!((strips, more), (None, vec![]));
        let (answer, strips, more) = ask(End::Spots, End::Well);
        assert!(matches!(answer, Err(Failure::Spots(_))));
        assert_eq!((strips, more), (None, vec![]));

        // The flag set once every strip has begun; then one is refused, the others end well.
        let flag = AtomicBool::new(false);
        let (begun, ended) = (AtomicUsize::new(0), AtomicUsize::new(0));
        let (answer, strips) = run(
            whole,
            &parts,
            GRANT,
            || flag.load(Ordering::SeqCst),
            |region, _| {
                if begun.fetch_add(1, Ordering::SeqCst) + 1 == parts.len() {
                    flag.store(true, Ordering::SeqCst);
                }
                while !flag.load(Ordering::SeqCst) {
                    std::thread::yield_now();
                }
                ended.fetch_add(1, Ordering::SeqCst);
                let refused = region == parts[1];
                end(region, if refused { End::Refused } else { End::Well })
            },
        );
        assert!(matches!(answer, Err(Failure::Other(DrawError::Canceled))));
        assert!(strips.is_none());
        let counts = [begun, ended].map(AtomicUsize::into_inner);
        assert_eq!(counts, [4, 4], "each once, none after the cancel");

        for grant in 1..=17 {
            for rows in 1..=12 {
                let (whole, at) = (window(rows), format!("{grant} threads, {rows} rows"));
                let parts = cut(whole, 4, grant);
                let mut below = whole.y;
                for part in &parts {
                    assert_eq!((part.x, part.width), (whole.x, whole.width), "{at}");
                    assert_eq!(part.y, below, "{at}: no gap, no overlap");
                    assert!(part.y.is_multiple_of(TILE_SIDE) && part.height > 0, "{at}");
                    below += part.height;
                }
                assert_eq!(below, whole.y + whole.height, "{at}: the whole");
                let threads = Mutex::new(0);
                let (answer, _) = run(
                    whole,
                    &parts,
                    grant,
                    || false,
                    |region, share| {
                        *threads.lock().unwrap() += share;
                        end(region, End::Well)
                    },
                );
                assert!(answer.is_ok(), "{at}");
                let threads = threads.into_inner().unwrap();
                assert!(threads <= grant, "{at}: {threads} asked");
            }
        }
    }
}
