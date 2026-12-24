//! The formats extensions read: which
//! format a file is ([`claims`]), and a file open by its reader ([`ReaderFile`]): the instances of
//! the guest made for this file alone, a share of the session's ([`Readers`]), each told `Describe`
//! once, their answers checked, their calls cancelable. What a reader does wrong breaks the file, never the extension: the file
//! may be the cause. A format whose files go to a command reads nothing.
//!

use std::panic::{AssertUnwindSafe, catch_unwind};
use std::sync::Arc;
use std::time::Instant;

use ifpdf_host::Cancel;
use ifpdf_view_document::{
    Document, FormatError, FormatFile, FormatInk, FormatPage, format_hash, sha256,
};
use ifpdf_view_drawing::canceled;
use ifpdf_view_extension as wire;
use ifpdf_view_extension::{Gives, Guest, INKS_MAX, NAME_MAX, PAGES_MAX, Reach};

use super::readers::{Place, Readers, Share};
use super::{GuestMaker, Hosted, Origin};
use crate::Error;
use crate::jobs::{JobError, JobStop, panic_message};

/// The most bytes a call of `read` gives the reader of a document.
const READ_MAX: u32 = 16 << 20;
/// The shortest and the longest side of a page, points.
const SIDE_MIN: f64 = 0.01;
const SIDE_MAX: f64 = 200_000.0;
/// Where the engine looks for a PDF's header: `%PDF-` starts within the first this many bytes.
const HEADER_WINDOW: usize = 1024;

/// The most bytes read of the beginning of a file longer than a PDF may be, to tell its format: a
/// declared [`wire::Start::at`] has no bound of its own.
const HEAD_MOST: u64 = 1 << 20;

/// A format as registered: its extension's guest, its declaration and what makes an instance.
#[derive(Clone)]
pub(crate) struct Format {
    pub(super) hosted: Arc<Hosted>,
    pub(super) decl: wire::FormatDecl,
    pub(super) make: GuestMaker,
}

/// The one of `formats` a file is, by its name and its bytes: none where nothing is
/// registered, with no byte looked at, or where the bytes have a PDF's header where the engine takes
/// one ([`HEADER_WINDOW`]), whatever the name; else
/// the first whose leading bytes the file has; else the first that declares none and names the
/// file's extension.
pub(crate) fn claims<'f>(
    formats: impl Iterator<Item = &'f wire::FormatDecl> + Clone,
    name: &str,
    bytes: &[u8],
) -> Option<usize> {
    formats.clone().next()?;
    let header = b"%PDF-";
    let mut heads = bytes.windows(header.len()).take(HEADER_WINDOW);
    if heads.any(|head| head == header) {
        return None;
    }
    let begins = |start: &wire::Start| {
        let at = usize::try_from(start.at).unwrap_or(usize::MAX);
        (bytes.get(at..)).is_some_and(|rest| rest.starts_with(&start.bytes))
    };
    let named = (std::path::Path::new(name).extension())
        .map(|extension| extension.to_string_lossy().to_lowercase());
    let by_bytes = (formats.clone()).position(|format| format.starts.iter().any(begins));
    by_bytes.or_else(|| {
        let named = named?;
        (formats.clone())
            .position(|format| format.starts.is_empty() && format.extensions.contains(&named))
    })
}

