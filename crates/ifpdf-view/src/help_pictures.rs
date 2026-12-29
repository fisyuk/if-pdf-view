




use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread::JoinHandle;

use ifpdf_view_help::Side;

use crate::callout::Target;
use crate::scene::Picture;

/// The only theme there is.
const THEME: &str = "light";

/// What a picture is drawn for: its scene or diagram, whose ids are one set, the language and the display's scale.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub(crate) struct Asked {
    pub scene: String,
    pub language: String,
    /// The scale × 100, so the key compares exactly.
    pub scale: u32,
}

/// The scale a diagram's file is drawn for, × 100.
const WHOLE: u32 = 200;

/// The scale a diagram is asked at for a display of `scale`: whole, or halved where the display
/// would draw it at half its pixels or near it, and lose thin lines.
pub(crate) fn diagram_scale(scale: f64) -> u32 {
    if scale < 1.5 { WHOLE / 2 } else { WHOLE }
}

/// The picture in a diagram's file at `scale` ([`diagram_scale`]): whole, else the mean of each
/// 2 × 2 pixels.
pub(crate) fn decoded(webp: &[u8], scale: u32) -> Result<Picture, String> {
    let told = |error: image_webp::DecodingError| error.to_string();
    let mut decoder = image_webp::WebPDecoder::new(std::io::Cursor::new(webp)).map_err(told)?;
    let (width, height) = decoder.dimensions();
    // The help's parser refuses it by the header; three bytes a pixel are read below.
    if decoder.has_alpha() {
        return Err("it has transparency".to_string());
    }
    let length = decoder.output_buffer_size().ok_or("it is too large")?;
    let mut rgb = vec![0; length];
    decoder.read_image(&mut rgb).map_err(told)?;
    let (pixels, _) = rgb.as_chunks::<3>();
    if scale == WHOLE {
        let rgba = pixels.iter().flat_map(|[r, g, b]| [*r, *g, *b, u8::MAX]);
        return Ok(Picture {
            width,
            height,
            rgba: rgba.collect(),
            callouts: Vec::new(),
        });
    }
    let row = width as usize;
    let mut rgba = Vec::with_capacity(pixels.len());
    for rows in pixels.chunks_exact((2 * row).max(1)) {
        let (upper, lower) = rows.split_at(row);
        let (upper, lower) = (upper.as_chunks::<2>().0, lower.as_chunks::<2>().0);
        for ([a, b], [c, d]) in upper.iter().zip(lower) {
            for (((a, b), c), d) in a.iter().zip(b).zip(c).zip(d) {
                let sum = u16::from(*a) + u16::from(*b) + u16::from(*c) + u16::from(*d);
                rgba.push(u8::try_from((sum + 2) / 4).unwrap_or(u8::MAX));
            }
            rgba.push(u8::MAX);
        }
    }
    Ok(Picture {
        width: width / 2,
        height: height / 2,
        rgba,
        callouts: Vec::new(),
    })
}




pub(crate) struct Cache {
    disk: Option<(PathBuf, u32)>,
    memory: HashMap<Asked, Arc<Picture>>,
    swept: bool,
}

impl Cache {
    /// The cache under `root`, the tile cache's root, for `build`.
    pub(crate) fn new(root: Option<PathBuf>, build: Option<u32>) -> Cache {
        Cache {
            disk: root.zip(build),
            memory: HashMap::new(),
            swept: false,
        }
    }

    fn file(&self, asked: &Asked) -> Option<PathBuf> {
        let (root, build) = self.disk.as_ref()?;
        let folder = format!("{}-{}-{THEME}", asked.language, asked.scale);
        Some(
            root.join("help")
                .join(build.to_string())
                .join(folder)
                .join(&asked.scene),
        )
    }

    /// The picture kept for `asked`: in memory, else read from the disk.
    pub(crate) fn get(&mut self, asked: &Asked) -> Option<Arc<Picture>> {
        if let Some(picture) = self.memory.get(asked) {
            return Some(Arc::clone(picture));
        }
        let file = self.file(asked)?;
        let png = std::fs::read(file.with_extension("png")).ok()?;
        let lines = std::fs::read_to_string(file.with_extension("txt")).ok()?;
        let pixmap = tiny_skia::Pixmap::decode_png(&png).ok()?;
        let callouts = lines
            .lines()
            .map(|line| {
                let mut words = line.split(' ').skip(1);
                let mut edge = || words.next()?.parse::<f64>().ok();
                let rect = [edge()?, edge()?, edge()?, edge()?];
                let side = match words.next() {
                    Some(word) => Some(Side::of(word)?),
                    None => None,
                };
                Some(Target { rect, side })
            })
            .collect::<Option<Vec<_>>>()?;
        let picture = Arc::new(Picture {
            width: pixmap.width(),
            height: pixmap.height(),
            rgba: pixmap.take(),
            callouts,
        });
        self.memory.insert(asked.clone(), Arc::clone(&picture));
        Some(picture)
    }

