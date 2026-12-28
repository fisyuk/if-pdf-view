//! The help and What's New for a site, the half that draws and writes
//! ([`App::export_help`](crate::App::export_help)): the pictures of the scenes by several threads,
//! their WebP, the diagrams decoded, the new folder. The texts, the names and the index are `ifpdf_view_help::site`'s,
//! whose doc comment has the form of the output.

use std::collections::BTreeMap;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, PoisonError};

use ifpdf_view_commands::{Error, Language, Registrar};
use ifpdf_view_drawing::EngineRender;
use ifpdf_view_help::site::{self, Drawn, File, LANGUAGES, Pictures, Stamp};
use ifpdf_view_help::{Help, functions, parse_scene};
use image_webp::{ColorType, WebPEncoder};

use crate::help_pictures::{decoded, diagram_scale};
use crate::scene::{Look, draw_scene};

/// The pictures' scale: a picture of the site has twice its logical size in pixels.
const SCALE: f64 = 2.0;
/// The most threads that draw.
const THREADS: usize = 8;

/// Why the help was not exported. Nothing of the export is left on the disk.
#[non_exhaustive]
#[derive(Debug)]
pub enum ExportError {
    /// An extension was refused, as at the program's start.
    Start(Error),
    /// The folder is there already; nothing in it was touched.
    Folder(PathBuf),
    /// What the site cannot take, all of it, each with its file or scene.
    Help(Vec<String>),
    /// The disk refused.
    Write(PathBuf, std::io::Error),
}

impl fmt::Display for ExportError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            ExportError::Start(error) => write!(f, "the application did not start: {error}"),
            ExportError::Folder(folder) => write!(
                f,
                "{}: the folder is there already; the export makes a new one",
                folder.display()
            ),
            ExportError::Help(problems) => {
                write!(f, "the help is not exported:\n{}", problems.join("\n"))
            }
            ExportError::Write(path, error) => write!(f, "{}: {error}", path.display()),
        }
    }
}

impl std::error::Error for ExportError {}

/// [`App::export_help`](crate::App::export_help) for the help and the registry of a program named
/// `app`.
pub(crate) fn export(
    help: &Help,
    registrar: &Registrar,
    app: &str,
    stamp: &Stamp,
    folder: &Path,
) -> Result<(), ExportError> {
    let problems = help.check(registrar, &functions(registrar));
    if !problems.is_empty() {
        return Err(ExportError::Help(problems));
    }
    // Asked before the seconds of drawing; `written` asks again by making it.
    if folder.symlink_metadata().is_ok() {
        return Err(ExportError::Folder(folder.to_path_buf()));
    }
    let (pictures, mut problems) = drawn(help);
    let files = match site::files(help, registrar, app, stamp, &pictures) {
        Ok(files) if problems.is_empty() => files,
        Ok(_) => return Err(ExportError::Help(problems)),
        Err(more) => {
            problems.extend(more);
            return Err(ExportError::Help(problems));
        }
    };
    written(folder, &files)
}