/// Why a declaration of a format is refused, its id apart: a name that is no name, neither an
/// extension nor a leading byte, the extension `pdf`; and, where its files go to a command, an
/// outside guest, which could do nothing with a path and would learn the user's folders by it, or
/// a leading byte, since none of such a file is read.
pub(super) fn refused(decl: &wire::FormatDecl, origin: Origin) -> Option<String> {
    let command = matches!(decl.gives, Gives::Command { .. });
    let word = |extension: &String| {
        let plain = |c: char| c.is_ascii_lowercase() || c.is_ascii_digit();
        !extension.is_empty() && extension.chars().all(plain)
    };
    let id = &decl.id;
    if !is_name(&decl.name) {
        Some(format!("the format `{id}` has no name to show"))
    } else if decl.extensions.is_empty() && decl.starts.is_empty() {
        let reason = "names neither an extension nor a leading byte";
        Some(format!("the format `{id}` {reason}"))
    } else if decl.starts.iter().any(|start| start.bytes.is_empty()) {
        Some(format!("the format `{id}` has an empty leading byte"))
    } else if command && !origin.native() {
        let reason = "gives its files to a command, which no outside extension may";
        Some(format!("the format `{id}` {reason}"))
    } else if command && !decl.starts.is_empty() {
        let reason = "gives its files to a command and names a leading byte";
        Some(format!("the format `{id}` {reason}"))
    } else {
        (decl.extensions.iter())
            .find(|e| !word(e) || *e == "pdf")
            .map(|e| format!("the format `{id}` names the extension `{e}`"))
    }
}

/// Why `decl` cannot stand beside `other`: both name an extension whose files go to a command by
/// one of them.
pub(super) fn disputed(decl: &wire::FormatDecl, other: &wire::FormatDecl) -> Option<String> {
    let command = |decl: &wire::FormatDecl| matches!(decl.gives, Gives::Command { .. });
    let both = (decl.extensions.iter())
        .find(|extension| other.extensions.contains(extension))
        .filter(|_| command(decl) || command(other))?;
    let (id, first) = (&decl.id, &other.id);
    Some(format!(
        "the format `{id}` names the extension `{both}` of the format `{first}`"
    ))
}

/// A name to show: 1 to 255 bytes, none of the characters that disturb the text around it
/// ([`wire::disturbs`]).
fn is_name(name: &str) -> bool {
    (1..=NAME_MAX).contains(&name.len()) && !name.chars().any(wire::disturbs)
}