    /// `picture` kept for `asked`. At the first write to the disk the folders of other builds
    /// under `<root>/help/` are removed, and nothing else. A failed write keeps it in memory.
    pub(crate) fn put(&mut self, asked: Asked, picture: Arc<Picture>) {
        if let (Some(file), Some((root, build))) = (self.file(&asked), self.disk.as_ref()) {
            if !self.swept {
                sweep(&root.join("help"), *build);
                self.swept = true;
            }
            let written = file.parent().map(std::fs::create_dir_all).transpose();
            let written = written.and_then(|_| {
                let png = picture
                    .png()
                    .map_err(|error| std::io::Error::other(error.to_string()))?;
                // The callouts first and the picture last, so a reader that finds the PNG
                // finds its callouts whole.
                keep(&file, "txt", picture.callout_lines().as_bytes())?;
                keep(&file, "png", &png)
            });
            if let Err(error) = written {
                tracing::info!(%error, file = %file.display(), "a help picture not kept on the disk");
            }
        }
        self.memory.insert(asked, picture);
    }
}

/// `bytes` written as `file` with `extension`: to a name of this process's own, then renamed
/// over it, so another View process reading the cache never sees half a file.
fn keep(file: &std::path::Path, extension: &str, bytes: &[u8]) -> std::io::Result<()> {
    let path = file.with_extension(extension);
    let temporary = file.with_extension(format!("{extension}.{}.tmp", std::process::id()));
    std::fs::write(&temporary, bytes)?;
    std::fs::rename(&temporary, &path).inspect_err(|_| {
        let _ = std::fs::remove_file(&temporary);
    })
}

/// The folders of builds other than `build` under `help`, removed.
fn sweep(help: &Path, build: u32) {
    let Ok(entries) = std::fs::read_dir(help) else {
        return;
    };
    let keep = build.to_string();
    for entry in entries.flatten() {
        if entry.file_name().to_str() != Some(keep.as_str()) {
            let _ = std::fs::remove_dir_all(entry.path());
        }
    }
}

/// How a job is drawn: the scene asked, and a flag that cancels it, read between its statements.
pub(crate) type Draw = Box<dyn Fn(&Asked, &AtomicBool) -> Result<Picture, String> + Send>;

/// A job: what to draw, of which opening.
struct Job {
    asked: Asked,
    opening: u64,
    cancel: Arc<AtomicBool>,
}

/// The pictures' thread of one Help window.
pub(crate) struct Runner {
    jobs: Option<Sender<Job>>,
    done: Receiver<(u64, Asked, Result<Picture, String>)>,
    /// The opening the window shows: a result of another is late and dropped.
    opening: Arc<AtomicU64>,
    cancel: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Runner {
    pub(crate) fn new(draw: Draw) -> Runner {
        let (jobs, queue) = mpsc::channel::<Job>();
        let (send, done) = mpsc::channel();
        let opening = Arc::new(AtomicU64::new(0));
        let current = Arc::clone(&opening);
        let thread = std::thread::Builder::new()
            .name("help pictures".into())
            .spawn(move || {
                for job in queue {
                    // The queue of an opening left behind is dropped unseen.
                    if job.opening != current.load(Ordering::Acquire) {
                        continue;
                    }
                    let drawn = draw(&job.asked, &job.cancel);
                    if send.send((job.opening, job.asked, drawn)).is_err() {
                        return;
                    }
                }
            })
            .ok();
        Runner {
            jobs: Some(jobs),
            done,
            opening,
            cancel: Arc::new(AtomicBool::new(false)),
            thread,
        }
    }

    /// A page opened (or the language switched): the running job canceled, the queue dropped,
    /// `scenes` queued in page order.
    pub(crate) fn open(&mut self, scenes: Vec<Asked>) {
        self.cancel.store(true, Ordering::Release);
        self.cancel = Arc::new(AtomicBool::new(false));
        let opening = self.opening.fetch_add(1, Ordering::AcqRel) + 1;
        for asked in scenes {
            let job = Job {
                asked,
                opening,
                cancel: Arc::clone(&self.cancel),
            };
            if let Some(jobs) = &self.jobs {
                let _ = jobs.send(job);
            }
        }
    }

    /// The results of the opening shown, as they came; a late one is dropped.
    pub(crate) fn take(&mut self) -> Vec<(Asked, Result<Picture, String>)> {
        let shown = self.opening.load(Ordering::Acquire);
        self.done
            .try_iter()
            .filter(|(opening, _, _)| *opening == shown)
            .map(|(_, asked, drawn)| (asked, drawn))
            .collect()
    }
}

impl Drop for Runner {
    /// The window closed: the running job canceled, the queue dropped, the thread ended.
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
        self.opening.fetch_add(1, Ordering::AcqRel);
        self.jobs = None;
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Mutex;