/// The pictures of the scenes the pages show, and what stopped the others; also what does not
/// decode of the diagrams they show, whose files go to the site as they are. A picture that was not
/// drawn has an empty one in its place, so that the site's half names its own problems alone.
fn drawn(help: &Help) -> (Pictures, Vec<String>) {
    let jobs: Vec<(String, &'static str)> = (site::scenes(help).into_iter())
        .flat_map(|id| LANGUAGES.map(|language| (id.clone(), language)))
        .collect();
    let results: Mutex<BTreeMap<usize, Result<Drawn, String>>> = Mutex::default();
    let next = AtomicUsize::new(0);
    let threads = std::thread::available_parallelism()
        .map_or(1, usize::from)
        .min(THREADS)
        .min(jobs.len());
    let work = || {
        loop {
            let index = next.fetch_add(1, Ordering::Relaxed);
            let Some((id, language)) = jobs.get(index) else {
                return;
            };
            let result = picture(help, id, language);
            (results.lock().unwrap_or_else(PoisonError::into_inner)).insert(index, result);
        }
    };
    std::thread::scope(|scope| {
        let started: Vec<_> = (0..threads)
            .map(|_| {
                std::thread::Builder::new()
                    .name("help export".into())
                    .spawn_scoped(scope, work)
            })
            .collect();
        // Joined by hand: a panic of a drawing is then no panic of the export, and its scene has
        // no result.
        for thread in started.into_iter().flatten() {
            let _ = thread.join();
        }
    });
    let mut results = results.into_inner().unwrap_or_else(PoisonError::into_inner);
    let (mut pictures, mut problems) = (Pictures::new(), Vec::new());
    for (index, (id, language)) in jobs.into_iter().enumerate() {
        let result = (results.remove(&index))
            .unwrap_or_else(|| Err("the thread that draws it stopped".to_string()));
        let picture = result.unwrap_or_else(|why| {
            problems.push(format!("scenes/{id}.txt, `{language}`: {why}"));
            Drawn {
                width: 1,
                height: 1,
                webp: Vec::new(),
            }
        });
        pictures.insert((id, language), picture);
    }
    for id in site::diagrams(help) {
        // One that is not there is the site's half to tell.
        let Some(diagram) = help.diagram(&id) else {
            continue;
        };
        for language in LANGUAGES {
            let webp = &diagram.drawing(language).webp;
            if let Err(why) = decoded(webp, diagram_scale(SCALE)) {
                problems.push(format!("diagrams/{id}.{language}.webp: {why}"));
            }
        }
    }
    (pictures, problems)
}

/// One scene in one language: drawn by the engine as the Help window draws it, its badges painted
/// in, encoded.
fn picture(help: &Help, id: &str, language: &str) -> Result<Drawn, String> {
    let text = help.scene(id).ok_or("no such scene")?;
    let scene =
        parse_scene(text).map_err(|error| format!("line {}: {}", error.line, error.text))?;
    let look = Look {
        language: Language::new(language),
        scale: SCALE,
    };
    let never = AtomicBool::new(false);
    let picture = draw_scene(&scene, &[], Arc::new(EngineRender), &look, &never)
        .and_then(|picture| picture.with_badges(SCALE))
        .map_err(|error| error.to_string())?;
    let logical = |pixels: u32| (f64::from(pixels) / SCALE).round() as u32;
    Ok(Drawn {
        width: logical(picture.width),
        height: logical(picture.height),
        webp: webp(picture.width, picture.height, &picture.rgba)?,
    })
}

/// The picture's opaque RGBA rows as a lossless WebP file.
fn webp(width: u32, height: u32, rgba: &[u8]) -> Result<Vec<u8>, String> {
    // The encoder's own answer to pixels that do not fill the size is a panic.
    if u64::from(width) * u64::from(height) * 4 != rgba.len() as u64 {
        return Err("the pixels do not fill the picture".to_string());
    }
    let (pixels, _) = rgba.as_chunks::<4>();
    let rgb: Vec<u8> = pixels
        .iter()
        .flat_map(|[r, g, b, _]| [*r, *g, *b])
        .collect();
    let mut out = Vec::new();
    (WebPEncoder::new(&mut out).encode(&rgb, width, height, ColorType::Rgb8))
        .map_err(|error| error.to_string())?;
    Ok(out)
}

/// Makes `folder`, which must not be there, and writes the files into it; where that fails, the
/// folder it made is removed.
fn written(folder: &Path, files: &[File]) -> Result<(), ExportError> {
    let refused = |path: &Path, error| ExportError::Write(path.to_path_buf(), error);
    std::fs::create_dir(folder).map_err(|error| match error.kind() {
        std::io::ErrorKind::AlreadyExists => ExportError::Folder(folder.to_path_buf()),
        _ => refused(folder, error),
    })?;
    let write = |file: &File| {
        let path = folder.join(&file.path);
        let parent = path.parent().unwrap_or(folder);
        std::fs::create_dir_all(parent).map_err(|error| refused(parent, error))?;
        std::fs::write(&path, &file.bytes).map_err(|error| refused(&path, error))
    };
    files.iter().try_for_each(write).inspect_err(|_| {
        if let Err(error) = std::fs::remove_dir_all(folder) {
            tracing::error!(path = %folder.display(), %error, "the folder is not removed");
        }
    })
}

#[cfg(test)]
mod tests {
    use super::{ExportError, File};

    /// A picture of six colors comes back from its WebP; pixels that do not fill the size are an
    /// error.
    #[test]
    fn webp() {
        let colors: [[u8; 3]; 6] = [
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [250, 200, 10],
            [10, 60, 120],
            [1, 2, 3],
        ];
        let rgba: Vec<u8> = (colors.iter())
            .flat_map(|[r, g, b]| [*r, *g, *b, 255])
            .collect();
        let file = super::webp(3, 2, &rgba).expect("a picture");
        let mut decoder =
            image_webp::WebPDecoder::new(std::io::Cursor::new(file)).expect("a WebP file");
        assert_eq!(decoder.dimensions(), (3, 2));
        assert!(!decoder.has_alpha());
        let mut back = vec![0; 3 * 2 * 3];
        decoder.read_image(&mut back).expect("its pixels");
        assert_eq!(back, colors.concat());

        super::webp(3, 3, &rgba).expect_err("a row is missing");
        super::webp(3, 1, &rgba).expect_err("a row too many");
    }

    /// A diagram as the window and the export decode it: whole, or each four pixels as their mean; a
    /// file cut in its data is refused.
    #[test]
    fn decoded() {
        use crate::help_pictures::{decoded, diagram_scale};
        // Two rows of 4 pixels: the left four differ, the right four are one color.
        let rows: [[[u8; 3]; 4]; 2] = [
            [[0, 10, 200], [40, 10, 0], [7, 8, 9], [7, 8, 9]],
            [[80, 10, 100], [120, 50, 100], [7, 8, 9], [7, 8, 9]],
        ];
        let rgba: Vec<u8> = (rows.iter().flatten())
            .flat_map(|[r, g, b]| [*r, *g, *b, 255])
            .collect();
        let file = super::webp(4, 2, &rgba).expect("a picture");
        let whole = decoded(&file, diagram_scale(2.0)).expect("it decodes");
        assert_eq!((whole.width, whole.height), (4, 2));
        assert_eq!(whole.rgba, rgba);
        let half = decoded(&file, diagram_scale(1.0)).expect("it decodes");
        assert_eq!((half.width, half.height), (2, 1));
        assert_eq!(half.rgba, [60, 20, 100, 255, 7, 8, 9, 255]);

        let cut = file.get(..file.len() - 6).expect("the file is longer");
        assert!(decoded(cut, 200).is_err(), "a file cut in its data");
    }

    /// A folder found is not touched; a write that fails leaves no folder.
    #[test]
    fn written() {
        let base = std::env::temp_dir().join(format!("ifpdf-view-export-{}", std::process::id()));
        std::fs::create_dir(&base).expect("a temporary folder");
        let file = |path: &str| File {
            path: path.to_string(),
            bytes: path.as_bytes().to_vec(),
        };

        let found = base.join("found");
        std::fs::create_dir(&found).expect("a folder");
        std::fs::write(found.join("en"), "mine").expect("a file");
        let answer = super::written(&found, &[file("en"), file("index.json")]);
        assert!(matches!(answer, Err(ExportError::Folder(_))), "{answer:?}");
        assert_eq!(std::fs::read(found.join("en")).expect("a file"), b"mine");
        let names = std::fs::read_dir(&found).expect("a folder").count();
        assert_eq!(names, 1, "the folder found stays as it was");

        // The second file's folder is the first file.
        let broken = base.join("broken");
        let answer = super::written(&broken, &[file("en"), file("en/page.html")]);
        assert!(matches!(answer, Err(ExportError::Write(..))), "{answer:?}");
        assert!(!broken.exists(), "the folder it made is removed");

        let whole = base.join("whole");
        super::written(&whole, &[file("en/page.html"), file("index.json")]).expect("a new folder");
        let page = std::fs::read(whole.join("en/page.html")).expect("a file");
        assert_eq!(page, b"en/page.html");
        std::fs::remove_dir_all(&base).expect("the test's own folder");
    }
}