impl Format {
    /// How much of the beginning of a file of `length` bytes [`Format::length_refused`] is given:
    /// none of one a PDF may be as long as, nor where no format is registered; else as far as
    /// [`claims`] looks, at most [`HEAD_MOST`].
    pub(crate) fn head_length<'f>(
        formats: impl Iterator<Item = &'f wire::FormatDecl>,
        length: u64,
    ) -> u64 {
        if ifpdf_view_document::length_refused(length).is_none() {
            return 0;
        }
        // The window's last header, whole.
        let header = HEADER_WINDOW as u64 + 4;
        let end =
            |start: &wire::Start| u64::from(start.at).saturating_add(start.bytes.len() as u64);
        let furthest = formats.map(|format| format.starts.iter().map(end).fold(header, u64::max));
        furthest.max().unwrap_or(0).min(HEAD_MOST).min(length)
    }

    /// Why a file of `length` bytes named `name` is not read whole: longer than a PDF may be, and
    /// none of `formats` claims it by its name and its `head` ([`Format::head_length`]).
    pub(crate) fn length_refused<'f>(
        formats: impl Iterator<Item = &'f wire::FormatDecl> + Clone,
        name: &str,
        length: u64,
        head: &[u8],
    ) -> Option<String> {
        ifpdf_view_document::length_refused(length)
            .filter(|_| claims(formats, name, head).is_none())
            .map(|error| error.to_string())
    }

    /// The extension whose format it is.
    pub(crate) fn extension(&self) -> &'static str {
        self.hosted.id
    }

    pub(crate) fn decl(&self) -> &wire::FormatDecl {
        &self.decl
    }

    /// Whether its files hold pages: a document.
    pub(crate) fn pages(&self) -> bool {
        self.decl.gives == Gives::Pages
    }

    /// The command its files go to, if they go to one.
    pub(crate) fn command(&self) -> Option<&str> {
        match &self.decl.gives {
            Gives::Command { id } => Some(id),
            Gives::Pages => None,
        }
    }

    /// Whether a file of this name goes to its command: by its extension, any case.
    pub(crate) fn takes(&self, name: &str) -> bool {
        let extension = std::path::Path::new(name).extension();
        self.command().is_some()
            && extension.is_some_and(|extension| {
                (self.decl.extensions.iter()).any(|own| extension.eq_ignore_ascii_case(own))
            })
    }

    /// Why nothing may be asked of its extension now: off, or stopped.
    pub(crate) fn refusal(&self) -> Option<Error> {
        self.hosted.refusal()
    }

    /// A new instance told `Describe` through `reach`, with its answer.
    fn instance(&self, reach: &mut FileReach<'_>) -> Result<(Box<dyn Guest>, wire::Response), End> {
        let mut guest = catch_unwind(AssertUnwindSafe(|| (self.make)()))
            .map_err(|payload| End::broken(panic_message(payload.as_ref())))?;
        let request = wire::Request::Describe {
            format: self.decl.id.clone(),
            length: reach.bytes.len() as u64,
        };
        let response = reach.call(guest.as_mut(), request)?;
        Ok((guest, response))
    }

    /// Opens the file `bytes` by the format's reader: the first instance is told
    /// `Describe` and its answer, checked, is the document. It is one of the session's `readers`,
    /// and waits for its place among them. Refused with the extension off or stopped; a reader that
    /// fails or goes over a limit is `format.failed`.
    pub(crate) fn open(
        &self,
        bytes: Vec<u8>,
        readers: &Arc<Readers>,
        stop: &JobStop,
    ) -> Result<Document, JobError> {
        let refused = |error: Error| JobError::Failed(error);
        if let Some(error) = self.hosted.refusal() {
            return Err(refused(error));
        }
        let cancel = Cancel::new();
        let flag = cancel.clone();
        stop.on_stop(move || flag.cancel());
        let started = Instant::now();
        let file_hash = sha256(&bytes);
        let hash = format_hash(
            file_hash,
            self.hosted.component,
            &self.decl.id,
            &self.hosted.about.version,
        );
        let hash_time = started.elapsed();
        let length = bytes.len() as u64;
        let mut file = ReaderFile {
            format: self.clone(),
            bytes,
            pages: Vec::new(),
            inks: Vec::new(),
            share: readers.share(&self.hosted),
        };
        let first = || {
            let ends = |_: Option<&str>| {
                let ended = canceled(&cancel) || self.hosted.refusal().is_some();
                ended.then_some(End::Canceled)
            };
            let mut place = file.share.take(ends)?;
            let (guest, response) = file.instance(&cancel)?;
            let described = described(response).map_err(End::broken)?;
            place.guest = Some(guest);
            Ok(described)
        };
        let described = first();
        match described {
            Ok((pages, inks)) => {
                (file.pages, file.inks) = (pages, inks);
                let file = Arc::new(file);
                Ok(Document::of_format(
                    file, length, file_hash, hash, hash_time,
                ))
            }
            // Ended by its job's stop, or by the extension gone off meanwhile.
            Err(End::Canceled) => Err(self.hosted.refusal().map_or(JobError::Stopped, refused)),
            Err(End::Broken(reason)) => Err(refused(self.failed(&reason))),
        }
    }

    /// The error of a file the reader failed on.
    fn failed(&self, reason: &str) -> Error {
        Error::new("format.failed")
            .arg("format", &self.decl.name)
            .arg("reason", reason)
    }
}

/// How a call of a reader ended without its answer: canceled, the file not at fault, or the file
/// broken, with the reason ([`End::broken`]).
enum End {
    Canceled,
    Broken(String),
}

impl End {
    /// The file broken for `reason`, which may be the reader's own words ([`wire::cut_reason`]).
    fn broken(reason: impl AsRef<str>) -> End {
        End::Broken(wire::cut_reason(reason.as_ref()))
    }
}

/// A draw refused for `error`.
fn refused_draw(error: Error) -> FormatError {
    FormatError::Refused {
        code: error.code,
        args: error.args,
    }
}

/// A file open by its format's reader.
struct ReaderFile {
    format: Format,
    bytes: Vec<u8>,
    pages: Vec<FormatPage>,
    inks: Vec<FormatInk>,
    /// Its instances, each told `Describe`, of the session's.
    share: Share,
}