    use super::*;

    fn asked(scene: &str) -> Asked {
        Asked {
            scene: scene.to_string(),
            language: "en".to_string(),
            scale: 100,
        }
    }

    /// One with a side and one without.
    fn callouts() -> Vec<Target> {
        let target = |rect, side| Target { rect, side };
        vec![
            target([1.0, 0.0, 2.0, 0.5], Some(Side::Below)),
            target([1.0, 0.5, 1.0, 0.5], None),
        ]
    }

    fn picture(shade: u8) -> Picture {
        Picture {
            width: 2,
            height: 1,
            rgba: vec![shade, shade, shade, 255, 0, 0, 0, 255],
            callouts: callouts(),
        }
    }

    /// a canceled picture never lands on the next page. A runner held by a
    /// gate: page A opened, page B opened, A released; only B's picture is taken, and the thread
    /// ends with the runner.
    #[test]
    fn late_picture() {
        let (release, gate) = mpsc::channel::<()>();
        let gate = Mutex::new(gate);
        let (started, began) = mpsc::channel::<String>();
        let draw: Draw = Box::new(move |asked, _cancel| {
            let _ = started.send(asked.scene.clone());
            if asked.scene == "a" {
                let _ = gate.lock().map(|gate| gate.recv());
            }
            Ok(picture(if asked.scene == "a" { 10 } else { 20 }))
        });
        let mut runner = Runner::new(draw);
        runner.open(vec![asked("a"), asked("a2")]);
        assert_eq!(began.recv().as_deref(), Ok("a"));
        runner.open(vec![asked("b")]);
        release.send(()).expect("the gate");
        assert_eq!(
            began.recv().as_deref(),
            Ok("b"),
            "a2's job is dropped unseen"
        );
        // The guard alone: the runner draws on a thread of its own, with no session whose jobs or
        // wake could show that nothing comes any more.
        let start = crate::hang_tests::start();
        let taken = loop {
            let taken = runner.take();
            if !taken.is_empty() {
                break taken;
            }
            start.check("b's picture comes");
            std::thread::sleep(std::time::Duration::from_millis(5));
        };
        let scenes: Vec<&str> = taken
            .iter()
            .map(|(asked, _)| asked.scene.as_str())
            .collect();
        assert_eq!(scenes, ["b"]);
        drop(runner);
        assert!(began.recv().is_err(), "the thread has ended");
    }

    /// the first picture written for build 2 removes build 1's
    /// folder under `help/`, keeps build 2's and the tiles beside `help/`; it is read back.
    #[test]
    fn cache_sweep() {
        use std::hash::{BuildHasher, RandomState};
        let random = RandomState::new().hash_one(std::process::id());
        let root = std::env::temp_dir().join(format!("ifpdf-view-help-cache-{random:016x}"));
        std::fs::create_dir(&root).expect("the test's own folder");
        for folder in ["help/1/en-100-light", "help/2/en-100-light", "tiles/ab"] {
            std::fs::create_dir_all(root.join(folder)).expect("a folder");
        }
        std::fs::write(root.join("tiles/ab/tile"), b"tile").expect("a tile");
        std::fs::write(root.join("help/2/en-100-light/old.png"), b"kept").expect("a picture");
        let mut cache = Cache::new(Some(root.clone()), Some(2));
        cache.put(asked("one"), Arc::new(picture(30)));
        assert!(!root.join("help/1").exists(), "build 1's pictures removed");
        assert!(root.join("help/2/en-100-light/old.png").exists());
        assert_eq!(
            std::fs::read(root.join("tiles/ab/tile")).ok().as_deref(),
            Some(&b"tile"[..])
        );
        let mut fresh = Cache::new(Some(root.clone()), Some(2));
        let read = fresh.get(&asked("one")).expect("read back from the disk");
        assert_eq!(
            (&read.rgba, &read.callouts),
            (&picture(30).rgba, &callouts())
        );
        std::fs::remove_dir_all(&root).expect("the test's folder removed");
    }
}