impl ReaderFile {
    /// A new instance told `Describe`, with its answer.
    fn instance(&self, cancel: &Cancel) -> Result<(Box<dyn Guest>, wire::Response), End> {
        (self.format).instance(&mut FileReach::new(
            &self.format.hosted,
            &self.bytes,
            cancel,
        ))
    }

    /// Why nothing is asked of the file's reader now: its extension off or stopped, the file
    /// broken.
    fn refusal(&self, broken: Option<&str>) -> Option<FormatError> {
        let failed = || Some(self.format.failed(broken?));
        (self.format.hosted.refusal())
            .or_else(failed)
            .map(refused_draw)
    }

    /// An instance told `Describe`: one of the file's at rest, else a new one, else the next one
    /// free ([`Share::take`]). A new one that does not start is no fault of a file described once,
    /// but of what is around it, its memory first: another instance of the file draws, and with
    /// none this draw alone fails.
    fn take(&self, cancel: &Cancel) -> Result<Place<'_>, FormatError> {
        let ends = |broken: Option<&str>| {
            let canceled = || canceled(cancel).then_some(FormatError::Canceled);
            self.refusal(broken).or_else(canceled)
        };
        loop {
            let mut place = self.share.take(ends).inspect_err(|_| self.release())?;
            if place.guest.is_some() {
                return Ok(place);
            }
            match self.instance(cancel) {
                Ok((guest, _)) => {
                    place.guest = Some(guest);
                    return Ok(place);
                }
                Err(End::Broken(reason)) => {
                    let format = &self.format.decl.id;
                    tracing::warn!(%format, %reason, "another instance of a reader did not start");
                    if !place.unstarted() {
                        return Err(refused_draw(self.format.failed(&reason)));
                    }
                }
                Err(End::Canceled) => return Err(self.end(End::Canceled)),
            }
        }
    }

    /// The error of a call that ended so; a broken file is marked, the first reason kept. A call
    /// ended because the extension went off is refused for that, not canceled.
    fn end(&self, end: End) -> FormatError {
        if let End::Broken(reason) = end
            && self.share.breaks(&reason)
        {
            let format = &self.format.decl.id;
            tracing::warn!(%format, %reason, "a format's reader failed");
        }
        self.release();
        (self.refusal(self.share.broken().as_deref())).unwrap_or(FormatError::Canceled)
    }
}

impl FormatFile for ReaderFile {
    fn format(&self) -> &str {
        &self.format.decl.name
    }

    fn extension(&self) -> &str {
        self.format.extension()
    }

    fn pages(&self) -> &[FormatPage] {
        &self.pages
    }

    fn inks(&self) -> &[FormatInk] {
        &self.inks
    }

    fn at_once(&self) -> usize {
        self.share.most()
    }

    fn release(&self) {
        if self.refusal(self.share.broken().as_deref()).is_some() {
            self.share.rest();
        }
    }

    fn draw(
        &self,
        page: usize,
        ppi: u32,
        region: [u32; 4],
        cancel: &Cancel,
    ) -> Result<Vec<Vec<u8>>, FormatError> {
        let inks = (page.checked_sub(1))
            .and_then(|index| self.pages.get(index))
            .map_or(&[][..], |page| &page.inks);
        let mut place = self.take(cancel)?;
        let Some(guest) = &mut place.guest else {
            return Err(FormatError::Canceled);
        };
        let [left, top, right, bottom] = region.map(|v| usize::try_from(v).unwrap_or(usize::MAX));
        let samples = right.saturating_sub(left) * bottom.saturating_sub(top);
        let mut reach = FileReach::new(&self.format.hosted, &self.bytes, cancel);
        (reach.inks, reach.samples) = (inks, samples);
        reach.plates = vec![None; inks.len()];
        let request = wire::Request::Draw {
            format: self.format.decl.id.clone(),
            page,
            ppi,
            region,
            inks: self.inks.len(),
        };
        let drawn = (reach.call(guest.as_mut(), request)).and_then(|response| {
            match (response, reach.plates()) {
                (wire::Response::Done, Some(plates)) => Ok(plates),
                (wire::Response::Done, None) => Err(End::broken("a plate is missing")),
                _ => Err(End::broken("an answer out of place to `draw`")),
            }
        });
        drawn.map_err(|end| {
            // A trapped instance answers no more, and a canceled one was stopped halfway.
            place.guest = None;
            self.end(end)
        })
    }
}

/// What a reader reaches during a call: the file's bytes, the plates it hands over, and the job's
/// cancel flag and the extension's switch, looked at in every call.
struct FileReach<'c> {
    hosted: &'c Hosted,
    bytes: &'c [u8],
    cancel: &'c Cancel,
    /// The inks of the page drawn, the bytes of a plate, and the plates handed over; none while it
    /// describes.
    inks: &'c [usize],
    samples: usize,
    plates: Vec<Option<Vec<u8>>>,
    /// Why the call ends here: a limit gone over.
    broken: Option<String>,
    /// The guest was told of the cancel, or of its switch gone off.
    canceled: bool,
}

impl<'c> FileReach<'c> {
    fn new(hosted: &'c Hosted, bytes: &'c [u8], cancel: &'c Cancel) -> Self {
        FileReach {
            hosted,
            bytes,
            cancel,
            inks: &[],
            samples: 0,
            plates: Vec::new(),
            broken: None,
            canceled: false,
        }
    }

    /// One request to `guest`: its answer, or how the call ended. A cancel is no fault of the
    /// file, whatever the guest made of it; one that comes too late changes no answer.
    fn call(
        &mut self,
        guest: &mut dyn Guest,
        request: wire::Request,
    ) -> Result<wire::Response, End> {
        if canceled(self.cancel) {
            return Err(End::Canceled);
        }
        let outcome = catch_unwind(AssertUnwindSafe(|| guest.handle(self, request)));
        if let Some(reason) = self.broken.take() {
            return Err(End::broken(reason));
        }
        match outcome {
            _ if self.canceled => Err(End::Canceled),
            Ok(Ok(response)) => Ok(response),
            _ if canceled(self.cancel) => Err(End::Canceled),
            Ok(Err(failure)) => Err(End::broken(
                (failure.args.iter())
                    .find(|(name, _)| name == "reason")
                    .map_or_else(|| failure.to_string(), |(_, value)| value.clone()),
            )),
            Err(payload) => Err(End::broken(panic_message(payload.as_ref()))),
        }
    }

    /// The plates handed over, in the order of the page's inks; none where one is missing.
    fn plates(&mut self) -> Option<Vec<Vec<u8>>> {
        std::mem::take(&mut self.plates).into_iter().collect()
    }

    /// The failure that ends the call.
    fn ended(&self) -> wire::Failure {
        let reason = self.broken.as_deref().unwrap_or("canceled");
        wire::Failure::new(wire::ENDED).arg("reason", reason)
    }

    /// Refuses a call that has ended.
    fn goes_on(&mut self) -> Result<(), wire::Failure> {
        self.canceled |= canceled(self.cancel) || self.hosted.refusal().is_some();
        match self.broken.is_some() || self.canceled {
            true => Err(self.ended()),
            false => Ok(()),
        }
    }
}

/// A failure of the reader's own call, which goes on.
fn no(reason: impl std::fmt::Display) -> wire::Failure {
    wire::Failure::new("extension.failed").arg("reason", reason)
}

impl Reach for FileReach<'_> {
    fn ask(&mut self, query: wire::Query) -> Result<wire::Answer, wire::Failure> {
        self.goes_on()?;
        match query {
            wire::Query::Canceled => Ok(wire::Answer::Canceled(false)),
            _ => Err(no("a format's reader asks for no window")),
        }
    }

    fn read(&mut self, file: u32, at: u64, length: u32) -> Result<Vec<u8>, wire::Failure> {
        self.goes_on()?;
        if file != 0 {
            return Err(no(format!("no file {file}")));
        }
        if length > READ_MAX {
            return Err(no(format!("a read of {length} bytes, over {READ_MAX}")));
        }
        let part = usize::try_from(at).ok().and_then(|from| {
            let to = from.checked_add(usize::try_from(length).ok()?)?;
            self.bytes.get(from..to)
        });
        part.map(<[u8]>::to_vec).ok_or_else(|| {
            let whole = self.bytes.len();
            no(format!("{length} bytes at {at} of a file of {whole}"))
        })
    }

    fn plate(&mut self, ink: u32, samples: Vec<u8>) -> Result<(), wire::Failure> {
        self.goes_on()?;
        let place = usize::try_from(ink)
            .ok()
            .and_then(|ink| self.inks.iter().position(|own| *own == ink));
        let wrong = match place.and_then(|place| self.plates.get_mut(place)) {
            None => format!("a plate of the ink {ink}, which the page has not"),
            Some(Some(_)) => format!("a second plate of the ink {ink}"),
            Some(None) if samples.len() != self.samples => {
                format!("a plate of {} samples of {}", samples.len(), self.samples)
            }
            Some(held) => {
                *held = Some(samples);
                return Ok(());
            }
        };
        self.broken = Some(wrong);
        Err(self.ended())
    }
}

/// The pages and inks a reader described, under the limits, or what is over them.
fn described(response: wire::Response) -> Result<(Vec<FormatPage>, Vec<FormatInk>), String> {
    let wire::Response::Described(wire::Described::Pages(sheets)) = response else {
        return Err("an answer out of place to `describe`".to_string());
    };
    let wire::Sheets { pages, inks } = sheets;
    if !(1..=PAGES_MAX).contains(&pages.len()) {
        return Err(format!("{} pages, not 1 to {PAGES_MAX}", pages.len()));
    }
    if !(1..=INKS_MAX).contains(&inks.len()) {
        return Err(format!("{} inks, not 1 to {INKS_MAX}", inks.len()));
    }
    for (index, ink) in inks.iter().enumerate() {
        // `All` and `None` are no colorants of their own (ISO 32000-2:2020, 8.6.6.4).
        if !is_name(&ink.name) || matches!(ink.name.as_str(), "All" | "None") {
            return Err(format!("the ink {index} has no name an ink may have"));
        }
        if inks.iter().take(index).any(|other| other.name == ink.name) {
            return Err(format!("two inks named “{}”", ink.name));
        }
    }
    let pages = (pages.into_iter().enumerate())
        .map(|(index, sheet)| {
            page_of(sheet, inks.len()).map_err(|e| format!("page {}: {e}", index + 1))
        })
        .collect::<Result<_, _>>()?;
    let inks = (inks.into_iter())
        .map(|ink| FormatInk {
            name: ink.name,
            cmyk: ink.cmyk,
        })
        .collect();
    Ok((pages, inks))
}

/// A page described, of a file of `inks` inks.
fn page_of(sheet: wire::Sheet, inks: usize) -> Result<FormatPage, String> {
    if !(sheet.name.as_deref()).is_none_or(is_name) {
        return Err("a name that is none".to_string());
    }
    let side = |side: &f64| side.is_finite() && (SIDE_MIN..=SIDE_MAX).contains(side);
    if !sheet.size.iter().all(side) {
        return Err(format!("its size is {:?} pt", sheet.size));
    }
    let whole = |rect: &[f64; 4]| {
        let [left, top, right, bottom] = rect;
        let near = |v: &f64| v.is_finite() && v.abs() <= SIDE_MAX;
        rect.iter().all(near) && left <= right && top <= bottom
    };
    if let Some(rect) = [&sheet.bleed, &sheet.trim]
        .into_iter()
        .flatten()
        .find(|rect| !whole(rect))
    {
        return Err(format!("a box of {rect:?} pt"));
    }
    let mut places = Vec::with_capacity(sheet.inks.len().min(inks));
    for ink in sheet.inks {
        let place = usize::try_from(ink).unwrap_or(usize::MAX);
        if place >= inks || places.contains(&place) {
            return Err(format!("the ink {ink} twice, or no ink of the file"));
        }
        places.push(place);
    }
    Ok(FormatPage {
        name: sheet.name,
        size: sheet.size,
        bleed: sheet.bleed,
        trim: sheet.trim,
        inks: places,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn format(id: &str, extensions: &[&str], starts: &[(u32, &[u8])]) -> wire::FormatDecl {
        wire::FormatDecl {
            id: id.to_string(),
            name: id.to_string(),
            extensions: extensions.iter().map(|e| (*e).to_string()).collect(),
            starts: (starts.iter())
                .map(|(at, bytes)| wire::Start {
                    at: *at,
                    bytes: bytes.to_vec(),
                })
                .collect(),
            gives: wire::Gives::Pages,
        }
    }

    /// the file each row's format is, over two formats, one told by its
    /// leading bytes at an offset, one by its extension alone.
    #[test]
    fn a_file_is_the_first_format_that_claims_it() {
        let bytes = format("a.bytes", &["sheet"], &[(0, b"SHEET"), (2, b"II")]);
        let named = format("a.named", &["sheet", "raw"], &[]);
        let later = format("a.later", &["raw"], &[(0, b"SHE")]);
        let all = [&named, &bytes, &later];
        type Row<'a> = (
            &'a str,
            &'a str,
            &'a [u8],
            &'a [&'a wire::FormatDecl],
            Option<usize>,
        );
        let feed = b"\n%PDF-1.7";
        let far = |at: usize| [vec![b' '; at], b"%PDF-1.7".to_vec()].concat();
        let (last, past) = (far(1023), far(1024));
        let rows: [Row<'_>; 13] = [
            ("no format registered", "a.sheet", b"SHEET 1", &[], None),
            ("a PDF named as a sheet", "a.sheet", b"%PDF-1.7", &all, None),
            ("its header after a feed", "a.sheet", feed, &all, None),
            ("so named as a PDF", "a.pdf", feed, &all, None),
            ("a header at 1023", "a.sheet", &last, &all, None),
            ("bytes past the window", "a.sheet", &past, &all, Some(0)),
            ("a sheet named as a PDF", "a.pdf", b"SHEET 1", &all, Some(1)),
            ("bytes at an offset", "a", b"xxII", &all, Some(1)),
            (
                "the first of two by bytes",
                "a",
                b"SHEET",
                &[&later, &bytes],
                Some(0),
            ),
            ("the name alone", "b.RAW", b"none", &all, Some(0)),
            (
                "the name of one told by bytes",
                "a.sheet",
                b"none",
                &[&bytes],
                None,
            ),
            ("no match", "a.txt", b"none", &all, None),
            ("no extension", "raw", b"none", &all, None),
        ];
        for (what, name, file, formats, expected) in rows {
            assert_eq!(
                claims(formats.iter().copied(), name, file),
                expected,
                "{what}"
            );
        }
    }

    /// of the files longer than a PDF may be, one a format
    /// claims by its head goes on, any other is refused; a head is read of those alone, at most
    /// 1 MiB.
    #[test]
    fn a_long_file_of_a_format_goes_on() {
        let longest = ifpdf_view_document::LONGEST_PDF as u64;
        let mut sheet = format("a.sheet", &[], &[(0, b"SHEET")]);
        let refused = |formats: &[&wire::FormatDecl], length, head: &[u8]| {
            Format::length_refused(formats.iter().copied(), "a.sheet", length, head).is_some()
        };
        assert!(!refused(&[&sheet], longest + 1, b"SHEET 1"));
        assert!(refused(&[&sheet], longest + 1, b"%PDF-1.7"));
        assert!(refused(&[], longest + 1, b"SHEET 1"));
        assert!(!refused(&[], longest, b"%PDF-1.7"));

        assert_eq!(Format::head_length([&sheet].into_iter(), longest), 0);
        assert_eq!(Format::head_length([].into_iter(), longest + 1), 0);
        assert_eq!(Format::head_length([&sheet].into_iter(), longest + 1), 1028);
        sheet.starts[0].at = u32::MAX;
        assert_eq!(
            Format::head_length([&sheet].into_iter(), longest + 1),
            1 << 20
        );
    }
}
