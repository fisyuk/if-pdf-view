//! The interface of View's extensions: what an extension
//! declares, what View asks it, what it may ask View, and the data both exchange.
//!
//! A built-in extension passes these values as Rust values; an outside one, run in a sandbox,
//! exchanges the same values as JSON through the functions of `src/extension.wit`,
//! the bytes of a file and of its plates as
//! they are, so this crate is the one definition of the data. View converts them to its own types at one
//! border, so a change inside View never changes the interface.
//!
//! Rules: this crate depends on `serde` and `serde_json` alone,
//! on no crate of View, no engine crate and no toolkit; it builds for `wasm32-unknown-unknown`.
//! Its types are owned; every struct refuses unknown fields; every request and every query is a
//! variant of one enum, so a new one is an addition.
//!
//! A *window* here is a document's, told by its number: several may stand as tabs in one window of
//! the system ([`Query::Tabs`]), one of them shown, and a document keeps its number as it moves.
//!
//! # A page shown at an angle
//!
//! (0.55) The person can look at a page turned by any angle; the file is not changed by it.
//! [`Shows::tilt`] says so, with the angle and the sides of the upright page. What is shown then is
//! the box about the turned page, whose corners are no page.
//!
//! - **Who only maps places onto the screen**, by [`Shows::device`], [`Shows::shown`] and
//!   [`Shows::surface`], has nothing to do: these are the maps of the turned page.
//! - **Who tests, holds or cuts a point by [`Shows::stage`], sets a mapped one against what is told of
//!   the upright page, or reads a size off mapped corners, does it in the frame of the upright page**:
//!   [`Shows::sheet`] is the page there and [`Shows::page_device`] the map into it;
//!   [`Shows::upright`] takes a shown point in, [`Shows::tilted`] takes one out. Of an upright page all
//!   four give what `stage`, `device` and the point itself are, to the last bit.
//! - A change of the angle is told by [`Request::Frame`].
//! - **A page of an extension's own format** is turned by its reader, where the format says that it can
//!   ([`FormatDecl::turns`], [`Request::Draw`]).
//!
//! So "as shown" has two meanings. It is **the turned page** for [`Shows`], and for what is asked or
//! answered under the pointer: [`Query::Snap`], [`Query::Edge`], [`Query::Letter`], a [`LinkPair`]. It
//! is **the upright page**, after its `/Rotate`, for what is read from the file: the boxes of a page
//! ([`Query::Boxes`]), the frame of a finder at home ([`Held::home`], [`Request::Plan`]), the map of a
//! raster, and all that is read by them. An area read from the file has the numbers it has upright.
//!
//! # What a thing is, not where it stands
//!
//! An extension says what a thing is; where it stands and how it looks is View's, and a new look asks
//! nothing of the extension. The older names say a side, a width in pixels, an order number or
//! paleness. They go on working and mean what they meant; each leads to the one that says the
//! meaning: the roles of a panel in [`PanelPlace`], the functions `new` of the structures, [`MenuPlace::mine`], the places of
//! [`ToolbarPlace`] with [`Importance`], [`Popup::short`] and [`Popup::long`], the constants of
//! [`SettingsPlace`], and for the kinds of [`Content`] the module [`kinds`]. Old and new may stand
//! side by side in one file.
//!
//! - A name that stands goes on standing and means what it meant.
//! - [`Declaration`], [`CommandDecl`], [`ToolDecl`] and the structures of [`kinds`] and [`canvas`] may
//!   get fields: write them with `..`. No other structure gets one while somebody writes it in full, and no kind of
//!   [`Content`] does; a new property comes as a new kind or a new structure.
//! - An enum that is `#[non_exhaustive]` may get values, and [`Content`] new kinds: end a `match` on
//!   one with `_`.
//! - A change that cannot be avoided is told beforehand, the old and the new name stand together for
//!   at least one release, and [`INTERFACE`] is raised. `CHANGES.md` beside this crate's `Cargo.toml`
//!   says for each number what was, what is and what to write instead.
//!
//! # The files of a format
//!
//! An extension that declares a file format ([`FormatDecl`]) says by [`Gives`] what View does with
//! its files. There are three ways:
//!
//! - [`Gives::Pages`]: the extension draws the pages itself ([`Request::Describe`],
//!   [`Request::Draw`]).
//! - [`Gives::Command`]: no document; the file's path goes to a command. A native extension's alone.
//! - [`Gives::Pdf`]: the extension makes a PDF of the file and gives View its bytes
//!   ([`Request::Make`], [`Reach::give`]). View opens them as it opens any PDF, so every tool, color
//!   view and check works on it with nothing more from the extension. The document keeps the name,
//!   the path and the place in Recent Files of the file the person opened, the *source*. A native
//!   extension's alone.
//!
//! ## Which files come
//!
//! A file with no PDF header comes by its leading bytes ([`FormatDecl::starts`]), else, to a format
//! that declares none, by the extension of its name. One with a PDF's header (`%PDF-` in the first
//! 1024 bytes) comes only to a format that says `from_pdf`, by the extension of its name in any letter
//! case, and with the question [`Request::TakesPdf`] first; the leading bytes play no part in it. Where
//! two formats name the extension, the first registered whose extension is switched on is asked, and it
//! alone. The extension `pdf` cannot be declared.
//!
//! Of several formats that open a file with no PDF header, one whose extension is switched off or
//! stopped is passed over; where no other claims the file, it is refused with the reason.
//!
//! **One extension of a name with two uses.** A format that gives to a command ([`Gives::Command`])
//! and one that opens may name the same extension, in one guest or in two; two that give to a
//! command may not, and the second is refused at registration. The name alone decides then, before a
//! byte is read, a file with a PDF's header too, and a format that opens counts by its extensions
//! even where it declares leading bytes:
//!
//! | The file comes | Both on | Every one that opens off | The command's off | Both off |
//! |---|---|---|---|---|
//! | onto a document: dropped on a window that shows or opens one | the command | the command | opens | refused, the command's off |
//! | by itself: File > Open, the command line, the system, a drop on an empty window | opens | the command | opens | refused, the one that opens off |
//!
//! Off is switched off by the person or unavailable in the program; the command's side is on where
//! the extension of the format and that of the command both are. One stopped after a fault counts as
//! on, and the file is refused there with the reason. A file with a PDF's header that comes by itself
//! and has no format to ask is not refused: it opens as the PDF it is.
//!
//! **Files that come together.** Of the files brought together to a document, dropped or picked in one
//! act, a command gets the first alone, as a string, and the others are left out and named. A format
//! with `several` ([`Gives::Command`]) asks for all: its command runs once with an array of them, for one
//! file too, in the order the system gave them. The files of two formats go together where both give them
//! to the same command and both say `several`; those of another command are left out. A name that is not
//! Unicode among them refuses them all. Files that come later are another run: nothing is kept for it.
//!
//! ## What a call may do
//!
//! | | `TakesPdf` | `Make` | `Describe` | `Draw` |
//! |---|---|---|---|---|
//! | [`Reach::read`] of the file 0, at most 16 MiB a call | yes | yes | yes | yes |
//! | [`Query::Settings`], as they stood when the opening began, `null` where none are saved | yes | yes | no | no |
//! | what the person answered about this document ([`Request::Make`]'s and [`Request::Describe`]'s `answer`) | no | yes | yes | no |
//! | [`Query::Canceled`] | yes | yes | yes | yes |
//! | [`Reach::stopped`] | yes | yes | no | no |
//! | [`Reach::give`] | no | yes | no | no |
//! | [`Reach::plate`] | no | no | no | yes |
//! | (0.48) [`Query::FileNamed`]: one file beside the opened one, by its exact name | no | yes | no | no |
//! | (0.48) [`Query::FilesBeside`], [`Query::FileOf`]: the files of the format beside the opened one | no | no | yes | of what `Describe` asked |
//! | (0.48) [`Reach::read`] of a file beside the opened one, by its number | no | yes | yes | of what `Describe` looked at |
//! | any other query | no | no | no | no |
//!
//! Each call gets an instance of its own from the extension's maker, dropped as the call returns, on
//! a thread apart from those that draw, with a stack of 8 MiB. A panic breaks the file alone, but an
//! overflow of the stack or an abort ends the whole program with every open document: a reader that
//! recurses bounds its depth.
//!
//! `TakesPdf` has 2 seconds. No answer by then, a failure, a panic or an answer of another kind all mean
//! "open it as the PDF it is"; after a silence the format is not asked again until the late call
//! returns. `Make` has no time limit; two makings run at once and the next waits.
//!
//! The person's Stop, the window closed, another file opened in it, the extension switched off and
//! the program's end set the stop. An extension that computes looks at [`Stopped`] often enough, from
//! any of its threads, and returns: once the stop is set every call of [`Reach`] fails with [`ENDED`]
//! and whatever is returned is dropped. It is also set as the call returns or panics, so a thread of
//! the extension that still computes then sees it and ends.
//!
//! ## The files beside the opened one
//!
//! (0.48) The names come first, lengths and times by request: [`Query::FilesBeside`] lists at most 1,024
//! files of the folder that have the format's endings, those nearest to the opened one by name, and the
//! files the person added ([`Effect::AddFile`]). [`Query::FileOf`] tells the length and the time of one,
//! before a byte of it is read; at most 128 files are looked at for one open document. A maker of a PDF
//! has neither: it asks for a file whose exact name it knows ([`Query::FileNamed`]), at most 16 names a
//! call, and reads at most 4 GiB of such files. A question over a bound, or one the call may not ask, is
//! a failure of that question alone.
//!
//! - **Every link is refused,** one that stays in the folder too; no folder but that of the opened file
//!   is looked into, no path is told. The disk decides whether another case of a letter finds the file.
//! - **A question of the system or a dead server** may hold a call for long: there is no time limit, and
//!   the person's Stop ends it.
//! - **All instances describe one document.** What the first `Describe` of an opening asked is written
//!   down, and every later one is answered by it, without the disk. So a reader asks the same in every
//!   `Describe`: what the first did not ask is refused.
//! - **The pictures are kept** by what was described (pages and inks, not [`Sheets::about`]), by the
//!   answer, and by the name, length and time of each file looked at. What the list alone tells and the
//!   picture shows must stand in the pages and inks.
//! - View reads every piece anew from the disk, by a handle let go at once, and keeps none: who reads a
//!   file whole takes 16 MiB a call, and its memory is the reader's.
//!
//! ## The PDF
//!
//! - Its bytes come one after another, their number unknown until the end; nothing given can be
//!   changed. [`Response::Made`] says that the PDF is whole.
//! - At most 2 GiB, View's bound for any PDF: the first byte over it ends the call.
//! - It must be a PDF View opens: not encrypted, and with a correct cross-reference. View repairs
//!   nothing.
//! - Made twice from the same file, settings and answer it should be the same bytes (no date, no
//!   random `/ID`): View keeps drawn pages by the SHA-256 of the made PDF.
//! - View makes it again at every opening and keeps no made PDF on disk.
//!
//! ## A page of lines
//!
//! Where [`Gives::Pdf`] says `lines`, View draws the lines of the pages itself, thin and smooth on the
//! pixels of the display. The page tells it of everything else by marked content (ISO 32000-2, 14.6)
//! with the tag [`LINES_TAG`], a *level*, and there of its lines what their paths do not say:
//!
//! ```text
//! 0 0 0 0 k 0 0 96 96 re f                                        the ground
//!
//! /IFPDFLine /Dashed BDC [12 8] 0 d                               /Dashed << /Dash [12 8] >>
//!
//!
//! ```
//!
//! 1. **Which pages.** Each page is judged by itself. A page with no such level is of lines alone: of
//!    anything else on it nothing is shown. On a page with one, every stroke and every fill but the
//!    ground stands in such a level, those of hidden layers too, and it is the innermost level round
//!    the object: the `/OC` of a layer goes outside it. The content of a form XObject and the
//!    appearance of an annotation that is no comment count as the page's; a level round the `Do` of a
//!    form holds for what the form paints in no level of its own. Two things that paint nothing are passed over, invisible
//!    text and a `Separation` `None`, and no others: a `DeviceN` of `None` alone and what a clip leaves
//!    nothing of are judged as what paints.
//! 2. **The ground** is the first object of the page, a path filled and not stroked, in no such level
//!    and in no layer, shown or hidden: one rectangle (`re`), its sides along the page's, that covers
//!    the whole crop box. Its ink is taken for the whole page. It stands in the page's own content,
//!    before the `Do` of any form; inside a form it is an object as every other. A page without one
//!    lies on the bare paper, and then its first object stands in a level as every other.
//! 3. **The list** of a level is a property list (ISO 32000-2, 14.6.2): named in `/Properties`, itself
//!    direct or a reference, or written in the content; its values are direct. `BMC` or an empty list
//!    is a solid line, a letter or an arrowhead in its own paint. Name a list that many objects use in
//!    `/Properties`: one written in the content is for few, for a page holds a bounded number of those.
//! 4. **The keys**, and no others:
//!    - [`LINES_COLOR`]: `[gray]` or `[r g b]`, each 0 to 1, shown in place of the object's paint.
//!      Without it the object is painted in inks of its own, at any tint: `Separation` or `DeviceN` (not
//!      `All`), `DeviceGray`, `DeviceCMYK`, or `Indexed` over one of these with its table a string. A
//!      color that has to be converted (RGB, Lab, ICC-based) needs the key; the ground, which cannot
//!      have one, is never in such a color.
//!    - [`LINES_DASH`]: an even number of lengths in points of the page, a dash and a gap in turn, none
//!      negative, their sum over 0; a dash of 0 is a dot. View lays them so that a line begins and ends
//!      with a dash, and leaves out gaps too short for the display.
//!    - [`LINES_CORNERS`]: a boolean; `true`: the pattern begins anew at each corner.
//! 5. **Not read:** the line width, the dashes of `d`, opacity, overprint. A pixel has the inks of one
//!    thing: the last painted there.
//!
//!
//!
//! 6. **Not on such a page:** an image, an image mask, a shading, a pattern, with [`LINES_COLOR`] or
//!    without.
//! 7. **A page that breaks one of 1 to 6** is shown as the PDF it is, but without edge smoothing, which
//!    a document of lines does not have. The person is told nothing; the log names the page, the
//!    object by its place in the painting, from 0, and the reason.
//! 8. **Size.** A page of 2,000,000 short lines is drawn. One path holds at most 1,048,576 operators
//!    (`m`, `l`, `c`, `h`): over it the page is refused whole, as in any PDF, and nothing is shown. So
//!    cut a long run of lines into paths of about 1,000 lines, which are also read fastest.
//!
//!
//! ## What goes wrong
//!
//! | What happens | What the person sees |
//! |---|---|
//! | A failure whose key is a code of the extension's own (an `error-<code>` message of its tables) | that message |
//! | Any other failure: a refusal of [`Reach`] passed on with `?`, a code of View's, an own code with an argument name the tables do not hold | the file cannot be read as the format, with the failure's argument `reason` |
//! | A panic, an answer of another kind, a part over 16 MiB, a remark with an argument name the tables do not hold, the extension switched off and on again during the call | the same, with View's reason |
//! | A number of a [`Remark`]'s place that is not finite, from an outside extension: JSON has none (RFC 8259, section 6) | the same, with View's reason |
//! | An `about` of [`Response::Made`] over [`ABOUT_MAX`], one of [`Sheets::about`] over [`SHEETS_ABOUT_MAX`] | the same, with View's reason |
//! | (0.48) A file beside the opened one is gone, changed or refused ([`GONE`], [`CHANGED`], [`REFUSED`]) as the first `Describe` or `Make` reads it | nothing: the call goes on, and the reader tells of it as it likes |
//! | (0.48) The same in a later `Describe` or in `Draw`, or a later `Describe` with other pages or inks by the same answer | that drawing is refused with the words to reload the document; the reader is not broken |
//! | Over 2 GiB, nothing given, no PDF, cut off, encrypted | the PDF made of the file cannot be opened, with the reason |
//! | A place on a page the made PDF has not, or wholly outside that page's crop box | the document, and the remark without that place |
//! | A page that breaks a rule of "A page of lines" | the document, that page as the PDF it is, without View's own lines; the log says why |
//!
//! Any of these but the last two ends the opening of that file alone. What the person should know of a
//! PDF that was made goes back as the remarks of [`Response::Made`], each a [`Remark`] of a
//! [`Level`]. The document opens whatever they say: a file that must not open is a failure.
//!
//! | Level | Where the person sees it, as long as the document is open |
//! |---|---|
//! | [`Level::Note`] | the section Messages |
//! | [`Level::Warning`] | Messages, the status line, and a yellow triangle at the page |
//! | [`Level::Error`] | Messages, the status line, and a red triangle at the page |
//!
//! An error or a warning may name the places of the objects it is about ([`Remark::places`]). A click
//! on it in Messages brings the first place into the window and frames it, in red or in yellow: the
//! frame blinks three times and stays while Messages is open. A click on the open row stays at its
//! place; Previous and Next under the row go to the others, on whatever page they are, and round
//! from the last to the first; the row says "2 of 5". A row with no place runs nothing, unless its
//! remark asks ([`Remark::asks`]).
//!
//! The triangle stands on every page, at every zoom, with every panel closed, and nothing hides it;
//! a press on it opens Messages. Where something of the page is not drawn it is red too: it has the
//! color of the worst.
//!
//! Messages shows errors first, then warnings, then notes, each in the order given, at most
//! [`REMARKS_MAX`]: what goes over it goes from the notes first, then from the warnings, so an error
//! is never dropped for a note. Put the main thing first in a text: Messages is a narrow column, where a
//! text wraps and is never cut. Each run of characters in an argument or a [`Text::Plain`] that disturb a
//! text ([`disturbs`]) becomes one space.
//!
//! ## A question about a file
//!
//! A file may leave out what its reader has to know. The making goes on by a guess, and gives an
//! `about` with [`Response::Made`]: JSON of the extension's own, kept with the open document and
//! given back as it is. View then opens a small window beside the document's, once for an opening,
//! and asks [`Request::Question`] what it shows: rows to choose from and, where there is one, a
//! number, each row with what comes of it. The person's choice so far is the [`Draft`], which View
//! keeps: the extension holds nothing and gives the whole question for the draft.
//!
//! OK runs a command of the extension's own. The command learns by [`Query::About`] what the window's
//! document asks and gives [`Effect::RemakeFile`] with the answer, so a program answers by the same
//! command. The document of that window alone is made anew, the answer in [`Request::Make`].
//!
//! The answer lives with the open document, in memory alone: every later making of the document has
//! it, by other settings and of a new version of the file too, and an opening has none, of the same
//! file too. A remark that asks ([`Remark::asks`]) leads back to the question from Messages. `about`
//! and the answer are at most [`ABOUT_MAX`] each.
//!
//! ## An example
//!
//! A format whose file is a PDF behind eight bytes of its own:
//!
//! ```
//! use ifpdf_view_extension::{Failure, Reach, Request, Response};
//!
//! fn handle(reach: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
//!     let Request::Make { length, .. } = request else {
//!         return Err(Failure::new("extension.failed").arg("reason", "not asked for"));
//!     };
//!     let mut at = 8;
//!     while at < length {
//!         let part = (length - at).min(1 << 20) as u32;
//!         let bytes = reach.read(0, at, part)?;
//!         reach.give(&bytes)?;
//!         at += u64::from(part);
//!     }
//!     Ok(Response::Made { remarks: Vec::new(), about: None })
//! }
//! ```
//!
//! An extension that computes on several threads takes `let stop = reach.stopped();` once, gives each
//! thread a clone, and calls `read` and `give` from the thread it was called on.
//!
//! # A long list
//!
//! Every row given to View is a widget, and a move of the pointer costs more with each. A tree or a
//! list in a drawer that may have thousands of rows is [`Content::Rows`]: the extension says how many
//! rows there are and how high each is, and View asks for those in view as the person scrolls. What is
//! said of a drawer here holds for a panel at [`PanelPlace::Source`] and at [`PanelPlace::Work`] too.
//!
//! ## Who asks what and when
//!
//! At every refresh of the window, a move of the pointer among them, View asks the open drawer's
//! panel for its content ([`Request::Panel`]). Where the answer holds a list, View asks right after it
//! for the rows the list has places for ([`Request::Rows`]): those in view with one more on each side
//! and, where the row with the focus is out of view, that row with its two neighbors; at most two
//! requests a refresh. Of a list with keys ("Lasting keys") whose rows have moved it asks once more
//! where they are now ([`Request::RowsAt`]), then for the rows at their new places: at most two
//! requests more. The list tells its places once it is laid out, so the first answer with a new
//! list is followed by no request, and the refresh right after it by the first. A list shown before in
//! this window may first be asked for the places it had then. View keeps no row: what the extension
//! answers is what is shown, and nothing has to be told to be out of date.
//!
//! - **Answer at once**, from what is at hand, as for [`Request::Offered`]: the call holds the window.
//!   Compute elsewhere, and hold no lock that a job holds for long.
//! - **A row that is not at hand is late**: `None` in its place, or an answer shorter than asked.
//!   Its place stays empty, and every later refresh asks for it again. The extension notes what it
//!   lacks, has it computed in a job of its own and says when that ends that something has changed.
//! - **Wake View only for rows not noted yet**: a wake brings a refresh, and a refresh asks for the
//!   late rows again, so an extension that wakes it at each asking never lets it rest.
//! - **A row shown does not go back to `None`**: while new rows are computed after a command, go on
//!   giving the ones there are, with their `count`. Else they are blank for a moment, and the row
//!   with the focus loses it.
//!
//! ## What stops the extension
//!
//! | What | Where |
//! |---|---|
//! | a list out of a drawer | a side section, a panel's own window, a tab of the Settings window, a tool's options, a pop-up |
//! | a list too deep | a drawer's content that is neither the list, nor a [`Content::List`] with the list among its items, nor a [`Content::Pinned`] with it in its `body`: a head and a foot hold none |
//! | a second list | one panel |
//! | more rows than asked | [`Response::Rows`] |
//! | a row that is no [`Content::Row`], nor, in the place Structure, a [`Content::LayerRow`] | [`Response::Rows`] |
//! | more rows with keys than asked | [`Response::KeyedRows`] |
//! | a row with a key that is none of these | [`Response::KeyedRows`] |
//! | a [`Content::LayerRow`] | anywhere but in the rows of the place Structure |
//! | more indexes than keys, or another answer | [`Response::RowsAt`] |
//! | a list, the Navigator or the buttons of a place ([`Content::Places`]) | in a row |
//! | a picture ([`Content::Picture`]) | in a row that is not of a long list, and deeper in one that is, as in a [`Content::Line`] |
//! | a name of two lines ([`kinds::TwoLines`]) | anywhere but in a row, twice in one row, and in a long list with rows lower than 42 |
//! | controls side by side ([`kinds::Controls`]) | anywhere but in a panel, by themselves, in a group or in a row of a short list; with no control in them |
//!
//! A head and a foot that stay over and under a list are [`kinds::Pinned`]. It stops the extension anywhere
//! but as the whole answer for a panel at [`PanelPlace::Drawer`], [`PanelPlace::Source`] or
//! [`PanelPlace::Work`]: in the place Structure, whose list has a head and a foot already, in a section, a
//! panel's own window, the middle of a program's window, a [`Content::List`].
//!
//! The main button of a panel is [`kinds::MainButton`]. A second one in the same panel stops the extension,
//! and so does one that is no item of its own: in a row, in a tool's options, in the status line. In a
//! [`Content::Line`] it may stand beside a [`Content::Button`] and nothing else (0.56).
//!
//! A failure of [`Request::Rows`] stops nothing: its rows are late. Nor does one of
//! [`Request::RowsAt`]: that refresh is as of a list without keys.
//!
//! ## A row brought into view
//!
//! View holds the scroll, and [`ShowRow`] asks it for a row: found by a filter that is now off, or in
//! another order. View scrolls once for each `request`: one that differs from the last it obeyed for this
//! list, whatever `row` says. So each wish has a new `request`, and the same pair may stay in the
//! answers after it. A row whole in view moves nothing; any other comes to the middle, as near as the
//! ends of the list let it. With [`RowPlace::Top`] the row's top comes to the top of the view, also of one
//! whole in view, and what stands over the list in the drawer scrolls off; with too few rows under it the
//! list stands at its end. The focus stays where it is. A `show` left in the answer is obeyed again
//! when the drawer opens again, and one given with `count` 0 is spent.
//!
//! ## A tree
//!
//! A tree is the same list with the rows of its open nodes in it. [`Content::Row`]'s `tree` says a row's
//! level and whether it is open, and a [`Content::Fold`] first among its items draws the triangle and the
//! indent and runs the extension's command; the state after it gives another `count`. In a list without
//! keys a row put in or taken out above the view moves what is seen, for the scroll keeps its distance
//! from the top; in one with keys the row being read stays where it is on the screen.
//!
//! ## The list of Structure
//!
//! A panel in the place [`PanelPlace::Structure`] is asked while the drawer Objects is open on its view
//! Structure, and answers with a [`Content::List`]:
//!
//! - **With a list in it**, that list stands in place of View's. What is before it stands over the list
//!   and scrolls with it; what is after it is the foot, which stays under the list, in place of View's
//!   facts.
//! - **Without one**, View's own list and facts stand, and the items of the answer over the list. For
//!   200 ms after a page turn the place of the list is left empty, so that an extension that reads the
//!   page has its list shown first.
//!
//! The head of the drawer and the controls of the layers stay View's. View asks the rows in sight alone
//! and cannot tell whether a layer is left out, so the list has every layer of the file, each by a
//! [`Content::LayerRow`]: also one that is not on the page, is locked or lies outside the file's order.
//! In a document that keeps its layers in the side panel it has none. View's list stands, and the panel
//! is not asked, while the extension is off or its [`PanelContext`] does not hold, and on the tab
//! Differences; also where the request fails.
//!
//! ## Lasting keys
//!
//! A list whose rows come and go while the person reads it, as while a file is being read, gives each row
//! a key: it answers [`Request::Rows`] by [`Response::KeyedRows`] in place of [`Response::Rows`]. View
//! then knows its rows again at other indexes. The row being read keeps its place on the screen: the one
//! under the pointer, else the one with the focus, if it is whole in view, else the first whole in view.
//! None is while the scroll bar is dragged or the pointer is on another control of the drawer. Each row
//! keeps its focus, and no hover ends or begins. At the very top, with neither the pointer nor the focus
//! on a row, the list stays at its top, and rows added there come into view. A row that is gone gives
//! its place to the nearest one after it that View has, else to the nearest before it. [`ShowRow`] in
//! the same answer is stronger.
//!
//! - **A key is the row's** for as long as the list's `id` lives, and is never given to another row. A
//!   group's own row has one too, and a late row has its own.
//! - **Always or never**: a list gives keys with every answer or with none.
//! - **Within one document of one window**: keys are compared there alone, so the rows of each document
//!   may be numbered from 1.
//! - **New rows are taken up at [`Request::Panel`]**, not between it and [`Request::Rows`] or
//!   [`Request::RowsAt`]: the three tell of one list.
//! - **[`Request::RowsAt`] comes only when something moved**, with no more keys than the list has places,
//!   so a search through the list serves as well as a map.
//!
//! Rows added at the top, each with its number as its key:
//!
//! ```
//! use ifpdf_view_extension::{Content, Failure, KeyedRow, Reach, Request, Response, Text};
//!
//! /// The keys of the rows, from the top.
//! fn handle(keys: &[u64], request: Request) -> Result<Response, Failure> {
//!     let row = |key: u64| Content::Row {
//!         items: vec![Content::Label(Text::Plain(format!("Row {key}")))],
//!         selected: false,
//!         dimmed: false,
//!         tooltip: None,
//!         run: None,
//!         context: None,
//!         tree: None,
//!         hover: None,
//!     };
//!     match request {
//!         Request::Rows { from, to, .. } => {
//!             let asked = keys.get(from as usize..to as usize).unwrap_or_default();
//!             let rows = asked.iter().map(|&key| KeyedRow { key, row: Some(row(key)) });
//!             Ok(Response::KeyedRows(rows.collect()))
//!         }
//!         Request::RowsAt { keys: held, .. } => {
//!             let at = |key: &u64| keys.iter().position(|own| own == key).map(|at| at as u32);
//!             Ok(Response::RowsAt(held.iter().map(at).collect()))
//!         }
//!         _ => Ok(Response::Done),
//!     }
//! }
//! # let request = Request::RowsAt {
//! #     window: 1, panel: "a.list".into(), id: "all".into(), keys: vec![1, 7],
//! # };
//! # assert_eq!(handle(&[3, 2, 1], request), Ok(Response::RowsAt(vec![Some(2), None])));
//! ```
//!
//! ## An example of a list
//!
//! A hundred thousand rows told by their index:
//!
//! ```
//! use ifpdf_view_extension::{Content, Failure, Reach, Request, Response, Text};
//!
//! const COUNT: u32 = 100_000;
//!
//! fn row(index: u32) -> Content {
//!     Content::Row {
//!         items: vec![Content::Label(Text::Plain(format!("Row {}", index + 1)))],
//!         selected: false,
//!         dimmed: false,
//!         tooltip: None,
//!         run: None,
//!         context: None,
//!         tree: None,
//!         hover: None,
//!     }
//! }
//!
//! fn handle(_: &mut dyn Reach, request: Request) -> Result<Response, Failure> {
//!     match request {
//!         Request::Panel { .. } => Ok(Response::Content(Some(Content::Rows {
//!             id: "all".to_string(),
//!             count: COUNT,
//!             height: 24.0,
//!             show: None,
//!         }))),
//!         Request::Rows { from, to, .. } => {
//!             Ok(Response::Rows((from..to).map(|index| Some(row(index))).collect()))
//!         }
//!         _ => Ok(Response::Done),
//!     }
//! }
//! # struct Nothing;
//! # impl Reach for Nothing {
//! #     fn ask(&mut self, _: ifpdf_view_extension::Query)
//! #         -> Result<ifpdf_view_extension::Answer, Failure> { Err(Failure::new("none")) }
//! # }
//! # let request = Request::Rows {
//! #     window: 1, panel: "a.list".to_string(), id: "all".to_string(), from: 99_998, to: COUNT,
//! # };
//! # let Ok(Response::Rows(rows)) = handle(&mut Nothing, request) else { panic!("rows") };
//! # assert_eq!(rows, [Some(row(99_998)), Some(row(99_999))]);
//! ```

#![forbid(unsafe_code)]

use std::any::Any;
use std::collections::BTreeMap;
use std::ops::Range;
use std::sync::Arc;

use serde::{Deserialize, Serialize};
use serde_json::Value;

pub mod canvas;
pub mod kinds;

/// The interface's version, major and minor: every form of the interface has a number of its
/// own (`tests/form.rs`). Before 1.0 View takes a guest of exactly its own version. The WIT package
/// `ifpdf:view-extension@<major>.<minor>.0` says the same.
pub const INTERFACE: (u16, u16) = (0, 56);

/// The text of `extension.wit`, from which a guest's bindings are made: a crate taken by git has no
/// path to the file.
pub const WIT: &str = include_str!("extension.wit");

/// The interface's version as a manifest names it: `<major>.<minor>`.
pub fn interface_text() -> String {
    format!("{}.{}", INTERFACE.0, INTERFACE.1)
}

/// The WIT package's version of [`INTERFACE`]: `<major>.<minor>.0`.
pub fn package_version() -> String {
    format!("{}.{}.0", INTERFACE.0, INTERFACE.1)
}

/// The extension's side of the interface: it declares what it holds and answers View's requests.
/// One call at a time.
pub trait Guest: Send {
    /// What the extension holds; asked once, at registration.
    fn declare(&self) -> Declaration;
    /// One request of View; `reach` answers the extension's queries during this call only.
    fn handle(&mut self, reach: &mut dyn Reach, request: Request) -> Result<Response, Failure>;
}

/// (0.48) The codes [`Reach::read`] fails with for a file beside the opened one; the call goes on. It is
/// no longer there.
pub const GONE: &str = "beside.gone";
/// (0.48) It is not the version that was looked at: another length or another time.
pub const CHANGED: &str = "beside.changed";
/// (0.48) It is there and cannot be read; the argument `reason`.
pub const REFUSED: &str = "beside.refused";

/// What an extension may ask View during a call.
pub trait Reach {
    fn ask(&mut self, query: Query) -> Result<Answer, Failure>;

    /// `length` bytes at `at` of the file a format's reader reads ([`Request::Describe`],
    /// [`Request::Draw`], [`Request::TakesPdf`], [`Request::Make`]), at most 16 MiB: `file` is 0, the
    /// file opened, or (0.48) the number of one beside it ([`Query::FileOf`], [`Query::FileNamed`]), which
    /// fails with [`GONE`], [`CHANGED`] or [`REFUSED`] where it is not to be read. Past its end is a
    /// failure, as is any other call.
    fn read(&mut self, file: u32, at: u64, length: u32) -> Result<Vec<u8>, Failure> {
        let _ = (file, at, length);
        Err(Failure::new("extension.failed").arg("reason", "no file in this call"))
    }

    /// The samples of the ink `ink` (its place in [`Sheets::inks`]) over the region a
    /// [`Request::Draw`] asks, row by row: once for each ink of the page.
    fn plate(&mut self, ink: u32, samples: Vec<u8>) -> Result<(), Failure> {
        let _ = (ink, samples);
        Err(Failure::new("extension.failed").arg("reason", "no plate in this call"))
    }

    /// The next bytes of the PDF, in order, at most 16 MiB a call. Only in [`Request::Make`].
    fn give(&mut self, bytes: &[u8]) -> Result<(), Failure> {
        let _ = bytes;
        Err(Failure::new("extension.failed").arg("reason", "no PDF in this call"))
    }

    /// A look at the call's stop that any thread of the extension may keep and ask. Only in
    /// [`Request::TakesPdf`] and [`Request::Make`]: in any other call it is never set, and
    /// [`Query::Canceled`] tells.
    fn stopped(&self) -> Stopped {
        Stopped::never()
    }
}

/// A look at the stop of a call ([`Reach::stopped`]). Cheap to clone, `Send` and `Sync`.
#[derive(Clone)]
pub struct Stopped(Arc<dyn Fn() -> bool + Send + Sync>);

impl Stopped {
    /// Whether the call is to end. Once set it stays set. A look is a few atomic reads: threads do
    /// not wait in it for one another.
    pub fn is_set(&self) -> bool {
        (self.0)()
    }

    /// For a [`Reach`] of your own, in the extension's tests.
    pub fn new(look: Arc<dyn Fn() -> bool + Send + Sync>) -> Stopped {
        Stopped(look)
    }

    /// One that is never set.
    pub fn never() -> Stopped {
        Stopped(Arc::new(|| false))
    }
}

impl std::fmt::Debug for Stopped {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("Stopped").field(&self.is_set()).finish()
    }
}

/// An error of an extension or of a query: a text key and its arguments, shown as View shows a
/// command's error. An error of View's in an answer (a reading that failed) is one too, its key
/// the error's code: its words are the message `error-<code, '.' replaced by '-'>` with the
/// arguments. A guest's own code is any whose message its tables hold, dots and hyphens as it
/// spells them, one spelling for each message; an outside one's begins with `<id>.`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Failure {
    pub key: String,
    pub args: Vec<(String, String)>,
}

impl Failure {
    pub fn new(key: impl Into<String>) -> Failure {
        Failure {
            key: key.into(),
            args: Vec::new(),
        }
    }

    pub fn arg(mut self, name: impl Into<String>, value: impl std::fmt::Display) -> Failure {
        self.args.push((name.into(), value.to_string()));
        self
    }
}

impl std::fmt::Display for Failure {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.key)?;
        for (name, value) in &self.args {
            write!(f, " {name}={value}")?;
        }
        Ok(())
    }
}

/// Whether a character turns or breaks the text shown after it: a control character, the
/// separators of lines and of paragraphs (U+2028, U+2029), and the directional embeddings,
/// overrides and isolates with their ends (U+202A to U+202E, U+2066 to U+2069; Unicode, UAX #9,
/// section 2, <https://www.unicode.org/reports/tr9/>). View shows none of an extension's.
pub fn disturbs(c: char) -> bool {
    let of_text = matches!(c, '\u{2028}'..='\u{202e}' | '\u{2066}'..='\u{2069}');
    c.is_control() || of_text
}

/// The most characters of [`cut_reason`].
pub const REASON_MAX: usize = 255;

/// An extension's own words of why something failed, as View shows, keeps and logs them: their
/// first [`REASON_MAX`] characters, each run of those that disturb the text ([`disturbs`]) a space.
pub fn cut_reason(words: &str) -> String {
    let mut kept = String::new();
    let words = words.split(disturbs);
    for word in words.filter(|word| !word.is_empty()) {
        if !kept.is_empty() {
            kept.push(' ');
        }
        kept.extend(word.chars().take(REASON_MAX));
        if kept.chars().count() >= REASON_MAX {
            break;
        }
    }
    kept.chars().take(REASON_MAX).collect()
}

/// The key of a failure that stops the extension for the session,
/// its argument `reason` saying why: the loader's answer to a trap, spent fuel, memory
/// refused or an answer that does not parse. View stops a built-in extension that panics the same
/// way.
pub const STOPPED: &str = "extension.stopped";

/// The key of a failure with which [`Reach`] ends the call of a format's reader: the drawing or the
/// making of a PDF was canceled, or the reader went over a limit. An outside reader's call ends
/// there; a built-in one gives the failure back.
pub const ENDED: &str = "format.ended";

/// The tag of the marked content by which a page of lines tells View of its lines, letters and solids
/// (the crate's page, "A page of lines").
pub const LINES_TAG: &str = "IFPDFLine";
/// The key of a level's list with the color shown in place of the object's paint.
pub const LINES_COLOR: &str = "Color";
/// The key of a level's list with the dashes and gaps of its lines, points.
pub const LINES_DASH: &str = "Dash";
/// The key of a level's list by which the dashes begin anew at each corner.
pub const LINES_CORNERS: &str = "Corners";

/// Who an extension is, in its declaration: its name and what it does are text keys of its own
/// Fluent tables (a built-in one's of View's).
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct About {
    pub id: String,
    pub version: String,
    pub author: String,
    pub name: String,
    pub about: String,
}

/// Everything an extension holds.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Declaration {
    pub about: About,
    pub commands: Vec<CommandDecl>,
    pub tools: Vec<ToolDecl>,
    /// Its Fluent tables by language; a built-in extension declares none (View's own hold its
    /// texts), a module's holds the messages View's have not.
    pub texts: Vec<TextTable>,
    /// Its quality control tools, each asked by [`Request::CheckSettings`] and the requests
    /// after it.
    #[serde(default)]
    pub checks: Vec<CheckDecl>,
    /// The fields of the composite it may fill ([`Request::Treatment`]); a field `Repeat` another
    /// extension declared first is refused at registration, and `Outlines` without a mode of the
    /// window ([`Declaration::modes`]).
    #[serde(default)]
    pub treats: Vec<Field>,
    /// It shows marks whatever the tool in hand ([`Request::Marks`]).
    #[serde(default)]
    pub marks: bool,
    /// Its finders: each reads a frame or a page piece by piece ([`Request::Plan`]).
    #[serde(default)]
    pub finders: Vec<FinderDecl>,
    /// Its panels ([`Request::Panel`]).
    #[serde(default)]
    pub panels: Vec<PanelDecl>,
    /// Its commands whose entry in a window's menu carries a check, each asked by
    /// [`Request::Checked`]; a command it does not declare is refused at registration.
    #[serde(default)]
    pub checked: Vec<String>,
    /// Its switches, each standing in the Quality Control section beside any quality control
    /// tool, with its palette entry and rows ([`Request::Switch`]) and its part of the status line
    /// ([`Request::SwitchStatus`]); an id outside the form or taken is refused at registration.
    #[serde(default)]
    pub switches: Vec<SwitchDecl>,
    /// The file formats it reads ([`Request::Describe`], [`Request::Draw`]); an id outside the
    /// form or taken, or a format that neither names an extension nor a leading byte, is refused at
    /// registration.
    #[serde(default)]
    pub formats: Vec<FormatDecl>,
    /// Where its tools, checks and panels stand among those registered before it; refused of an
    /// outside extension, which stands after View's.
    #[serde(default)]
    pub places: Vec<Place>,
    /// It gives the Size Gauge a table of sizes ([`Request::Sizes`]); refused of an outside
    /// extension.
    #[serde(default)]
    pub sizes: bool,
    /// It lets an opacity be set, an ink's own and the one a printing method brings: the fields for
    /// the numbers stand in the ink's window ([`Request::InkOpacity`]) and in the list of printing
    /// methods in Settings ([`Request::MethodOpacity`]), and its commands may set them
    /// ([`Effect::Opacity`], [`Effect::MethodOpacity`]). While it is on, methods may be added to that
    /// list and their kinds chosen. Refused of an outside extension, and of the second one that
    /// declares it.
    #[serde(default)]
    pub opacity: bool,
    /// Its pages of settings in the Settings window ([`Request::SettingsTab`]), each where it asks to
    /// stand ([`SettingsTabDecl::place`]). An id outside the form or taken is refused at
    /// registration, as is any of an outside extension and a second one at [`SettingsPlace::Color`].
    #[serde(default)]
    pub settings_tabs: Vec<SettingsTabDecl>,
    /// The modes of the window it brings, each showing the page by its part of the field
    /// [`Field::Outlines`], which it then declares too ([`Declaration::treats`]).
    #[serde(default)]
    pub modes: Vec<ModeDecl>,
    /// It has buttons for the comment chosen in Comments ([`Request::CommentButtons`], 0.42); refused of
    /// an outside extension.
    #[serde(default)]
    pub comment_buttons: bool,
    /// Its arrangements of the panels (0.44), each shown in a tab while the extension's attendant says
    /// so; refused of an outside extension, which has none. An id outside the form or taken is refused
    /// at registration.
    #[serde(default)]
    pub arrangements: Vec<ArrangementDecl>,
}

/// An arrangement of the panels, apart from the usual one (0.44): the side panel, the open drawer, the
/// widths, and each section's place, closed, folded or in full mode. A person's changes in one leave
/// the others as they are.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ArrangementDecl {
    /// In the form of a command's id. A person's changes are stored by it: once out, it stays.
    pub id: String,
    /// The drawers and sections not shown until the person shows them. What is not named is shown; an
    /// id with no panel behind it is passed by.
    #[serde(default)]
    pub hidden: Vec<String>,
}

/// The comment chosen in Comments (0.42).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ChosenComment {
    /// From 1.
    pub page: usize,
    /// `/NM`, where it has one.
    pub name: Option<String>,
    /// The object's number and generation in the PDF as it is open; a save may change them. None: it
    /// is written straight into the page's list, or lies in a file beside the PDF.
    #[serde(default)]
    pub object: Option<[u32; 2]>,
    /// The file beside the PDF it lies in; none: it is in the PDF.
    #[serde(default)]
    pub beside: Option<CommentFile>,
}

/// Where a comment of a file beside the PDF lies (0.42).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommentFile {
    /// None: the path is not Unicode.
    pub path: Option<String>,
    /// Its place among the annotations of that file, from 1, all of them counted: the elements in
    /// `annots` of an XFDF file, the items of `/Annots` of an FDF file.
    pub place: usize,
}

/// A mode of the window beside Preview: how it shows its page while the mode is on, one mode a
/// window. View makes its command of it, of the same id: it takes `{ "on": true / false }`, `true`
/// putting the mode on and `false` leaving it for Preview, and switches it with neither; its item
/// in the View menu and its button on the toolbar stand beside the other modes'. Its title is the
/// message `command-<id, '.' replaced by '-'>`, as a command's.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModeDecl {
    pub id: String,
    pub chord: Option<Chord>,
    pub icon: Icon,
}

/// A page of an extension's settings in the Settings window: its id, of the form of a command's,
/// which `app.settings` takes to show it; its title, a message of the extension's own tables, a
/// short one. The title names the page's button where the extension has more than one in its row of
/// the Extensions tab, and its tab where it has one of its own; one at [`SettingsPlace::Color`] has
/// its title on that button alone.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingsTabDecl {
    pub id: String,
    pub title: String,
    /// (0.36) Where it stands; a page behind the extension's row where it is left out.
    #[serde(default)]
    pub place: SettingsPlace,
}

impl SettingsTabDecl {
    /// At [`SettingsPlace::OF_EXTENSION`].
    pub fn new(id: impl Into<String>, title: impl Into<String>) -> SettingsTabDecl {
        SettingsTabDecl {
            id: id.into(),
            title: title.into(),
            place: SettingsPlace::OF_EXTENSION,
        }
    }
}

/// (0.36) Where a page of an extension's settings stands in the Settings window.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SettingsPlace {
    /// A page of its own, opened by a button in the extension's row of the Extensions tab. By its
    /// meaning: [`SettingsPlace::OF_EXTENSION`].
    #[default]
    Page,
    /// A tab in the window's row of tabs, behind View's own and those of the extensions registered
    /// before it: for settings of the whole program, not of one tool. By its meaning:
    /// [`SettingsPlace::OF_PROGRAM`].
    Tab,
    /// Rows on View's Color tab, under View's own and those of the extensions registered before it,
    /// in the same list: for settings of how colors are shown. An extension has at most one page
    /// here. By its meaning: [`SettingsPlace::OF_COLORS`].
    ///
    /// The answer to [`Request::SettingsTab`] is a [`Content::List`] of [`Content::Setting`] alone,
    /// of any number; anything else in it stops the extension. The rows come and go as a whole:
    /// none, or an empty list, and nothing of the extension is on the tab, neither a title nor a
    /// gap. When to answer none is the extension's own decision. A [`Content::Entry`] in them
    /// takes no focus by itself: its `focus` is not looked at.
    ///
    /// A failure shows no row and no word here, and neither does an extension that is off or stopped:
    /// the words of a failure go to the log. What the user must know is a row the extension answers, a
    /// `Setting` with a [`Content::Label`].
    ///
    /// The extension's row of the Extensions tab has a button that opens the Color tab, by the
    /// declaration alone: it stands also while the extension answers none.
    Color,
}

impl SettingsPlace {
    /// Settings of the extension alone.
    pub const OF_EXTENSION: SettingsPlace = SettingsPlace::Page;
    /// Settings of the whole program.
    pub const OF_PROGRAM: SettingsPlace = SettingsPlace::Tab;
    /// Settings of how colors are shown.
    pub const OF_COLORS: SettingsPlace = SettingsPlace::Color;
}

/// The sizes an extension gives the Size Gauge: the tabs of its list, `chosen` the one shown.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeTable {
    pub tabs: Vec<SizeTab>,
    pub chosen: usize,
}

/// A tab of the list: its id and name, what a click on it runs, its rows in their order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SizeTab {
    pub id: String,
    pub name: Text,
    pub choose: Invocation,
    pub rows: Vec<GivenSize>,
}

/// A size given: its id, one among all given; its name; the size; what the estimate of a type
/// size reads of it; what is measured; and what stands of it on the plate under the bar.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GivenSize {
    pub id: String,
    pub name: Text,
    pub size: SizeValue,
    pub estimate: Estimate,
    pub measured: Text,
    pub about: Vec<Content>,
}

/// A size given: millimeters, or sixteenths of an inch kept exactly.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SizeValue {
    Mm(f64),
    Sixteenths(u32),
}

/// What the estimate of a type size reads of a given size: a small x's height alone, a capital's and
/// a small x's, or nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Estimate {
    SmallX,
    Both,
    None,
}

/// Where the extension's own `id` at `point` stands: right behind `after` of the same point, and
/// behind what stands there by the same `after`; a check, behind one of its own group. An id
/// View's own order holds stands by that order; with an `after` nobody registered before it,
/// `id` stands at the end. An `id` the extension does not declare at that point, or placed twice
/// there, is refused at registration.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Place {
    pub point: PlacePoint,
    pub id: String,
    pub after: String,
}

impl Place {
    /// A tool, a check or a panel right behind another.
    pub fn behind(point: PlacePoint, id: impl Into<String>, after: impl Into<String>) -> Place {
        Place {
            point,
            id: id.into(),
            after: after.into(),
        }
    }
}

/// What a [`Place`] is of: a tool and its quality control tool may share an id and stand by
/// different ones.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PlacePoint {
    Tool,
    Check,
    Panel,
}

/// A Fluent table of one language.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TextTable {
    pub language: String,
    pub ftl: String,
}

/// A command: its id, its settings and output as JSON Schemas (each of type `object`), its place
/// in the menu, its chords, a toolbar button, and whether the MCP server offers it. Every command
/// of an extension reads: none changes the document. Its title is the message
/// `command-<id, '.' replaced by '-'>`, as View's, or the one it names.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CommandDecl {
    pub id: String,
    pub settings: Value,
    pub output: Value,
    pub menu: Option<MenuPlace>,
    pub chord: Option<Chord>,
    pub toolbar: Option<Button>,
    pub mcp: bool,
    /// Refused while its window waits for its level (`view.preparing`): it acts on the page or
    /// changes what is shown of it.
    #[serde(default)]
    pub refused_waiting: bool,
    /// The message of its title, `.description` its description, in place of the one of its id: of
    /// a command whose id's message says what another extension's command of that id does.
    #[serde(default)]
    pub title: Option<String>,
}

/// A menu of the menu bar.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Menu {
    Application,
    File,
    Edit,
    View,
    Document,
    Tools,
    Window,
    Help,
}

/// A place in a menu: the menu, a group (separators between groups) and an order in it. One that says
/// no number: [`MenuPlace::mine`].
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MenuPlace {
    pub menu: Menu,
    pub group: u16,
    pub order: u16,
}

impl MenuPlace {
    /// In `menu`, in the group of what the programs above add: behind View's own groups, in
    /// Application and File before the last one. There the commands stand in the order they are
    /// declared.
    pub const fn mine(menu: Menu) -> MenuPlace {
        MenuPlace {
            menu,
            group: match menu {
                // The last group of these two holds Quit.
                Menu::Application | Menu::File => 8,
                _ => 20,
            },
            // Behind the commands that say a number in this group.
            order: 100,
        }
    }
}

/// A place on the toolbar: a group, an order in it, apart from the group's others, and how soon
/// it gives way when the bar is narrow. By what the button is for: [`ToolbarPlace::navigate`],
/// [`ToolbarPlace::measure`], [`ToolbarPlace::view`], [`ToolbarPlace::mine`], each with
/// [`ToolbarPlace::importance`].
///
/// Where several have the same place, the buttons of commands stand first, then the tools, each in the
/// order they are registered; View's own are registered before an extension's.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolbarPlace {
    pub group: u16,
    pub order: u16,
    pub apart: bool,
    pub yields: u8,
}

impl ToolbarPlace {
    /// With the tools that move the page or bring it near.
    pub const fn navigate() -> ToolbarPlace {
        ToolbarPlace::at(1, 1, false)
    }

    /// With the tools that measure.
    pub const fn measure() -> ToolbarPlace {
        ToolbarPlace::at(2, 2, false)
    }

    /// What the window shows, apart from View's ways to look at a page.
    pub const fn view() -> ToolbarPlace {
        ToolbarPlace::at(1, 20, true)
    }

    /// In a group of the programs above, behind View's.
    pub const fn mine() -> ToolbarPlace {
        ToolbarPlace::at(9, 100, false)
    }

    /// Without it a button is [`Importance::Needed`].
    pub const fn importance(self, importance: Importance) -> ToolbarPlace {
        ToolbarPlace {
            yields: match importance {
                Importance::Needed => 0,
                Importance::Usual => 2,
                Importance::Extra => 1,
            },
            ..self
        }
    }

    const fn at(group: u16, order: u16, apart: bool) -> ToolbarPlace {
        ToolbarPlace {
            group,
            order,
            apart,
            yields: 0,
        }
    }
}

/// What becomes of a button in a window too narrow for all.
#[non_exhaustive]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Importance {
    /// It stays.
    #[default]
    Needed,
    /// It goes after the extra ones. Its command has a menu item.
    Usual,
    /// It goes first. Its command has a menu item.
    Extra,
}

/// A command's button on the toolbar.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Button {
    pub place: ToolbarPlace,
    pub icon: Icon,
    /// The command's title stands in place of the icon; where the window has no room, the icon.
    #[serde(default)]
    pub words: bool,
    /// The button is one of a switch's: exactly one of them is pressed.
    #[serde(default)]
    pub switch: Option<SwitchPlace>,
}

/// A button's place in a switch. All its buttons have the same [`ToolbarPlace`], their commands are
/// in [`Declaration::checked`] and take `on: bool`; the extension is refused otherwise. A click runs
/// the command with `{"on": true}`, the menu and the keys run it bare. One button of a switch alone is
/// not shown. If more than one says that it is on, the first by `rank` is pressed; if none does, none
/// is.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchPlace {
    /// A message of the extension's own texts: a screen reader names the switch by it. The
    /// buttons with one `name` are one switch.
    pub name: String,
    /// The button's place in the switch, from 0; no two alike.
    pub rank: u8,
}

/// An icon: a path of View's icons' form (24 by 24); an empty one shows the generic icon.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Icon(pub String);

/// A tool of the document surface: its id (the form of a command id), the chord that picks it,
/// its icon, its place on the toolbar, its pointer, whether it has an exact point (the deeper
/// zoom's switch) and what a double click on its button runs. Its title is the message
/// `tool-<id, '.' replaced by '-'>`.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ToolDecl {
    pub id: String,
    pub chord: Option<Chord>,
    pub icon: Icon,
    pub toolbar: Option<ToolbarPlace>,
    pub shape: PointerShape,
    pub aim: bool,
    pub twice: Option<Invocation>,
    /// What View keeps ready while the tool is in hand, for its queries: the most it reads,
    /// of which [`Request::Reads`] asks what it wants now.
    #[serde(default)]
    pub reads: Vec<Read>,
    /// The finder of its own declaration whose frame the tool drags: View's frame drag is then
    /// the tool, the extension giving its options.
    #[serde(default)]
    pub frame: Option<String>,
    /// (0.52) It answers [`Request::Claims`]. One that does not is read by its pointer: a hand, the
    /// arrows of a move and those of an edge say that a press takes hold of something.
    #[serde(default)]
    pub claims: bool,
}

/// Modifier keys: Primary is Command on macOS and Control elsewhere; Control apart from it on
/// macOS only.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mods {
    pub primary: bool,
    pub shift: bool,
    pub alt: bool,
    pub control: bool,
}

/// A hot key: modifiers and a key named by the letter or the sign it types (`A`, `Slash`), whatever
/// the keyboard layout; under a layout of another alphabet, and for the rest (`Digit1`, `F5`,
/// `Escape`, `Delete`), by its place on the US layout.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Chord {
    pub mods: Mods,
    pub key: String,
}

/// A command to run: its id and its settings as a JSON object.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Invocation {
    pub id: String,
    pub settings: Value,
}

impl Invocation {
    pub fn new(id: impl Into<String>, settings: Value) -> Invocation {
        Invocation {
            id: id.into(),
            settings,
        }
    }
}

/// A point of a page in its default user space, in points; the page from 1.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PagePoint {
    pub page: usize,
    pub x: f64,
    pub y: f64,
}

/// What the pointer did.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PointerKind {
    Down,
    Move,
    Up,
    Leave,
    /// A wheel or a trackpad scroll by (dx, dy): in lines (or pages) where `lines`, a mouse
    /// wheel's steps; in logical pixels otherwise, a trackpad's.
    Wheel {
        dx: f64,
        dy: f64,
        lines: bool,
    },
    /// An arrow key pressed while the deeper zoom shows the tool's exact point: `surface` is where
    /// the pointer is, (dx, dy) the step, logical pixels. With `takes` what stands there goes by
    /// the step from its own place, however short, by [`Reply::Nudged`]; without it what stands
    /// stays, for the arrows before this one moved the pointer alone. What follows the pointer and
    /// was caught goes from where it was caught, by `Nudged` too. Else `Ignored`, and the pointer
    /// goes by the step alone, as by a `Move`. A press or a release at the place an arrow brought
    /// is meant, however near the one before it: no click's shake. Only for a tool with an exact
    /// point.
    Nudge {
        dx: f64,
        dy: f64,
        takes: bool,
    },
}

/// A pointer button.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerButton {
    Primary,
    Secondary,
    Middle,
}

/// An event of the pointer over the document surface: `surface` in logical pixels; over a page,
/// the page and the point in its default user space.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PointerEvent {
    pub kind: PointerKind,
    pub button: Option<PointerButton>,
    pub mods: Mods,
    pub surface: [f64; 2],
    pub page: Option<PagePoint>,
}

/// A key pressed while a tool is active: the key's name (as [`Chord::key`]), the modifiers and
/// the text it typed, empty if none.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyEvent {
    pub key: String,
    pub mods: Mods,
    pub text: String,
}

/// What a tool did with an event.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Reply {
    Ignored,
    Handled,
    /// Run a command.
    Run(Invocation),
    /// Open the tool's menu at the event's point: only as the answer to a pointer event.
    Menu(Vec<MenuEntry>),
    /// Open View's color picker titled `title` at `color` (sRGB); the color picked runs `run`, its
    /// settings with `r`, `g` and `b` added.
    Pick {
        title: Text,
        color: [u8; 3],
        run: Invocation,
    },
    /// Only as the answer to a [`PointerKind::Nudge`]: the thing at the pointer has its new place
    /// at `at` of the surface, where the pointer is told to be from now on; `run` puts it.
    Nudged {
        at: [f64; 2],
        run: Option<Invocation>,
    },
}

/// A row of a tool's menu.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MenuEntry {
    /// A row that runs `run`; `checked` gives it a check mark's place, `swatch` a square of that
    /// color (sRGB) before its label.
    Run {
        label: Text,
        run: Invocation,
        checked: Option<bool>,
        swatch: Option<[u8; 3]>,
    },
    /// A row that opens its entries beside it: one level.
    Submenu {
        label: Text,
        entries: Vec<MenuEntry>,
    },
    /// A line between two groups.
    Separator,
}

/// The pointer a tool shows over the document surface.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PointerShape {
    #[default]
    Arrow,
    Hand,
    HandClosed,
    Lens,
    Eyedropper,
    EyedropperArea,
    Cross,
    Move,
    EdgeLevel,
    EdgeUpright,
    EdgeRising,
    EdgeFalling,
}

/// Where a tool's exact point is now; asked only of a tool that declares one
/// ([`ToolDecl::aim`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Aim {
    /// It has one, but not now.
    Away,
    /// The point the next press, or the release of this drag, would put; `line`: the angle of a
    /// line it places, degrees counterclockwise from the level as seen, 0 up to 180.
    At { point: PagePoint, line: Option<f64> },
}

/// A text: a message of the texts, a message with its arguments, a value as it is, or texts one
/// after another.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Text {
    Key(String),
    Message {
        key: String,
        args: Vec<(String, String)>,
    },
    Plain(String),
    Join(Vec<Text>),
}

impl Text {
    /// The message `key` with `args`.
    pub fn message(key: impl Into<String>, args: Vec<(&str, String)>) -> Text {
        Text::Message {
            key: key.into(),
            args: args
                .into_iter()
                .map(|(name, value)| (name.to_string(), value))
                .collect(),
        }
    }
}

/// Where a mark is drawn: a page's default user space in points (the page from 1), or the
/// document surface in logical pixels.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Space {
    Page(usize),
    Surface,
}

/// A style of the small palette of marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Style {
    Guide,
    Measure,
    Selection,
    Warning,
    /// Strokes in a color of its own, sRGB.
    Color([u8; 3]),
    /// A [`Shape::Line`] or [`Shape::Lines`] dashed in a color of its own, sRGB, over white.
    Dashed([u8; 3]),
}

/// The shape of a mark, in the coordinates of its space.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Shape {
    Line([f64; 2], [f64; 2]),
    /// Many segments in one mark, shared and not copied: a native extension's alone (built in or
    /// a module's), as it has no JSON.
    #[serde(skip)]
    Lines(Lines),
    Rectangle {
        left: f64,
        bottom: f64,
        right: f64,
        top: f64,
    },
    Polygon(Vec<[f64; 2]>),
    /// A box of lines beside `at`, on the side away from `from`; only the first label of an
    /// overlay is drawn.
    Label {
        at: [f64; 2],
        from: [f64; 2],
        lines: Vec<Text>,
    },
    /// A number in a disk at `at`, in the mark's own color ([`Style::Color`]) or in that of a
    /// measured point; from 100 on the disk is as wide as the digits ask.
    Number {
        at: [f64; 2],
        n: u16,
    },
    /// A band from `from` to `to` (none while it is placed) at `angle` degrees, the artwork
    /// around it faded by `fading` percent.
    Band {
        from: [f64; 2],
        to: Option<[f64; 2]>,
        angle: f64,
        fading: u8,
    },
    /// A ring around a caught point.
    Ring {
        at: [f64; 2],
    },
    /// A frame by its corners, `strong` when it is the one in focus.
    Frame {
        corners: [[f64; 2]; 4],
        strong: bool,
    },
}

/// Segments of one style, shared: a copy is one of a pointer. Two are equal when they are the same
/// value, so keep it until a segment changes. It has no JSON: a native extension's alone (built in
/// or a module's).
#[derive(Clone, Debug)]
pub struct Lines(Arc<[[[f64; 2]; 2]]>);

impl Lines {
    /// The segments, each from a point to a point; one with a number that is not finite is left out.
    pub fn new(segments: Vec<[[f64; 2]; 2]>) -> Lines {
        let finite = |segment: &[[f64; 2]; 2]| segment.iter().flatten().all(|v| v.is_finite());
        Lines(segments.into_iter().filter(finite).collect())
    }

    pub fn segments(&self) -> &[[[f64; 2]; 2]] {
        &self.0
    }
}

impl PartialEq for Lines {
    fn eq(&self, other: &Lines) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// How the outlines of an object make its inside, by the winding number of a place (ISO 32000-2,
/// 8.5.3.3).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FillRule {
    NonZero,
    EvenOdd,
}

/// Objects filled by one rule and in one look: a place is covered where any of them covers it.
#[derive(Clone, Debug, PartialEq)]
pub struct AreaGroup {
    pub rule: FillRule,
    /// Each object its closed outlines, in the page's default user space, points. The edges are
    /// straight: flatten curves as fine as you need. An outline of fewer than three points fills
    /// nothing.
    pub objects: Vec<Vec<Vec<[f64; 2]>>>,
}

/// The shapes an extension's areas fill, laid out for View's filler and shared: a copy is one of a
/// pointer. Two are equal when they are the same value, as [`Lines`].
#[derive(Clone)]
pub struct AreaShapes(Arc<Laid>);

/// What [`AreaShapes`] shares.
struct Laid {
    groups: Vec<(FillRule, Range<u32>)>,
    objects: Vec<([f64; 4], Range<u32>)>,
    runs: Vec<([f64; 4], Range<u32>)>,
    points: Vec<[f64; 2]>,
}

/// The segments of a run of [`AreaShapes::runs`], the last of an outline fewer.
const RUN: usize = 64;

/// A box that holds nothing yet: left, bottom, right, top.
const NO_BOX: [f64; 4] = [
    f64::INFINITY,
    f64::INFINITY,
    f64::NEG_INFINITY,
    f64::NEG_INFINITY,
];

impl AreaShapes {
    /// The most points of all the groups together.
    pub const POINTS_MAX: usize = 1 << 23;
    /// The most groups.
    pub const GROUPS_MAX: usize = 32;

    /// The shapes of `groups`. Over [`AreaShapes::POINTS_MAX`] it refuses with the code
    /// `areas.points`, which has a text; over [`AreaShapes::GROUPS_MAX`] groups and for a number
    /// that is not finite in words of its own. Nothing is left out: a check with areas missing
    /// would read as "nothing here".
    ///
    /// Call it in a command or a job of the extension's own, tell a refusal by that command's
    /// error or the check's status, and keep the value until a point changes: a treatment is
    /// answered with the kept one. One made anew is never equal to the last, so the picture
    /// would start over at every poll. A refusal given back for [`Request::Treatment`] goes to the
    /// log alone.
    pub fn new(groups: Vec<AreaGroup>) -> Result<AreaShapes, Failure> {
        AreaShapes::within(groups, AreaShapes::POINTS_MAX)
    }

    fn within(groups: Vec<AreaGroup>, most: usize) -> Result<AreaShapes, Failure> {
        if groups.len() > AreaShapes::GROUPS_MAX {
            let words = format!(
                "{} groups of areas, the most is {}",
                groups.len(),
                AreaShapes::GROUPS_MAX
            );
            return Err(Failure::new(words));
        }
        let outlines = || {
            groups
                .iter()
                .flat_map(|group| group.objects.iter().flatten())
        };
        let count: usize = outlines().map(Vec::len).sum();
        if count > most {
            return Err(Failure::new("areas.points")
                .arg("points", count)
                .arg("most", most));
        }
        let filled = |outline: &&Vec<[f64; 2]>| outline.len() >= 3;
        let runs: usize = (outlines().filter(filled))
            .map(|outline| outline.len().div_ceil(RUN))
            .sum();
        let mut laid = Laid {
            groups: Vec::with_capacity(groups.len()),
            objects: Vec::with_capacity(groups.iter().map(|group| group.objects.len()).sum()),
            runs: Vec::with_capacity(runs),
            points: Vec::with_capacity(count + outlines().filter(filled).count()),
        };
        for group in &groups {
            let first = laid.objects.len() as u32;
            for object in &group.objects {
                laid.object(object)?;
            }
            (laid.groups).push((group.rule, first..laid.objects.len() as u32));
        }
        Ok(AreaShapes(Arc::new(laid)))
    }

    /// Each group its rule and its range of [`AreaShapes::objects`]; for View's filler.
    pub fn groups(&self) -> &[(FillRule, Range<u32>)] {
        &self.0.groups
    }

    /// Each object that fills anything its box (left, bottom, right, top) and its range of
    /// [`AreaShapes::runs`]; for View's filler.
    pub fn objects(&self) -> &[([f64; 4], Range<u32>)] {
        &self.0.objects
    }

    /// Each run of an outline's segments its box and its range of [`AreaShapes::points`]; the last
    /// of them is the next run's first. For View's filler.
    pub fn runs(&self) -> &[([f64; 4], Range<u32>)] {
        &self.0.runs
    }

    /// The points. Every outline ends at its first point, laid again (not counted in the limit).
    /// For View's filler.
    pub fn points(&self) -> &[[f64; 2]] {
        &self.0.points
    }
}

impl Laid {
    /// Lays an object's outlines, each cut into runs. The limit of the points keeps every place in
    /// 32 bits.
    fn object(&mut self, outlines: &[Vec<[f64; 2]>]) -> Result<(), Failure> {
        let first = self.runs.len();
        let mut whole = NO_BOX;
        for outline in outlines {
            if outline.iter().flatten().any(|v| !v.is_finite()) {
                return Err(Failure::new("a point of the areas is not a finite number"));
            }
            let Some(start) = outline.first().filter(|_| outline.len() >= 3) else {
                continue;
            };
            let from = self.points.len();
            self.points.extend_from_slice(outline);
            self.points.push(*start);
            let last = self.points.len() - 1;
            for at in (from..last).step_by(RUN) {
                let end = (at + RUN).min(last) + 1;
                let points = self.points.get(at..end).unwrap_or_default();
                let bounds = points.iter().fold(NO_BOX, |[l, b, r, t], &[x, y]| {
                    [l.min(x), b.min(y), r.max(x), t.max(y)]
                });
                let ([l, b, r, t], [x0, y0, x1, y1]) = (whole, bounds);
                whole = [l.min(x0), b.min(y0), r.max(x1), t.max(y1)];
                self.runs.push((bounds, at as u32..end as u32));
            }
        }
        if self.runs.len() > first {
            (self.objects).push((whole, first as u32..self.runs.len() as u32));
        }
        Ok(())
    }
}

impl PartialEq for AreaShapes {
    fn eq(&self, other: &AreaShapes) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// The counts alone: there may be millions of points.
impl std::fmt::Debug for AreaShapes {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let Laid {
            groups,
            objects,
            points,
            ..
        } = &*self.0;
        write!(
            f,
            "AreaShapes({} groups, {} objects, {} points)",
            groups.len(),
            objects.len(),
            points.len()
        )
    }
}

/// Pixels a native extension draws and keeps, for [`Content::Picture`]: RGBA, 8 bits each,
/// straight alpha, sRGB, rows from the top without a gap. View shares the bytes and never copies
/// them. Two are equal when they are the same value, so answer with the `Arc` answered before
/// until the picture changes: one made anew goes to the graphics card anew.
pub struct Image {
    width: u32,
    height: u32,
    rgba: Arc<dyn AsRef<[u8]> + Send + Sync>,
}

impl Image {
    /// The longest side, pixels.
    pub const MAX_SIDE: u32 = 8192;

    /// None unless each side is 1 to [`Image::MAX_SIDE`] and there are exactly 4 × `width` ×
    /// `height` bytes. The pixels may stay in a type of the extension's own that gives them out.
    pub fn new(
        width: u32,
        height: u32,
        rgba: Arc<dyn AsRef<[u8]> + Send + Sync>,
    ) -> Option<Arc<Image>> {
        let side = 1..=Image::MAX_SIDE;
        let whole = 4 * u64::from(width) * u64::from(height);
        let fits = side.contains(&width)
            && side.contains(&height)
            && (*rgba).as_ref().len() as u64 == whole;
        fits.then(|| {
            Arc::new(Image {
                width,
                height,
                rgba,
            })
        })
    }

    pub fn width(&self) -> u32 {
        self.width
    }

    pub fn height(&self) -> u32 {
        self.height
    }

    pub fn rgba(&self) -> &[u8] {
        (*self.rgba).as_ref()
    }

    /// The same bytes, shared.
    pub fn bytes(&self) -> Arc<dyn AsRef<[u8]> + Send + Sync> {
        Arc::clone(&self.rgba)
    }
}

impl std::fmt::Debug for Image {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Image({} x {})", self.width, self.height)
    }
}

impl PartialEq for Image {
    fn eq(&self, other: &Image) -> bool {
        std::ptr::eq(self, other)
    }
}

/// One mark of an overlay.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Mark {
    pub space: Space,
    pub shape: Shape,
    pub style: Style,
}

impl Mark {
    pub fn new(space: Space, shape: Shape, style: Style) -> Mark {
        Mark {
            space,
            shape,
            style,
        }
    }
}

/// What a tool shows in the tool options bar, a check under its icon, a panel, a tag or a pop-up:
/// the variants the moved functions use, each the form of View's own of the same name. Those that
/// name a side, a width or paleness have a structure in [`kinds`] that says the meaning.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Content {
    Label(Text),
    /// A label and its value on one line.
    Value {
        label: Text,
        value: Text,
    },
    Toggle {
        label: Text,
        on: bool,
        run: Invocation,
        enabled: bool,
    },
    /// A button; `tip` (0.24) is shown under a resting pointer whether it is on or off, and a screen
    /// reader hears it after the label.
    Button {
        label: Text,
        run: Invocation,
        enabled: bool,
        #[serde(default)]
        tip: Option<Text>,
    },
    List(Vec<Content>),
    /// View's overview of the window's page, with its frame: a reference, never pixels. View
    /// fills it in a panel alone, as its Navigator's; elsewhere it stops the guest.
    Navigator,
    /// The zoom's row of the Navigator: its percent and its text.
    ZoomRow {
        at: f64,
        text: Text,
    },
    /// A square of a color (none: crossed out) and its label; `run` opens a picker. In a row, with
    /// an empty label, it is as wide as its square and names nothing.
    Swatch {
        color: Option<[u8; 3]>,
        label: Text,
        run: Option<Invocation>,
    },
    /// A row of a list. By its meaning, a state in place of `dimmed`: [`kinds::Row`].
    Row {
        items: Vec<Content>,
        selected: bool,
        dimmed: bool,
        tooltip: Option<Text>,
        run: Option<Invocation>,
        context: Option<Invocation>,
        tree: Option<TreeItem>,
        hover: Option<Hover>,
    },
    /// By its meaning: [`kinds::Heading`].
    Heading {
        text: Text,
        tip: Option<Text>,
        right: Option<Text>,
        button: Option<(Text, Invocation)>,
    },
    /// A text of one line, cut in its middle where it does not fit, and whole under a resting pointer.
    /// By its meaning: [`kinds::nothing`], [`kinds::coded`].
    Middle(Text),
    Tipped {
        label: Text,
        tip: Text,
        remove: Option<Box<Content>>,
    },
    Name(Text),
    Detail {
        name: Text,
        value: Text,
        wrong: bool,
    },
    /// One or two buttons under an open row; `depth` is how many levels in their line stands: that of
    /// the row, 0 for one at the top of its list, or one more where it stands under the row's text.
    Buttons {
        depth: u8,
        first: (Text, Invocation),
        second: Option<(Text, Invocation)>,
    },
    /// The buttons under an open row that leads to places (0.31), the same in every list, `depth` how
    /// many levels in their line stands: that of the row, 0 for one at the top of its list, or one more
    /// where it stands under the row's text. They are Previous, "2 of 5" and Next, a zoom button,
    /// then the worded ones of `right` at the right edge, under the others where the line is short, and
    /// at the right edge of the first line an icon button that copies (`copy`, 0.33). The guest gives numbers, a place and
    /// commands; the order, the icons and their words are View's. So is the zoom button's work: it
    /// brings the place to the middle, half the window large, and at the next press gives the zoom
    /// back that there was; it runs no command of the guest. In a panel, its own window and a check's
    /// settings alone; elsewhere it stops the guest, and so do a turn that is none of its count and a
    /// side that is no number. By its meaning: [`kinds::Places`].
    Places {
        depth: u8,
        /// `None` where the row has one place.
        turn: Option<Turn>,
        /// The place the row is at now, as [`Effect::Show`] names one.
        page: usize,
        rect: [f64; 4],
        /// Any number of them, their order from the left.
        right: Vec<(Text, Invocation)>,
        /// The command of the Copy button; `None` where the row has nothing to copy.
        copy: Option<Invocation>,
    },
    Eye {
        label: Text,
        on: bool,
        run: Invocation,
        enabled: bool,
    },
    /// The triangle that opens and closes a row, first among its items; `depth` is the level of the
    /// row, 0 for one at the top of its list.
    Fold {
        depth: u32,
        folded: Option<bool>,
        run: Option<Invocation>,
        label: Text,
    },
    /// (0.49) The row of a layer of the file as View's own list has it, good in the rows of a panel in the
    /// place [`PanelPlace::Structure`] alone. View fills in the eye, the printer, the name, the marks, the
    /// tooltip, the right click and the dimming. A layer the file does not have: an empty row.
    LayerRow {
        /// The layer's object: its number and generation.
        layer: [u32; 2],
        /// A [`Content::Fold`]; another kind stops the extension.
        fold: Box<Content>,
        #[serde(default)]
        count: Option<Text>,
        #[serde(default)]
        selected: bool,
        #[serde(default)]
        run: Option<Invocation>,
        #[serde(default)]
        hover: Option<Hover>,
        #[serde(default)]
        tree: Option<TreeItem>,
    },
    Mark {
        icon: Icon,
        label: Text,
    },
    /// The Inkspector's reading.
    Meter {
        text: Text,
        area: Option<Text>,
    },
    Cells(Vec<Text>),
    Rule,
    Part {
        text: Text,
        mark: Option<(Icon, Text)>,
    },
    Braille {
        label: Text,
        cells: Vec<BrailleCell>,
    },
    Note(Text),
    /// The text of the row above it, whole: in the primary color, wrapped, never cut. A press on it
    /// runs `run`, what the row runs; for a screen reader and the keyboard the row alone is the
    /// control.
    Under {
        text: Text,
        run: Invocation,
    },
    Warning(Text),
    /// By its meaning: [`kinds::Facts`].
    Facts {
        lead: Lead,
        name: Text,
        warn: bool,
        right: Option<Text>,
        lines: Vec<Fact>,
    },
    /// By its meaning: [`kinds::Group`].
    Group {
        title: Text,
        folded: bool,
        run: Invocation,
        side: Option<Box<Content>>,
        content: Box<Content>,
    },
    Choice {
        label: Text,
        options: Vec<(Text, Invocation)>,
        chosen: Option<usize>,
    },
    Tool {
        icon: Icon,
        label: Text,
        tip: Text,
        on: bool,
        run: Invocation,
    },
    Line(Box<Content>, Box<Content>),
    Amount {
        label: Text,
        value: f64,
        decimals: u8,
        unit: Text,
        tip: Option<Text>,
        run: Invocation,
        key: String,
        enabled: bool,
        length: Option<LengthField>,
        /// The least and the most the field takes: a number typed outside runs nothing, and the
        /// value in effect shows again. With a least below 0 it takes a "-" or "−" before the
        /// number, and is wide enough for the longest number of the range. None: any number of 0 or
        /// more. One not finite, or with its least above its most, stops the guest. With a `length`
        /// it is not read.
        range: Option<[f64; 2]>,
        check: Option<(bool, Option<Invocation>)>,
    },
    Count {
        label: Text,
        value: String,
        unit: Text,
        run: Invocation,
        key: String,
    },
    Press {
        icon: Icon,
        label: Text,
        run: Invocation,
        on: bool,
        enabled: bool,
    },
    Graph(Graph),
    Colors {
        label: Text,
        before: Option<Box<Content>>,
        options: Vec<(Text, [u8; 3], Invocation)>,
        chosen: usize,
    },
    Pick {
        label: Text,
        options: Vec<PickOption>,
        chosen: usize,
    },
    /// By its meaning, what it holds in place of `wide`: [`kinds::Entry`].
    Entry {
        label: Text,
        list: Text,
        value: Text,
        takes: Takes,
        rows: Vec<Vec<EntryRow>>,
        tabs: Option<EntryTabs>,
        run: Invocation,
        key: String,
        wide: bool,
        /// The key its settings carry `true` under when Enter ended the input; Enter then runs it
        /// with the text already shown too. None: the settings do not tell, and Enter runs it with
        /// another text alone. With one a text half typed is not run as the window closes or the program
        /// ends: nobody confirmed it.
        #[serde(default)]
        entered: Option<String>,
        /// In a tab of the Settings window ([`Request::SettingsTab`]) the field takes the focus once,
        /// its whole text selected, when it appears: the round before did not show this field in the
        /// tab, or showed another tab. The same field is one of the same `key` that runs the same
        /// command with the same settings: one put in another row is another field where its settings
        /// name the row, and so is one whose settings change as the tab is made anew. A text half
        /// typed in another field keeps the focus, and of several that appear at once the first
        /// takes it. Anywhere else, the rows at [`SettingsPlace::Color`] (0.36) among them, it gives
        /// no focus, and a change of it alone may make the content around the field anew: leave it as
        /// it is there.
        #[serde(default)]
        focus: bool,
    },
    /// A field for a text of several lines (0.42), in a panel's section, its drawer or its own window,
    /// as an item of the panel's list, not of a row; elsewhere it stops the extension. Three lines high
    /// to eight by its text, then scrolled. Enter makes a new line; the focus leaving with a changed
    /// text, a command of the person's, which comes after it, or Enter with Command, on Windows and Linux
    /// with Ctrl, runs `run` with the text at `key`; Escape shows `value` again.
    ///
    /// Two answers give the same field where the panel, `key` and `run` without what it has at `key` are
    /// the same. So `value` may change, and the text being typed stays; the new value shows when that
    /// ends.
    ///
    /// A text half typed runs in the window of the document it was typed for: as another tab is shown,
    /// the panel closes, the language changes, the window closes or the person runs a command by a
    /// button, a key or a menu, a reload of the file among them. An item of the Edit menu acts on the text
    /// itself and runs nothing. The text is dropped where the extension is switched off or stops, and where
    /// another document takes the place of that one in any other way.
    Lines {
        label: Text,
        value: String,
        run: Invocation,
        key: String,
        /// The field takes the focus once, the caret behind the text, in the first answer that has it: the
        /// one before, of the same document and language, showed the window without it. Only for a field
        /// that the person's own act has just called up: View cannot tell. It may stay `true` in later
        /// answers, which take nothing. No focus where the person is busy at that moment, with a button
        /// held, a menu open or a text half typed anywhere in the window, nor for a field that came
        /// along with the window, a tab, another document or another language; that wish is spent. Of
        /// several at once the first takes it.
        #[serde(default)]
        focus: bool,
    },
    /// By its meaning: [`kinds::Bar`].
    Bar {
        needed: Vec<Content>,
        last: Option<Box<Content>>,
        under: Vec<Content>,
    },
    Link {
        label: Text,
        tip: Text,
        run: Invocation,
    },
    /// A tree of rows, each node's children under it (the Document section's lists): at most
    /// [`TREE_DEPTH_MAX`] deep and [`TREE_NODES_MAX`] nodes, else View stops the guest.
    Tree(Vec<TreeNode>),
    /// A list, or a tree with its open nodes' rows in it, whose rows View asks for as it scrolls
    /// ([`Request::Rows`]; the crate's document, "A long list"): `count` rows, each `height` logical
    /// pixels high, taken into [`ROW_HEIGHTS`] (one not finite: 24, as View's own rows). In a panel
    /// at [`PanelPlace::Drawer`], [`PanelPlace::Source`] or [`PanelPlace::Work`] alone, as its whole
    /// content or an item of its top [`Content::List`] or of the `body` of a [`Content::Pinned`], one a panel;
    /// elsewhere it stops the guest. Another `id` is another list and begins at its top. With rows as
    /// high as View's own, in place of a number: [`kinds::Rows`].
    Rows {
        id: String,
        count: u32,
        height: f64,
        #[serde(default)]
        show: Option<ShowRow>,
    },
    /// In the drawer of Comments: here stand the buttons of other extensions for the comment `n`, from
    /// 1. Of that built-in extension alone: any other that gives it is stopped.
    #[serde(skip)]
    CommentButtons(usize),
    /// A picture a native extension draws, in a panel's section, drawer or own window, or in a row as
    /// below; elsewhere, or from an outside extension, it stops the guest. A new `image`, `ratio` or
    /// `name` is set in place, so a drag goes on; `id` is the picture's own, once a panel. What the
    /// person does with it goes to the extension's attendant. The image fills its place whatever
    /// its sides, stretched across and down apart; none: the background alone.
    ///
    /// (0.53) Also an item of a [`Content::Row`] that answers [`Request::Rows`]: there it is as high as
    /// the row's words and still, a press on it is the row's, the attendant is told nothing of it, and
    /// its `id` may repeat.
    #[serde(skip)]
    Picture {
        id: String,
        image: Option<Arc<Image>>,
        /// The place's height over its width in a section, taken into 0.1 to 4 (one not finite:
        /// 0.75); a window of its own gives the picture what is free.
        ratio: f64,
        /// What a screen reader says.
        name: Text,
    },
    /// A place in which a native extension draws its own and takes the pointer and the keys: the
    /// module [`canvas`], where the part registered for it is. It stands where a [`Content::Picture`]
    /// may, as large; elsewhere, from an outside extension, or with no part registered for its panel and
    /// `id`, it stops the guest. A new `ratio` or `name` is set in place, so a drag goes on; `id` is its
    /// own among the pictures and canvases of its panel.
    #[serde(skip)]
    Canvas {
        id: String,
        /// The place's height over its width in a section, as a picture's.
        ratio: f64,
        /// What a screen reader calls it.
        name: Text,
    },
    /// A slider: at its ends two buttons with their words, its knob at `at`, 0 to 1, `text` at the
    /// right. A drag runs `run` with the knob's place times `max` at `key`; `label` is what a
    /// screen reader says. Set in place.
    Slider {
        label: Text,
        at: f64,
        text: Text,
        ends: [(Text, Invocation); 2],
        run: Invocation,
        key: String,
        max: f64,
    },
    /// An [`Content::Amount`] whose field steps the number typed in it, else the value in effect:
    /// with the focus in it, Up and Down by `step[0]`, with Shift by `step[1]`, each running the
    /// field's command. Of a `range` a step stops at the end, of none at 0, and runs nothing where it
    /// comes to the value in effect.
    Stepped {
        amount: Box<Content>,
        step: [f64; 2],
    },
    /// A row of a tab of the Settings window ([`Request::SettingsTab`]), as View's own tabs have
    /// it: `label` in the column of labels, `control` beside it (a [`Content::List`] in one line),
    /// `note` under the control. Without JSON: an outside extension has no such tab.
    #[serde(skip)]
    Setting {
        label: Text,
        control: Box<Content>,
        note: Option<Text>,
    },
    /// (0.53) A list that scrolls between a head and a foot that stay, the whole of a drawer:
    /// [`kinds::Pinned`].
    Pinned(kinds::Pinned),
    /// The main button of a panel (0.53): [`kinds::MainButton`].
    MainButton(kinds::MainButton),
    /// In a row: its name and a line under it (0.53): [`kinds::TwoLines`].
    TwoLines(kinds::TwoLines),
    /// A choice, a number and a text side by side (0.53): [`kinds::Controls`].
    Controls(kinds::Controls),
}

/// The least and the most height of a row of [`Content::Rows`], logical pixels.
pub const ROW_HEIGHTS: [f64; 2] = [16.0, 240.0];

/// Which place of its row a [`Content::Places`] is at (0.31): `at`, from 1, of `count`; `previous` and
/// `next` go to the ones beside it, by the guest's rule at the ends.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Turn {
    pub at: u32,
    pub count: u32,
    pub previous: Invocation,
    pub next: Invocation,
}

impl Turn {
    pub fn new(at: u32, count: u32, previous: Invocation, next: Invocation) -> Turn {
        Turn {
            at,
            count,
            previous,
            next,
        }
    }
}

/// A row of [`Content::Rows`] to be brought into view, once for each `request`: View scrolls when it
/// differs from the last one it obeyed for this list. A `row` at or past `count` is the last one.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShowRow {
    pub row: u32,
    pub request: u32,
    #[serde(default)]
    pub place: Option<RowPlace>,
}

impl ShowRow {
    /// To the middle of the view.
    pub fn new(row: u32, request: u32) -> ShowRow {
        ShowRow {
            row,
            request,
            place: None,
        }
    }
}

/// Where a row is brought to (0.40); without it the middle, and nowhere if it is whole in view.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RowPlace {
    /// Its top at the top of the view, also of one whole in view.
    Top,
}

/// A row of [`Content::Rows`] and its lasting key (0.40; the crate's document, "Lasting keys"): `row` is a
/// [`Content::Row`], none where it is late.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct KeyedRow {
    pub key: u64,
    #[serde(default)]
    pub row: Option<Content>,
}

/// A node of a [`Content::Tree`]: its row and the nodes under it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeNode {
    pub content: Content,
    #[serde(default)]
    pub children: Vec<TreeNode>,
}

/// The deepest a [`Content::Tree`] goes: its top nodes at depth 1.
pub const TREE_DEPTH_MAX: usize = 32;

/// The most nodes a [`Content::Tree`] holds, every level counted.
pub const TREE_NODES_MAX: usize = 1 << 18;

/// A row's place in a tree: its level and, where it has children, whether they show.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct TreeItem {
    pub level: u32,
    pub expanded: Option<bool>,
    /// In a long list ([`Content::Rows`]) the index of the row's parent, less than its own (0.24): the
    /// Left key goes there, though the parent is far out of view.
    #[serde(default)]
    pub parent: Option<u32>,
}

impl TreeItem {
    /// A row without children.
    pub fn new(level: u32) -> TreeItem {
        TreeItem {
            level,
            expanded: None,
            parent: None,
        }
    }
}

/// What a row runs as the pointer comes over it and leaves it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Hover {
    pub enter: Invocation,
    pub leave: Invocation,
}

impl Hover {
    pub fn new(enter: Invocation, leave: Invocation) -> Hover {
        Hover { enter, leave }
    }
}

/// An amount that is a length: the unit it is shown in, the decimals by unit (mm, in, pt) and the
/// key its settings carry the unit under.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LengthField {
    pub shown: Unit,
    pub decimals: [u8; 3],
    pub key: String,
}

impl LengthField {
    pub fn new(shown: Unit, decimals: [u8; 3], key: impl Into<String>) -> LengthField {
        LengthField {
            shown,
            decimals,
            key: key.into(),
        }
    }
}

/// What an entry takes as typed.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Takes {
    Length { unit: Unit },
    Words,
    Angle { empty: Invocation },
}

/// A row of an entry's list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryRow {
    pub label: Text,
    pub note: Option<Text>,
    pub chosen: bool,
    pub run: Invocation,
}

impl EntryRow {
    pub fn new(label: Text, run: Invocation) -> EntryRow {
        EntryRow {
            label,
            note: None,
            chosen: false,
            run,
        }
    }
}

/// An entry's tabs over its list.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryTabs {
    pub tabs: Vec<EntryTab>,
    pub chosen: usize,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EntryTab {
    pub label: Text,
    pub run: Invocation,
    pub rows: Vec<EntryRow>,
}

/// A graph: its label, its axes, the most of both, its line, the marks dragged on it and its
/// dots; or, in the place of the line, lines with names, listed under it in their order.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Graph {
    pub label: Text,
    pub axes: [Text; 2],
    pub most: f64,
    pub line: Vec<[f64; 2]>,
    pub marks: Vec<GraphMark>,
    pub dots: Vec<[f64; 2]>,
    #[serde(default)]
    pub lines: Vec<GraphLine>,
}

impl Graph {
    pub fn new(label: Text, axes: [Text; 2], most: f64) -> Graph {
        Graph {
            label,
            axes,
            most,
            line: Vec::new(),
            marks: Vec::new(),
            dots: Vec::new(),
            lines: Vec::new(),
        }
    }
}

/// A line of a graph with a name: its color (sRGB) and its points.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphLine {
    pub name: Text,
    pub color: [u8; 3],
    pub at: Vec<[f64; 2]>,
}

impl GraphLine {
    pub fn new(name: Text, color: [u8; 3], at: Vec<[f64; 2]>) -> GraphLine {
        GraphLine { name, color, at }
    }
}

/// A mark of a graph a drag moves, within `least` and `most`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GraphMark {
    pub at: [f64; 2],
    pub up: bool,
    pub least: f64,
    pub most: f64,
    pub shown: bool,
    pub run: Invocation,
    pub key: String,
}

/// An option of a pick: its name, its note, and what it runs; a disabled one runs nothing.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PickOption {
    pub name: Text,
    pub note: Text,
    pub enabled: bool,
    pub run: Invocation,
}

impl PickOption {
    /// An enabled one, its note empty.
    pub fn new(name: Text, run: Invocation) -> PickOption {
        PickOption {
            name,
            note: Text::Plain(String::new()),
            enabled: true,
            run,
        }
    }
}

/// What leads a facts' block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Lead {
    Swatch(Option<[u8; 3]>),
    Bare,
}

/// A line of a facts' block.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Fact {
    Line {
        name: Text,
        value: Text,
        warn: bool,
    },
    Table {
        heads: Vec<Text>,
        rows: Vec<Vec<Text>>,
    },
}

/// A Braille cell as shown: its dots (bit 0 is dot 1), the letter under it, its look, and whether a
/// thin red frame stands around it, a cell with no dots too.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BrailleCell {
    pub dots: u8,
    pub under: String,
    pub look: CellLook,
    #[serde(default)]
    pub framed: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CellLook {
    Letter,
    Sign,
    Unknown,
    Unsure,
}

/// A box beside a thing a tool found: its corners in the page's default user space, its rows, its
/// color, whether it is wrong, and whether it is the first of its page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tag {
    pub corners: [[f64; 2]; 4],
    pub page: usize,
    pub rows: Content,
    pub color: [u8; 3],
    pub wrong: bool,
    pub first: bool,
}

impl Tag {
    /// Of a thing that is not wrong and not the first of its page.
    pub fn new(corners: [[f64; 2]; 4], page: usize, rows: Content, color: [u8; 3]) -> Tag {
        Tag {
            corners,
            page,
            rows,
            color,
            wrong: false,
            first: false,
        }
    }
}

/// The box a tool keeps over the document: its rows, its width, the place it points at and the
/// places it must leave clear (left, top, right, bottom, logical pixels).
/// The first list of rows within its rows gives way: where the box is higher than the room the
/// Window has for it, that list's rows are left out from its end and the Window says how many;
/// any other list stays whole. By what it holds, in place of a width: [`Popup::short`], [`Popup::long`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Popup {
    pub rows: Content,
    pub width: f64,
    pub target: [f64; 4],
    pub clear: Vec<[f64; 4]>,
}

impl Popup {
    /// A name and a few values. It keeps `target` clear.
    pub fn short(rows: Content, target: [f64; 4]) -> Popup {
        Popup::beside(rows, 260.0, target)
    }

    /// Names with several values each. It keeps `target` clear.
    pub fn long(rows: Content, target: [f64; 4]) -> Popup {
        Popup::beside(rows, 352.0, target)
    }

    fn beside(rows: Content, width: f64, target: [f64; 4]) -> Popup {
        Popup {
            rows,
            width,
            target,
            clear: vec![target],
        }
    }
}

/// (0.35) The menu of the thing a tool holds on the page, asked by the keyboard's menu key
/// ([`Request::Menu`]): the entries a right click on that thing opens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ThingMenu {
    /// None of them: no menu.
    pub entries: Vec<MenuEntry>,
    /// The thing's box on the document's surface: left, top, right, bottom, logical pixels. It may
    /// lie outside the surface in part or whole; the Window opens the menu at the part in sight.
    pub of: [f64; 4],
}

/// The unit of the lengths shown.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Unit {
    #[default]
    Millimeters,
    Inches,
    Points,
}

impl Unit {
    /// The unit's short name in message ids: `mm`, `in`, `pt`.
    pub fn short(self) -> &'static str {
        match self {
            Unit::Millimeters => "mm",
            Unit::Inches => "in",
            Unit::Points => "pt",
        }
    }
}

/// Points to millimeters: 25.4 mm and 72 points to the inch (ISO 32000-2:2020, 8.3.2.3: a
/// default user space unit is 1/72 inch; `/UserUnit` is already in the shown rectangle).
pub const MM_PER_POINT: f64 = 25.4 / 72.0;

/// A length of `points` in `unit`: mm and pt with 2 decimals, in with 3; the decimal separator
/// is a point in every language.
pub fn length(points: f64, unit: Unit) -> String {
    match unit {
        Unit::Millimeters => format!("{:.2}", points * MM_PER_POINT),
        Unit::Inches => format!("{:.3}", points / 72.0),
        Unit::Points => format!("{points:.2}"),
    }
}

/// A point mapped by affine coefficients `[a, b, c, d, e, f]`.
pub fn apply(m: [f64; 6], [x, y]: [f64; 2]) -> [f64; 2] {
    [m[0] * x + m[2] * y + m[4], m[1] * x + m[3] * y + m[5]]
}

/// The inverse of an affine map, `None` when it has none.
pub fn invert(m: [f64; 6]) -> Option<[f64; 6]> {
    let [a, b, c, d, e, f] = m;
    let det = a * d - b * c;
    if det == 0.0 || !det.is_finite() {
        return None;
    }
    let (ia, ib, ic, id) = (d / det, -b / det, -c / det, a / det);
    Some([ia, ib, ic, id, -(ia * e + ic * f), -(ib * e + id * f)])
}

/// How one window's page stands to another's, of two linked windows (Window › Link With): the
/// setting `pair` of View's command `view.link`, and what [`Query::Linked`] answers. A shown point
/// (from the shown box's top left, y down, as [`Shows::shown`]) of the other's page is mirrored left
/// to right where `mirror`, turned `turn` quarter turns clockwise, both about the page's top left
/// corner, made `size` times as far from it, then moved by `shift` points of this window's page: that
/// is this window's point.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkPair {
    /// This window's page number less the other's.
    pub page: i64,
    pub shift: [f64; 2],
    /// How much larger the other's page is on this window's, 0.05 to 20: 1 but for files aligned by
    /// points, and where the settings leave it out.
    pub size: f64,
    /// This window's zoom over the other's. The artwork is as large on the screen in both where it is
    /// 1 over `size`.
    pub zoom: f64,
    pub turn: u8,
    pub mirror: bool,
    /// How many whole points the two files lie on each other by now: 1 where both are set and the
    /// place holds by A alone, 0 once the files are moved off them and for every link made another
    /// way. Read only: in the settings it is taken and disregarded, so that an answer can be given
    /// back as it is.
    pub points: u8,
}

/// A window linked with the one asked for ([`Linked`]).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LinkedWindow {
    pub window: u64,
    /// It moves alone for now.
    pub alone: bool,
    /// How the window asked for stands to this one.
    pub pair: LinkPair,
}

/// The link of a window (the answer of [`Query::Linked`]): whether it moves alone for now, and the
/// other windows, in the order they were linked in.
/// Those that do not move alone show the same inks too, by name: a command of View's that shows or
/// hides an ink in one of them does so in all.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Linked {
    pub alone: bool,
    pub windows: Vec<LinkedWindow>,
}

/// The documents of one window of the system (the answer of [`Query::Tabs`]), by the numbers of
/// their windows: all of them in the order of the tabs, and the one shown. One document alone is the
/// only one of its list; with no such window the list is empty and `shown` is 0, no window's number.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tabs {
    pub shown: u64,
    pub windows: Vec<u64>,
}

/// What a window shows (the answer of [`Query::Shows`]): the page (from 1) and the document's count
/// of pages, the page's device
/// matrix from its default user space to shown points (from the shown box's top left, y down;
/// `None` while its boxes are not read), the stage in shown points (left, top, right, bottom:
/// the page, or with Simulate Seamless Print the frame and the steps past it), the view's turn and
/// mirror, zoom and place, by which [`Shows::shown`] and [`Shows::surface`] map as View maps, to
/// the last bit, the pointer's last place on the surface with its modifiers, and the surface's
/// sides, the display's scale and the picture's ppi.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shows {
    pub page: usize,
    pub pages: usize,
    pub device: Option<[f64; 6]>,
    pub stage: [f64; 4],
    /// The view's turn and mirror: the map of shown points onto the turned box, affine
    /// coefficients whose linear part is a signed permutation; `turn_back` its inverse. Both exact.
    pub turn: [f64; 6],
    pub turn_back: [f64; 6],
    /// The zoom: logical pixels a point.
    pub scale: f64,
    /// Where the turned box's top left stands on the surface, logical pixels.
    pub origin: [f64; 2],
    pub pointer: Option<([f64; 2], Mods)>,
    /// The surface's sides (width, height), logical pixels.
    #[serde(default)]
    pub area: [f64; 2],
    /// The display's scale: device pixels a logical pixel.
    #[serde(default)]
    pub display: f64,
    /// The ppi the window's picture is drawn at: 72 × `scale` × `display`, rounded as View
    /// rounds it.
    #[serde(default)]
    pub ppi: u32,
    /// The zoom of Fit, logical pixels a point; `None` while the page's boxes are not read or
    /// there is no surface.
    #[serde(default)]
    pub fit: Option<f64>,
    /// The deepest zoom, logical pixels a point.
    #[serde(default)]
    pub limit: f64,
    /// The zoom as a percent of the real size on the display, as View's zoom row shows it.
    #[serde(default)]
    pub percent: f64,
    /// The document shown: a number of its opening, the same in every window of it and never
    /// given to another opening in the session, by which a guest keeps what it holds per
    /// document.
    #[serde(default)]
    pub document: u64,
    /// (0.55) The angle the page is shown turned by, with the sides of the upright page; `None` where it
    /// stands upright. `device`, `stage` and `turn` are those of the page as it is shown, turned.
    #[serde(default)]
    pub tilt: Option<Tilted>,
}

/// (0.55) A page shown turned by an angle ([`Shows::tilt`]), after its `/Rotate` and before the view's
/// turn and mirror: what is shown is the box about the turned page, and that is [`Shows::stage`].
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Tilted {
    /// Degrees clockwise, −45 to 45, not 0.
    pub degrees: f64,
    /// The width and the height of the upright page, points.
    pub sides: [f64; 2],
}

impl Tilted {
    /// A direction on the upright page as it lies on the page as shown, both y down.
    fn turn(&self, [x, y]: [f64; 2]) -> [f64; 2] {
        let (sin, cos) = self.degrees.to_radians().sin_cos();
        [x * cos - y * sin, x * sin + y * cos]
    }
}

impl Shows {
    /// (0.55) The frame of the upright page, left, top, right and bottom: what a point of the page is
    /// tested by, held in and cut by, [`Shows::upright`] first. The `stage` where the page is upright.
    pub fn sheet(&self) -> [f64; 4] {
        match &self.tilt {
            Some(Tilted { sides: [w, h], .. }) => [0.0, 0.0, *w, *h],
            None => self.stage,
        }
    }

    /// (0.55) The map from the default user space into the frame of the upright page, [`Shows::sheet`]:
    /// what the sides of an area are read by. The `device` where the page is upright.
    pub fn page_device(&self) -> Option<[f64; 6]> {
        let device = self.device?;
        if self.tilt.is_none() {
            return Some(device);
        }
        let [a, b, c, d, e, f] = device;
        let back = |way| self.turned_back(way);
        let ([a, b], [c, d]) = (back([a, b]), back([c, d]));
        let [e, f] = self.upright([e, f]);
        Some([a, b, c, d, e, f])
    }

    /// (0.55) The point of the upright page's frame under a shown point: itself where the page is
    /// upright.
    pub fn upright(&self, s: [f64; 2]) -> [f64; 2] {
        let Some(tilt) = &self.tilt else {
            return s;
        };
        let ([x, y], [w, h]) = (self.middle(), tilt.sides);
        let [dx, dy] = self.turned_back([s[0] - x, s[1] - y]);
        [w / 2.0 + dx, h / 2.0 + dy]
    }

    /// (0.55) The shown point a point of the upright page's frame stands at: [`Shows::upright`] undone.
    pub fn tilted(&self, u: [f64; 2]) -> [f64; 2] {
        let Some(tilt) = &self.tilt else {
            return u;
        };
        let ([x, y], [w, h]) = (self.middle(), tilt.sides);
        let [dx, dy] = tilt.turn([u[0] - w / 2.0, u[1] - h / 2.0]);
        [x + dx, y + dy]
    }

    /// The middle of the stage, about which the page is turned.
    fn middle(&self) -> [f64; 2] {
        let [left, top, right, bottom] = self.stage;
        [(left + right) / 2.0, (top + bottom) / 2.0]
    }

    /// A direction of the page as shown, in the frame of the upright one.
    fn turned_back(&self, way: [f64; 2]) -> [f64; 2] {
        self.tilt.map_or(way, |tilt| {
            let degrees = -tilt.degrees;
            Tilted { degrees, ..tilt }.turn(way)
        })
    }

    /// The shown point under a point of the surface.
    pub fn shown(&self, at: [f64; 2]) -> [f64; 2] {
        shown_at(self.turn_back, self.scale, self.origin, at)
    }

    /// The point of the surface a shown point stands at.
    pub fn surface(&self, s: [f64; 2]) -> [f64; 2] {
        surface_at(self.turn, self.scale, self.origin, s)
    }
}

/// The shown point under a point `at` of the surface, by the view's `turn_back`, `scale` and
/// `origin` ([`Shows`]): View's own map, so an extension reads the pointer as View does.
pub fn shown_at(turn_back: [f64; 6], scale: f64, origin: [f64; 2], at: [f64; 2]) -> [f64; 2] {
    let s = [(at[0] - origin[0]) / scale, (at[1] - origin[1]) / scale];
    apply(turn_back, s)
}

/// The point of the surface a shown point `s` stands at, by the view's `turn`, `scale` and
/// `origin` ([`Shows`]): View's own map.
pub fn surface_at(turn: [f64; 6], scale: f64, origin: [f64; 2], s: [f64; 2]) -> [f64; 2] {
    let [x, y] = apply(turn, s);
    [origin[0] + x * scale, origin[1] + y * scale]
}

/// View to the guest. A window is named by its number.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Request {
    /// Run a command with its settings (a JSON object); answered by [`Response::Output`].
    Run {
        window: Option<u64>,
        command: String,
        settings: Value,
    },
    /// A pointer event for a tool; answered by [`Response::Reply`].
    Pointer {
        window: u64,
        tool: String,
        event: PointerEvent,
    },
    /// A key for a tool; answered by [`Response::Reply`].
    Key {
        window: u64,
        tool: String,
        event: KeyEvent,
    },
    /// The tool's pointer now; answered by [`Response::Shape`].
    Shape { window: u64, tool: String },
    /// The tool's marks now; answered by [`Response::Marks`].
    Overlay { window: u64, tool: String },
    /// The tool's options bar now; answered by [`Response::Content`].
    Options { window: u64, tool: String },
    /// The tool's exact point now; answered by [`Response::Aim`].
    Aim { window: u64, tool: String },
    /// (0.52) Whether a press where the pointer is now is the tool's, whatever else lies there: it would
    /// take hold of a thing small and seen, as the end of a line, or something begun goes on at every
    /// place, as a line between its two clicks. Answered by [`Response::Claims`]. Asked of a tool that
    /// declares [`ToolDecl::claims`], while an extension has the mouse in areas over the page
    /// ([`canvas::Canvas::areas`]): yes, and the area under the pointer gives way. It changes nothing.
    Claims { window: u64, tool: String },
    /// The window shows a new document; answered by [`Response::Done`]. `again`: it is the same file
    /// made anew ([`Effect::Remake`], [`Effect::RemakeFile`], [`Effect::AddFile`], [`Effect::RemoveFile`]),
    /// with as many pages and the page shown
    /// of the same size, or the same file with the other area of its pages shown, the whole media box
    /// or the crop box, where the page shown has another size as shown and [`Request::Frame`] comes
    /// next; or a version of the file that this program wrote itself, with as many pages and the page
    /// shown of the same size, whose bytes differ. Either way what the extension holds in the page's
    /// default user space still holds; what it holds in points of the page as shown, and what it read
    /// from the content of a page, is read again. (0.48) Of a document of pages the anchor of the page
    /// shown ([`Sheet::anchor`]) is the same too. Whatever `again` says, [`Query::About`] tells by now what
    /// the document shown from here on was described or made with. [`Request::Closed`] comes with the
    /// window alone, not where another document takes the place of one.
    Opened { window: u64, again: bool },
    /// The window shows another page; answered by [`Response::Done`].
    Page { window: u64 },
    /// The window's link with other windows changed: linked, linked otherwise, set to move alone or
    /// with the others again, or no longer linked; what it is now is told by [`Query::Linked`].
    /// Answered by [`Response::Done`].
    Linked { window: u64 },
    /// (0.38) The tabs of the window of the system that holds `window` changed: another is shown, or
    /// one came, went or moved; what they are now is told by [`Query::Tabs`]. Told once for each window
    /// of the system changed, after the whole change, with its document shown; a document opened in
    /// a window of its own, and a window closed with all its documents, are no such change. Answered
    /// by [`Response::Done`].
    Tabs { window: u64 },
    /// The window shows another stage of the page: a new frame, step or axes of the repeat
    /// (Simulate Seamless Print), the other area of the page, the whole media box or the crop box, or
    /// (0.55) another angle the page is turned by ([`Shows::tilt`]); answered by [`Response::Done`].
    Frame { window: u64 },
    /// The profiles the window's pictures go through are others: another one given by an extension
    /// stands for its document, or none any more ([`Effect::SimulationProfile`]), taken back by its
    /// giver or by the person, with View's own button; or (0.41) the
    /// person took or left the profiles embedded in objects
    /// ([`SimulationProfile::object_profiles`]). What they are now is told by
    /// [`Query::SimulationProfile`]. The news alone is no answer to a gift, for the second cause may
    /// come while one is being read: `given` and `reading` of the query tell that.
    /// Answered by [`Response::Done`]. Not sent for a profile carried over to the document made anew,
    /// read again or shown by the other area of its pages, nor for one laid on as a file opens
    /// ([`Effect::SimulationOnOpen`]): after [`Request::Opened`] it is asked anew.
    Simulation { window: u64 },
    /// The profile the extension gave as `name` is not taken, for `reason`; what stood before it
    /// stands. To the extension that gave it alone; answered by [`Response::Done`].
    SimulationRefused {
        window: u64,
        name: String,
        reason: ProfileRefused,
    },
    /// (0.37) The profile the extension gave as `name` for the files opened from then on
    /// ([`Effect::SimulationOnOpen`]) is not taken, for `reason`; what stood before it stands, with
    /// the files that one was for. Told once, to the extension that gave it alone; answered by
    /// [`Response::Done`]. It comes to no extension that does not give the effect: one whose `match`
    /// names every request needs an arm that answers `Done`, and no more.
    SimulationOnOpenRefused {
        name: String,
        reason: ProfileRefused,
    },
    /// The window is closed; answered by [`Response::Done`].
    Closed { window: u64 },
    /// The boxes beside what the tool found; answered by [`Response::Tags`].
    Tags { window: u64, tool: String },
    /// The box the tool keeps over the document; answered by [`Response::Popup`].
    Popup { window: u64, tool: String },
    /// (0.35) The menu of the thing the tool holds, asked as the menu key is pressed with the page
    /// in focus and at no other time; answered by [`Response::Menu`], none: it holds nothing, or the
    /// thing has no menu.
    Menu { window: u64, tool: String },
    /// The rows under the check's icon while it is on in the window; answered by
    /// [`Response::Contents`].
    CheckSettings { window: u64, check: String },
    /// The check's part of the status line; answered by [`Response::Text`].
    CheckStatus { window: u64, check: String },
    /// What the check sees and what it cannot; answered by [`Response::Note`].
    CheckNote { window: u64, check: String },
    /// What the check draws over the document; answered by [`Response::Marks`].
    CheckOverlay { window: u64, check: String },
    /// What a file dropped on a window runs while the check is on; answered by
    /// [`Response::Takes`], none: the file is opened.
    Takes { check: String, path: String },
    /// The extension's part of the window's composite in `field`, one it declared
    /// ([`Declaration::treats`]), so an extension owning two fields answers for each; answered by
    /// [`Response::Treatment`], a part of that field or none.
    Treatment { window: u64, field: Field },
    /// The marks it shows whatever the tool ([`Declaration::marks`]); answered by
    /// [`Response::Marks`].
    Marks { window: u64 },
    /// Its buttons for the comment chosen in the panel Comments ([`Declaration::comment_buttons`], 0.42);
    /// answered by [`Response::Contents`], each a [`Content::Button`]: anything else stops the
    /// extension. An empty list takes no room.
    ///
    /// Asked at every refresh while the panel shows a chosen comment, and never without one. So the
    /// answer is what is at hand: no file is read and no lock waited for in it. The buttons stand under
    /// the comment, before its replies, each on a line of its own, those of the extension registered
    /// first on top. A chosen reply is its comment.
    ///
    /// The request tells of the choice before any press: what a button needs of the comment goes into
    /// the settings of its `run`. A button that cannot act now is not `enabled` and says why in its
    /// `tip`.
    ///
    /// ```
    /// use ifpdf_view_extension::{Content, Invocation, Request, Response, Text};
    ///
    /// fn answer(request: Request) -> Response {
    ///     let Request::CommentButtons { comment, .. } = request else {
    ///         return Response::Done;
    ///     };
    ///     let beside = comment.beside.is_some();
    ///     Response::Contents(vec![Content::Button {
    ///         label: Text::Key("example-answer".to_string()),
    ///         run: Invocation {
    ///             id: "example.answer".to_string(),
    ///             settings: serde_json::json!({ "page": comment.page, "object": comment.object }),
    ///         },
    ///         enabled: !beside,
    ///         tip: beside.then(|| Text::Key("example-answer-beside".to_string())),
    ///     }])
    /// }
    /// # use ifpdf_view_extension::{ChosenComment, CommentFile};
    /// # let of = |object, beside| {
    /// #     let comment = ChosenComment { page: 3, name: None, object, beside };
    /// #     answer(Request::CommentButtons { window: 1, comment })
    /// # };
    /// # let enabled = |response| match response {
    /// #     Response::Contents(items) => match &items[..] {
    /// #         [Content::Button { enabled, tip, .. }] => (*enabled, tip.is_some()),
    /// #         other => panic!("{other:?}"),
    /// #     },
    /// #     other => panic!("{other:?}"),
    /// # };
    /// # assert_eq!(enabled(of(Some([412, 0]), None)), (true, false));
    /// # let file = CommentFile { path: Some("/jobs/box.xfdf".to_string()), place: 5 };
    /// # assert_eq!(enabled(of(None, Some(file))), (false, true));
    /// ```
    CommentButtons { window: u64, comment: ChosenComment },
    /// A panel's content; answered by [`Response::Content`]. (0.51) Where a window shows several files,
    /// a panel offered for one of them stays while another is in front, so this may be asked for a file
    /// whose own answer to [`Request::Offered`] is no: give what there is to say of it, or nothing.
    Panel { window: u64, panel: String },
    /// The rows `from` to `to` of the list `id` its panel just showed ([`Content::Rows`]), `to` not
    /// among them, `from` under `to` and both within the `count` just given; answered by
    /// [`Response::Rows`] or [`Response::KeyedRows`]. Asked at every refresh, so the answer is what is
    /// at hand, and no lock is waited for that a job holds for long.
    Rows {
        window: u64,
        panel: String,
        id: String,
        from: u32,
        to: u32,
    },
    /// Where the rows of `keys` are now in the list `id` its panel just showed (0.40), asked of a list
    /// that gives keys, and only when something in it has moved; answered by [`Response::RowsAt`], at
    /// once, as [`Request::Rows`].
    RowsAt {
        window: u64,
        panel: String,
        id: String,
        keys: Vec<u64>,
    },
    /// Whether `panel`, one it declared with [`PanelContext::Asked`], is offered in the window now;
    /// answered by [`Response::Offered`]. Asked often, so the answer is one it has at hand, and only
    /// where the panel would show: of a section the user keeps open, of a drawer for its button.
    Offered { window: u64, panel: String },
    /// What the panel's own window ([`PanelDecl::window`]) shows, at each refresh while it is open;
    /// answered by [`Response::Window`]. The panel's own content is asked by [`Request::Panel`] all
    /// the same: a note that it is in its window, and the button that brings it back.
    Window { window: u64, panel: String },
    /// The content of its tab `tab` of the Settings window ([`Declaration::settings_tabs`]);
    /// answered by [`Response::Content`], none: an empty tab. Asked at each round of the window
    /// while the tab shows, the end of a job a command of its own started among them. (0.36) Of a page
    /// at [`SettingsPlace::Color`]: asked while View's Color tab shows; a `List` of `Setting` alone,
    /// or none, as said there.
    ///
    /// The kinds for a tab, which the window acts on: `Setting`, `Label`, `Note`, `Warning`,
    /// `List`, `Part`, `Rule`, `Choice`, `Pick`, `Toggle`, `Button`, `Amount`, `Stepped`, `Entry`,
    /// and a `Row` of them with no run of its own. No other kind is for a tab, though one may be
    /// drawn. An `Entry` here has no `tabs`: a change of its rows waits until its list closes, and a
    /// press on one of them leaves it open.
    ///
    /// The values of `Choice`, `Pick`, `Toggle`, `Stepped`, `Entry`, `Note` and `Warning` change in
    /// place; any other change builds the tab anew, once nothing of it is pressed, open or half
    /// typed. So a button stays enabled and its command refuses: one disabled at the press takes no
    /// click. And a button's settings carry no value of a field, since they may be those from before
    /// the field's command: the button's own command reads the state that one left.
    SettingsTab { tab: String },
    /// What View's color picker shows for `command` with `settings` but the color: answered by
    /// [`Response::Reply`] with [`Reply::Pick`], or with [`Reply::Ignored`] where the command
    /// takes no color or its mark is not there.
    Pick { command: String, settings: Value },
    /// An area reading asked by [`Query::Reading`] has ended; answered by [`Response::Done`].
    Read { window: u64 },
    /// The finder's next piece of the frame held (left, top, right, bottom, points of the page as
    /// shown), or of the page when `frame` is none; answered by [`Response::Plan`], none when it
    /// is done, or, where the frame has something to show already, by [`Response::PlanShowing`].
    /// Between two commands of the extension a piece is read once: planned again it is found as
    /// [`Output::Again`], and the next is asked for at once.
    Plan {
        window: u64,
        finder: String,
        #[serde(default)]
        frame: Option<[f64; 4]>,
    },
    /// A piece the extension reads, its plates rendered by View, on an instance of its own made for
    /// the job; answered by [`Response::Output`]. Its [`Reach`] answers [`Query::Canceled`] alone.
    Work {
        finder: String,
        piece: Piece,
        plates: Vec<Plate>,
    },
    /// A piece's output handed back ([`Output`]): the extension's own, or what View read of the
    /// codes in a frame; answered by [`Response::Done`], or, of a piece of the frame held, by
    /// [`Response::Showing`].
    Found {
        window: u64,
        finder: String,
        piece: Piece,
        output: Output,
    },
    /// Which of its tool's declared reads ([`ToolDecl::reads`]) the extension wants now, its tool
    /// in hand in the window: View keeps ready only those, so a read that waits on a setting of
    /// the tool's (the Size Gauge's edges on its catch) is not made while the setting is off.
    /// Answered by [`Response::Reads`]; a read outside the tool's declaration stops the
    /// extension, and an extension that fails the request has its declared reads kept.
    Reads { window: u64 },
    /// The extension's tool `tool` was picked in the window, by itself or by its section opening,
    /// with a document shown there ("Whole page at once" of a section reads the page then);
    /// answered by [`Response::Done`]. Its finders plan their pieces of the page shown again
    /// after it, as after one of its commands.
    Shown { window: u64, tool: String },
    /// Whether `command`, one of its own it named in [`Declaration::checked`], is checked in the
    /// window's menu; answered by [`Response::Checked`].
    Checked { window: u64, command: String },
    /// A switch's palette entry and rows in the window's Quality Control section, `switch` one it
    /// declared ([`Declaration::switches`]); answered by [`Response::Switch`].
    Switch { window: u64, switch: String },
    /// A switch's part of the window's status line; answered by [`Response::Note`], none while
    /// it has none.
    SwitchStatus { window: u64, switch: String },
    /// A mode's own line of the options bar, behind its title, `mode` the window's and one it
    /// declared ([`Declaration::modes`]): asked while its part of [`Field::Outlines`] is shown;
    /// answered by [`Response::Contents`].
    ModeOptions { window: u64, mode: String },
    /// The sizes it gives the Size Gauge ([`Declaration::sizes`]); answered by
    /// [`Response::Sizes`]. Of the queries it may ask [`Query::Settings`], [`Query::Unit`] and
    /// [`Query::Language`] alone, so that no two extensions wait for each other: another stops it.
    Sizes,
    /// A command of the Size Gauge's took the given size `id`, of whichever extension, or none, for
    /// the one in effect in the window: within that command's run, so what it saves is kept.
    /// Answered by [`Response::Done`].
    SizeTaken { window: u64, id: Option<String> },
    /// The field for the opacity of `ink` in its window ([`Declaration::opacity`]), `percent` what
    /// the ink has, 0 to 100.
    ///
    ///
    ///
    ///
    InkOpacity {
        window: u64,
        ink: String,
        percent: u8,
    },
    /// The field for the opacity `method` brings its inks ([`Declaration::opacity`]), in its row of
    /// the list of printing methods in Settings; `method` as View's commands take it, the id of a
    /// method of View's (`flexo`) or the name of another. `percent` is what it brings, or 50, which
    /// Semi-opaque begins with: 1 to 99. Answered as [`Request::InkOpacity`] is, and what is out of
    /// place there is here, but for [`Response::Done`]: it means no field, so an extension that does
    /// not know this request goes on. View takes the amount's `run`, its `key` and the steps, not its
    /// `tip`: choosing Semi-opaque runs `run` with `percent` at `key`, a number typed or stepped to
    /// runs it with that number, always 1 to 99. Asked for every row each time the tab is made, as
    /// [`Request::SettingsTab`] is, so answer at once.
    MethodOpacity { method: String, percent: u8 },
    /// What the file of `length` bytes holds, `format` one the extension declared
    /// ([`Declaration::formats`]): the first request to an instance made for one open file, once,
    /// its bytes by [`Reach::read`]; answered by [`Response::Described`]. (0.48) It comes again to an
    /// instance that stands, where the document is described anew by another answer, or with a file
    /// added or taken away; what the instance holds of the files it may keep.
    Describe {
        format: String,
        length: u64,
        /// (0.48) What the last [`Effect::RemakeFile`] of the document gave, after a reload and a file
        /// added or taken away too; none at an opening.
        answer: Option<Value>,
    },
    /// Draw `region` (left, top, right, bottom, pixels from the page's top left corner, y down) of
    /// the page `page` (from 1) of the file described, at `ppi`: the page's raster is each side ×
    /// ppi / 72, rounded, at least 1, and a sample the mean ink over its pixel, 0 none, 255 full.
    /// Every ink of the page is handed over by [`Reach::plate`]; answered by [`Response::Done`].
    /// `inks` is how many inks the file described has, as View holds them: the call's time grows
    /// with them and with the pixels of `region`.
    ///
    /// (0.55) `turn`: the page is turned by so many degrees clockwise, −45 to 45, 0 for an upright one;
    /// another number comes to a format that says [`FormatDecl::turns`] alone. The raster then is that
    /// of the box about the turned page, `region` is in its pixels, and a sample past the page's edge is
    /// 0. With s and c the sine and the cosine of `turn`, and w and h the page's sides in points:
    ///
    /// - the box is w·c + h·|s| wide and w·|s| + h·c high, each × ppi / 72, rounded, at least 1;
    /// - the point (x, y) of the page, points from its top left corner, y down, lies at
    ///   (x·c − y·s + max(h·s, 0), x·s + y·c + max(−w·s, 0)) from the top left corner of the box, which
    ///   is that of the raster: × ppi / 72, it is the place in pixels.
    Draw {
        format: String,
        page: usize,
        ppi: u32,
        region: [u32; 4],
        inks: usize,
        #[serde(default)]
        turn: f64,
    },
    /// Whether the extension takes this file, which has a PDF's header: to a format with
    /// [`Gives::Pdf`]'s `from_pdf` alone. Answered by [`Response::TakesPdf`] within 2 seconds.
    TakesPdf { format: String, length: u64 },
    /// Make the PDF of the file, its bytes given by [`Reach::give`]: to a format with [`Gives::Pdf`].
    /// Answered by [`Response::Made`].
    ///
    /// `answer`: what the last [`Effect::RemakeFile`] of the window's document gave, as it was given;
    /// none at an opening. View keeps it with the open document, and gives it to every later making
    /// of that document by the same format, the new version of its file among them.
    Make {
        format: String,
        length: u64,
        answer: Option<Value>,
    },
    /// What the question about the window's document shows for `draft`, what the person has chosen in
    /// it so far, none at first; `about` is what [`Response::Made`] gave. Answered by
    /// [`Response::Question`], none: nothing is asked any more. It changes nothing: any number of
    /// windows ask at once, and the draft is View's.
    Question { about: Value, draft: Option<Draft> },
}

/// The guest's answer to a request.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Response {
    /// A command's output, a JSON object.
    Output(Value),
    Reply(Reply),
    Shape(PointerShape),
    Marks(Vec<Mark>),
    Content(Option<Content>),
    /// The rows asked by [`Request::Rows`], in order, each a [`Content::Row`]. `None`, or an answer
    /// shorter than asked: that row is late, its place empty, and it is asked again.
    Rows(Vec<Option<Content>>),
    /// In place of [`Response::Rows`], of a list whose rows have lasting keys (0.40): the rows asked by
    /// [`Request::Rows`], in order.
    KeyedRows(Vec<KeyedRow>),
    /// Of [`Request::RowsAt`]: the index of each key now, in their order; none: the row is gone.
    RowsAt(Vec<Option<u32>>),
    Aim(Aim),
    /// Of [`Request::Claims`].
    Claims(bool),
    Done,
    /// Of [`Request::Found`]: taken, and the frame held has something to show already. Of a
    /// piece of a page's search it means [`Response::Done`].
    ///
    /// From then until the frame's reading ends or begins anew (another frame, layers or inks) the
    /// frame's pop-ups are the extension's own tags ([`Request::Tags`]), in place of nothing or
    /// View's words for a reading, asked after each piece taken and after each command of the
    /// extension's; a later [`Response::Done`] does not take that back. View adds no words of its
    /// own to them: an extension that says that the reading goes on reads its state, lateness and
    /// percent ([`Query::Held`]) and says it in its rows or its status line. It is asked once more
    /// when the reading becomes late ([`Held::late`]). A box keeps its place while its thing keeps
    /// its corners; one that gets smaller stays at its thing, and another language of the interface
    /// places the boxes anew.
    ///
    /// A failure after it keeps the extension's tags: **it is the extension's duty to learn of the
    /// failure from [`Query::Held`]** (its state and [`Held::failed`]) **and to say it itself**, as
    /// View then shows no words of its own, unless the extension gives no tags any more (stopped,
    /// switched off). Stop Drawing (the command `view.draw.stop`) is such a failure, its key
    /// `frame.stopped`: what is shown stays, and the rest is not read. Escape with the frame's tool
    /// in the hand still clears the frame, its pop-ups with it.
    Showing,
    Tags(Vec<Tag>),
    Popup(Option<Popup>),
    Menu(Option<ThingMenu>),
    Contents(Vec<Content>),
    Text(Text),
    Note(Option<Text>),
    Takes(Option<Invocation>),
    Treatment(Option<Treatment>),
    /// Of [`Request::Plan`]: the next piece. The answer to a piece found as [`Output::Again`] is
    /// another piece, or none: the same one planned once more ends the search, or the frame, as
    /// read.
    Plan(Option<Piece>),
    /// Of [`Request::Plan`] of the frame held: the next piece, as [`Response::Plan`], and the frame
    /// has something to show already, as [`Response::Showing`] says it of a piece found: its
    /// pop-ups are the extension's own from now, before the piece is read, and while the frame
    /// waits for the memory too. With no piece the frame shows and is read. Of a page it means
    /// [`Response::Plan`].
    ///
    /// The extension is asked for its tags when the frame begins to show by it. A later one asks
    /// for nothing more, as a plan counts as a request that changes nothing: what the extension
    /// learned at it shows at the latest after the next piece.
    PlanShowing(Option<Piece>),
    /// A command's output, a JSON object, with what View does after it ([`Effect`]).
    Ran {
        output: Value,
        effects: Vec<Effect>,
    },
    /// The reads wanted now, of those the tool declared ([`Request::Reads`]).
    Reads(Vec<Read>),
    /// The sizes given ([`Request::Sizes`]).
    Sizes(SizeTable),
    /// Whether the command asked is checked in the window's menu.
    Checked(bool),
    /// Whether the panel asked is offered ([`Request::Offered`]).
    Offered(bool),
    /// What the panel's own window shows ([`Request::Window`]): a built-in extension's or a module's.
    Window(Box<WindowContent>),
    /// A switch's palette entry and rows; none while the window shows no entry of it.
    Switch(Option<SwitchPart>),
    /// What the file holds ([`Request::Describe`]).
    Described(Described),
    /// What a job of a [`Reader::Native`] piece read: a built-in extension's alone.
    Native(Native),
    /// Of [`Request::TakesPdf`]. `true`: View asks for [`Request::Make`]. `false`: View opens the file
    /// as the PDF it is.
    TakesPdf(bool),
    /// Of [`Request::Make`]: the PDF is given whole. What the person should know of it, shown by
    /// level, each level in the order given ([`Level`]).
    ///
    /// `about`: the extension asks about this file ([`Request::Question`]). Its own JSON, at most
    /// [`ABOUT_MAX`], which View does not read; none where it asks nothing.
    Made {
        remarks: Vec<Remark>,
        about: Option<Value>,
    },
    /// Of [`Request::Question`].
    Question(Option<FileQuestion>),
}

/// The most bytes of JSON an `about` of [`Response::Made`] and an answer of [`Effect::RemakeFile`]
/// have.
pub const ABOUT_MAX: usize = 4 << 10;
/// (0.48) The same of [`Sheets::about`] and of an answer about a document of pages: many files, each
/// with its place and its numbers.
pub const SHEETS_ABOUT_MAX: usize = 64 << 10;

/// The most choices of a [`FileQuestion`].
pub const CHOICES_MAX: usize = 20;

/// What the person has chosen in the question about a file and OK has not run yet.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Draft {
    /// The place among [`FileQuestion::choices`].
    pub chosen: usize,
    /// The number, where the question has one ([`FileQuestion::number`]).
    pub number: Option<f64>,
}

/// The question about a file ([`Request::Question`]): its window from top to bottom.
///
/// View checks it: at most [`CHOICES_MAX`] choices, `chosen` one of them, the numbers finite and in
/// order, `run` a command of the extension's own. Anything else stops the extension.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileQuestion {
    pub title: Text,
    /// Under the title, in gray.
    pub note: Option<Text>,
    pub choices: Vec<FileChoice>,
    /// The choice that stands selected, by the draft where there is one.
    pub chosen: usize,
    pub number: Option<FileNumber>,
    /// Why what stands chosen cannot be: a line over OK, which then does nothing.
    pub refused: Option<Text>,
    /// What OK runs; none with `refused` set.
    pub run: Option<Invocation>,
}

/// A row of a [`FileQuestion`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileChoice {
    pub label: Text,
    /// What comes of it, in gray at the row's end.
    pub result: Option<Text>,
}

/// The number of a [`FileQuestion`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileNumber {
    pub label: Text,
    /// By the draft where there is one.
    pub value: f64,
    pub decimals: u8,
    /// The least and the greatest taken.
    pub range: [f64; 2],
    /// What the "i" beside it says.
    pub about: Option<Text>,
}

/// How much a remark matters to the person.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    /// Good to know: in Messages alone.
    #[default]
    Note,
    /// Something to check: a yellow triangle at the page and a word in the status line.
    Warning,
    /// What is shown is wrong or may print wrong: a red triangle at the page and a word in the
    /// status line, as long as the document is open.
    Error,
}

/// What the person should know of a made PDF ([`Response::Made`]). An error is no failure: the
/// document opens.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Remark {
    #[serde(default)]
    pub level: Level,
    pub text: Text,
    /// Where the objects the remark is about stand, the main one first; none: no place is known.
    /// One place for each object, not one box around several; the order is kept. Of an error or a
    /// warning alone: those of a [`Level::Note`] are not used. View takes the first
    /// [`PLACES_MAX`] and tells of more with a plus, "100+ places", so give them all or stop at one
    /// more than that; of those taken it drops a page the PDF has not and a rectangle with no point
    /// in the page's crop box, and the rest of the remark stays.
    #[serde(default)]
    pub places: Vec<PageRect>,
    /// A press on its row opens the question about the file ([`Request::Question`]), in place of
    /// showing a place; nothing where the making gave no `about`.
    #[serde(default)]
    pub asks: bool,
}

/// The most places of one remark View keeps.
pub const PLACES_MAX: usize = 100;

/// A rectangle on a page of the made PDF.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageRect {
    /// From 1, in the made PDF, whatever the source calls the page.
    pub page: usize,
    /// Left, bottom, right, top in the page's default user space (ISO 32000-2, 8.3.2.3), as in
    /// [`Effect::Show`]: not turned by `/Rotate`, not multiplied by `/UserUnit`, not counted from
    /// the crop box. Corners in any order are put right; one with no width or no height is good, a
    /// line or a point. Each a finite number: one that is not is for the extension to leave out,
    /// for JSON has none and it breaks an outside extension's whole answer.
    pub rect: [f64; 4],
}

/// A note.
impl From<Text> for Remark {
    fn from(text: Text) -> Remark {
        Remark {
            level: Level::default(),
            text,
            places: Vec::new(),
            asks: false,
        }
    }
}

/// What a command asks View to do once it has run, in the window it ran in.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Effect {
    /// Hand an address to the system's browser: a built-in extension's alone, an `https` address
    /// from its own code (an outside extension has no network, and is stopped for asking).
    Browse { address: String },
    /// Run a command of View's: a built-in extension's alone, and only a command View lets a guest
    /// run (`view.boxes`, `view.link`, `view.unlink`); an outside extension asking, a command off that list or settings its
    /// schema refuses stop the guest.
    Run { command: Invocation },
    /// Give a text to the clipboard: a built-in extension's alone (an outside one is stopped for
    /// asking).
    Copy { text: String },
    /// Go to page `page` (from 1) and bring `rect` into view (left, bottom, right, top, the page's
    /// default user space), one step of the history. View moves the page as little as shows the
    /// place, and never nearer: whole in the window, however small, it stays where it is; else it goes
    /// to the middle, the zoom unmoved but for a place larger than the window, brought farther. A
    /// frame of View's own, never too small to be seen, blinks round it and goes; the lasting mark is
    /// the extension's. A double click on the row that ran the command brings the place nearer, the
    /// command not run again. The extension's own tool `tool` is picked first where another is in hand,
    /// with no reading asked by it ([`Request::Shown`] is not sent). A built-in extension's alone; a
    /// page the document has not, or a tool not its own, stops the guest.
    Show {
        page: usize,
        rect: [f64; 4],
        tool: Option<String>,
    },
    /// Put the extension's own check `check` on in the window, in place of another, the hand
    /// unmoved; already on, nothing changes. A built-in extension's alone; a check not its own
    /// stops the guest.
    Check { check: String },
    /// The given size `id`, or none, is the one in effect in the window: told to each extension that
    /// gives sizes ([`Request::SizeTaken`]). An outside extension is stopped for asking.
    SizeTaken { id: Option<String> },
    /// Give `ink` of the window the opacity `percent`, 1 to 99, or with none the value its source
    /// gives it. Of the extension that declared [`Declaration::opacity`] alone; another number, or
    /// another extension asking, stops the one that asks. An ink the window does not list is the
    /// failure `ink.unknown`.
    Opacity { ink: String, percent: Option<u8> },
    /// Let `method`, named as in [`Request::MethodOpacity`], bring its inks the opacity `percent`,
    /// 1 to 99, in the application's settings: for every window, and after the next start. Of the
    /// extension that declared [`Declaration::opacity`] alone; another number, or another extension
    /// asking, stops the one that asks. A name the list does not have becomes a method of the user's
    /// own; an empty name and `Unknown` change nothing. Another kind takes the percent away
    /// (`app.method.kind`, View's own command); no effect does.
    MethodOpacity { method: String, percent: u8 },
    /// Make the documents of the extension's formats that windows show or open anew from their files,
    /// by its settings as the command left them. A window keeps its place and all that was set in it
    /// where the new document has as many pages and the page shown is of the same size. Of an extension
    /// that declares a format with [`Gives::Pdf`] alone; any other that asks is stopped.
    ///
    /// The layers must keep their order and their object ids whatever the settings: the person's
    /// choice of layers is moved by them.
    ///
    /// A window that opens a file for the first time begins again where one of the formats names the
    /// extension of the file. A file that only its leading bytes tell ([`FormatDecl::starts`]) is not
    /// known yet: it shows by the settings its opening began with.
    Remake,
    /// Make the document of the window the command ran in anew from its file, by `answer`, and no
    /// other, the same file in another window neither: [`Request::Make`] has it from then on, as long
    /// as the document is open. At most [`ABOUT_MAX`]. Nothing where the window opens another file.
    /// Of an extension that declares a format with [`Gives::Pdf`] or, (0.48), [`Gives::Pages`] alone; any
    /// other that asks is stopped, and so is one that gives a longer answer.
    ///
    /// (0.48) A document of pages is described anew by `answer` ([`Request::Describe`]), at most
    /// [`SHEETS_ABOUT_MAX`]: no file is read, and the instances that stand are asked. The picture shown
    /// stays until the new one is whole, its anchor ([`Sheet::anchor`]) where it was on the screen; the
    /// size of the pages may change.
    /// While the window shows a PDF the extension made, [`ABOUT_MAX`] holds, though another file opens.
    RemakeFile { answer: Value },
    /// (0.48) Ask the person for one more file for the window's document, by the system's dialog, of the
    /// format's endings, from any folder. View adds what was picked ([`Neighbor::added`]) and describes
    /// the document anew; the extension is told its name and no path. Of an extension that declares a
    /// format with [`Gives::Pages`] alone; any other that asks is stopped. Nothing where the window's
    /// document is not of it.
    AddFile,
    /// (0.48) Take an added file away, by its number, and describe the document anew. As
    /// [`Effect::AddFile`]; nothing where no added file has the number.
    RemoveFile { file: u32 },
    /// Show the document of the window the command ran in through the CMYK profile `given`, as if
    /// its output intent had it, in place of the file's own; none: the file's again, not the one
    /// given for the files opened ([`Effect::SimulationOnOpen`]). The file is not changed, and the
    /// ink values of its `DeviceCMYK` and spot colors are not. (0.43) One of five to seven inks is
    /// taken too, for the picture alone ([`SimulationProfile::picture_alone`]): every ink value stays
    /// that by the file's own. View reads it in a job, the page unmoved; in force, it brings
    /// [`Request::Simulation`], not taken, [`Request::SimulationRefused`]. The first has another
    /// cause too, so it alone is no answer: `given` and `reading` of [`Query::SimulationProfile`] tell
    /// whether the profile is in force or still being read. The one in force given again by the same extension, with the same bytes and
    /// name, brings no news: that it is read is told by `reading`. One given while
    /// another is read takes its place, and that one is told no more. It stands while the document
    /// is in the window, the document made anew, read again after a change of its file or shown by
    /// the other area of its pages among them, and until any extension gives another: only the one
    /// that gave it takes it back, or the person, by View's own button, which is the same as
    /// `given: None` of the giver; and under it lies the file's. It goes with the extension
    /// switched off or stopped. A built-in extension's alone (an outside one is stopped for
    /// asking), and without JSON, for the bytes.
    #[serde(skip)]
    SimulationProfile { given: Option<ProfileFile> },
    /// (0.37) Show the files opened from then on, those of `files`, through the CMYK profile `given`,
    /// or (0.43) one of five to seven inks, as [`Effect::SimulationProfile`] takes it, each from its
    /// first picture on; none: take it back. Of no window: a command run in none gives
    /// it too.
    ///
    /// Opened is what a person opens in any window: a file, the one already shown opened again, a
    /// document of a host program, a file opened again after an update of the program; and what
    /// counts is the moment the document comes into the window. Not opened is what comes in for the
    /// document a window shows: that one made anew, read again after a change of its file, written by
    /// this program, or saved as a copy the window goes over to. Such a window keeps the profile it
    /// has, or none, and so does every window that shows a document as the profile is given, replaced
    /// or taken back.
    ///
    /// Laid on, it is the window's as one given by [`Effect::SimulationProfile`] is, of the same
    /// extension. That it was laid on brings no news: [`Query::SimulationProfile`] after
    /// [`Request::Opened`] tells it, by `given`.
    ///
    /// `files` is asked of each file once, as it opens. To change it, give the same profile again with
    /// the other value; with none given it is not read.
    ///
    /// One profile stands for all of View, the last one given by any extension; only the one that gave
    /// it takes it back, and it goes with that extension switched off or stopped. View reads it in a
    /// job, and a file opened meanwhile waits for it where it may be for that file. Taken, it brings no
    /// news; refused, [`Request::SimulationOnOpenRefused`]. One given while another is read takes its
    /// place, and that one is told no more.
    ///
    /// View stores nothing of it: the extension keeps the person's choice and brings it back whenever
    /// it is switched on, at the start of the program too. Its attendant asks at `News::On`, in that
    /// very call, for a command of the extension's own by `WindowRequest::Run` with no window, and the
    /// command answers with this effect and the bytes. Then it is there for the first file too: the
    /// files wait for that news. One given later is too late for the files open by then.
    ///
    /// A built-in extension's alone (an outside one is stopped for asking), and without JSON, for the
    /// bytes.
    #[serde(skip)]
    SimulationOnOpen {
        given: Option<ProfileFile>,
        files: OpenedFiles,
    },
    /// (0.39) Draw `page`, from 1, of the document of the window the command ran in without some of
    /// its objects, so that what lies under them shows; the file is not changed. View says in the
    /// status line that a part of the page is hidden, and shows nothing else of it.
    ///
    /// `document` is [`Shows::document`] of the document the names were read of: one the window shows
    /// no more is dropped without a word, for the names of one version name other objects in the next.
    /// A page the document has not stops the extension.
    ///
    /// `paints` holds `ifpdf_content::PaintNames`, the names of the paints left out, of the very
    /// revision of the engine View is built with; any other value stops the extension. None, or an
    /// empty set, takes back what this extension gave. The names come from a walk of the page with the
    /// settings of the drawing, as `ifpdf_content::PaintName` tells: a walk with others misses paints
    /// that are drawn. A name takes a whole operator: the fill and the stroke of one, all that a `Do`
    /// draws. A name that no paint of the page has does nothing, but View says that a part is hidden as
    /// long as a set stands that is not empty: an extension that hides nothing gives none.
    ///
    /// Each page of each window has a set of its own, which stands while other pages are shown. One
    /// given takes the place of the one there, of any extension; only the one that gave it takes it
    /// back. It goes with the document: another one opened, a new version of the file read, the
    /// document made anew or written by this program, the other area of its pages shown
    /// ([`Request::Opened`] each time); with the window; and with the extension switched off or
    /// stopped. Layers, profiles and tools changed leave it. It is stored nowhere.
    /// [`Query::LeftOut`] gives back the value while it stands.
    ///
    /// By the page without those objects go: the picture at every zoom, its separations, the readings
    /// at a point and over an area ([`Query::Reading`]), Total Ink Coverage and every other mark made
    /// from the plates shown, [`Query::Edge`], [`Query::Snap`], [`Query::Letter`] and the outlines of
    /// Wireframe. An ink that has nothing left stays in the list, at zero. By the file, whatever is
    /// hidden, go: Messages, a finder and its passes, the die's outline, the file information and the
    /// pages in small.
    ///
    /// A set changed costs one walk of the page and one drawing, for one name or for a thousand. Build
    /// it once and give it, and ask [`Query::LeftOut`] for it, rather than build it at each question.
    /// An extension with a walk of its own that leaves the same paints out drops the numbers of objects
    /// it holds at each change of the set: they are counted among the objects left.
    ///
    /// A native extension's alone (an outside one is stopped for asking), and without JSON, for the
    /// value.
    #[serde(skip)]
    LeftOut {
        document: u64,
        page: usize,
        paints: Option<Native>,
    },
}

/// (0.37) The files opened that a profile given for them is laid on
/// ([`Effect::SimulationOnOpen`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum OpenedFiles {
    /// Every one, in place of its own profile too.
    Every,
    /// Only one whose own profile View does not use: without the given one it shows
    /// [`Simulation::BuiltIn`], for any reason, a file that is not a PDF too. One that shows
    /// [`Simulation::Own`] keeps its own.
    WithoutOwn,
}

/// An ICC profile as [`Effect::SimulationProfile`] and [`Effect::SimulationOnOpen`] give it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProfileFile {
    /// What View calls it on the screen: trimmed and cut to 200 characters; the profile's own
    /// description in place of an empty one.
    pub name: String,
    pub icc: Arc<[u8]>,
}

/// The guest to View, during a call.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Query {
    /// What the window shows; answered by [`Answer::Shows`], `None` with no document.
    Shows { window: u64 },
    /// The windows linked with the window; answered by [`Answer::Linked`], `None` where it is not
    /// linked.
    Linked { window: u64 },
    /// (0.38) The documents that stand as tabs in the window of the system that holds `window`;
    /// answered by [`Answer::Tabs`].
    Tabs { window: u64 },
    /// The application's unit of lengths; answered by [`Answer::Unit`].
    Unit,
    /// The tool in hand in the window; answered by [`Answer::Tool`].
    Tool { window: u64 },
    /// The hint of the deeper zoom for `tool` (its switch, its key), `key` its message when it
    /// is off; answered by [`Answer::Text`].
    Hint { tool: String, key: String },
    /// What the extension asks about the window's document, as [`Response::Made`] gave it, where the
    /// document is one it made; answered by [`Answer::About`]. None for a document it asks nothing
    /// about, and while the window opens another file: a command learns by it what it runs for.
    /// (0.48) Of a document of pages its reader described, [`Sheets::about`]; while it is described anew
    /// or reloaded, that of the document still shown. It is there when [`Request::Opened`] is heard.
    About { window: u64 },
    /// (0.48) The files beside the opened one that have the format's endings, and those the person
    /// added; the opened one is always among them. In [`Request::Describe`], and in [`Request::Draw`] as
    /// it was answered there. Answered by [`Answer::FilesBeside`].
    FilesBeside,
    /// (0.48) The file of exactly this name in the folder of the opened one, whatever its ending; a plain
    /// name alone. In [`Request::Make`] alone. Answered by [`Answer::FileBeside`].
    FileNamed { name: String },
    /// (0.48) What stands under a number of [`Query::FilesBeside`]; of 0 the version that was read. In
    /// [`Request::Describe`], and in [`Request::Draw`] as it was answered there. Answered by
    /// [`Answer::FileBeside`].
    FileOf { file: u32 },
    /// The extension's own settings; answered by [`Answer::Settings`], `null` when none. In
    /// [`Request::TakesPdf`] and [`Request::Make`] as they stood when the opening began.
    Settings,
    /// Keep the extension's own settings (at most 64 KiB of JSON); only during a command's run.
    Save { settings: Value },
    /// Draw the window again.
    Redraw { window: u64 },
    /// The inks the window shows; answered by [`Answer::Inks`].
    Inks { window: u64 },
    /// The plates' values at a point or over an area of the window's page; answered by
    /// [`Answer::Reading`]. An area is read in a job of View's, its end told by [`Request::Read`].
    Reading { window: u64, at: ReadAt },
    /// The edge across a line at `along` degrees through `at` (shown points): the artwork's, the
    /// page's or that of a box shown; answered by [`Answer::Edge`]. The artwork's edges ask
    /// [`Read::Geometry`]; without it the page's edge and boxes answer alone. In a move the answer
    /// may be none or the last place, and the same move then comes once more.
    Edge {
        window: u64,
        at: [f64; 2],
        along: f64,
    },
    /// The place an end of a measure snaps to near `at` (shown points): an end, a corner or a
    /// crossing of the lines of the page within 6 logical pixels; where there is none, or a line
    /// is over 3 nearer, the nearest place on a line within the same 6. A stroke counts by its
    /// middle, one wider than 12 by its sides too, but for the tip of a sharp corner; the page's
    /// edge and its boxes shown are among the lines. With `along`, on the line through `at` at
    /// that many degrees alone, as [`Query::Edge`]'s. Answered by [`Answer::Snap`]. The artwork's
    /// lines ask [`Read::Geometry`]; without it the page's edge and boxes answer alone.
    /// The answer is in the shown points of `at`, with what is there; `None` says that nothing is near to snap to, and
    /// is no refusal. In a move the answer may be none or the last place, and the same move then
    /// comes once more.
    Snap {
        window: u64,
        at: [f64; 2],
        along: Option<f64>,
    },
    /// The live text under `at` (shown points); answered by [`Answer::Letter`]. Asks
    /// [`Read::Letters`].
    Letter { window: u64, at: [f64; 2] },
    /// Whether the picture the window shows carries its present treatment; answered by
    /// [`Answer::Checked`].
    Checked { window: u64 },
    /// The file information of the window's document, as the Document and Fonts sections read
    /// it; answered by [`Answer::Info`], `None` with no document.
    Info { window: u64 },
    /// The press: the minimum dot and the curve read from a file; answered by [`Answer::Press`].
    Press,
    /// The frame and copies of the window's repeat; answered by [`Answer::Stage`].
    Stage { window: u64 },
    /// The die an ink paints on the window's page (a repeat by ink); answered by [`Answer::Die`],
    /// `None` with no document.
    Die { window: u64, ink: String },
    /// Whether the job is canceled: the one query of [`Request::Work`]; answered by
    /// [`Answer::Canceled`].
    Canceled,
    /// The window's Inkspector as View holds it ([`Meter`]); answered by [`Answer::Meter`],
    /// `None` with no such window.
    Meter { window: u64 },
    /// The boxes of the window's page as View reads them ([`PageBoxes`]); answered by
    /// [`Answer::Boxes`], `None` with no document or while they are not read.
    Boxes { window: u64 },
    /// The name of the window's document as View shows it (the Document section's file line);
    /// answered by [`Answer::Name`], `None` with no document.
    Name { window: u64 },
    /// The print the picture the window shows carries over its whole visible region, the present
    /// one or an older one; answered by [`Answer::Printed`], `None` while the picture holds no
    /// print, is of other layers or does not cover the region.
    Printed { window: u64 },
    /// The ways View draws the window's inks apart by for a shift of `microns` (at most 10 mm), as
    /// [`Shift`] has them drawn; answered by [`Answer::Ways`], `None` with no document.
    Ways { window: u64, microns: u32 },
    /// What Simulate Seamless Print's settings make of the window's page, as View computes it
    /// ([`RepeatEffect`]); answered by [`Answer::Repeat`], `None` before a page is shown.
    Repeat { window: u64 },
    /// The window's choice of the file's layers; answered by [`Answer::Layers`], `None` with no
    /// such window.
    Layers { window: u64 },
    /// The frame the window holds for one of the extension's finders ([`Held`]); answered by
    /// [`Answer::Held`], `None` where it holds none of that finder's.
    Held { window: u64, finder: String },
    /// The interface's language, `en` or `ru`; answered by [`Answer::Language`].
    Language,
    /// The sizes the other extensions give ([`Declaration::sizes`]), those on, in the order they
    /// registered; answered by [`Answer::Sizes`]. An outside extension is stopped for asking.
    Sizes,
    /// How far the pass of one of the extension's finders is ([`Reader::Pass`]) over the pages of
    /// the window's document, under the layers it shows; answered by [`Answer::Pass`], of no pages
    /// where none is begun. An outside extension is stopped for asking.
    Pass { window: u64, finder: String },
    /// The pixels of a page of the window's document (from 1) at `ppi`; answered by
    /// [`Answer::Raster`], `None` where it has no such page. An outside extension is stopped for
    /// asking.
    Raster { window: u64, page: usize, ppi: u32 },
    /// The window's mode, how it shows its page; answered by [`Answer::Mode`]: the mode's id as
    /// its extension declared it ([`Declaration::modes`]), `view.preview` while the page shows as
    /// it prints, `None` with no such window.
    Mode { window: u64 },
    /// Which long lists of the file information the window shows whole (View's command
    /// `view.info.whole`); answered by [`Answer::Whole`], none whole for a window that does not
    /// exist.
    Whole { window: u64 },
    /// The profile the window's document is shown through, and whose it is; answered by
    /// [`Answer::SimulationProfile`], `None` with no document.
    SimulationProfile { window: u64 },
    /// (0.39) What the asking extension left out of `page`, from 1, of the window
    /// ([`Effect::LeftOut`]): the very value it gave, while it stands; answered by
    /// [`Answer::LeftOut`]. None where another extension's stands there, or none. A native
    /// extension's alone, and without JSON.
    #[serde(skip)]
    LeftOut { window: u64, page: usize },
    /// A question of a built-in extension in a type both it and View are built with, answered by
    /// [`Answer::Native`]; one of a type View does not know stops the extension. It has no JSON,
    /// so an outside extension cannot ask it.
    Native(Native),
}

/// View's answer to a query.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Answer {
    Shows(Option<Shows>),
    Linked(Option<Linked>),
    Tabs(Tabs),
    Unit(Unit),
    Tool(Option<String>),
    Text(Text),
    Settings(Value),
    About(Option<Value>),
    FilesBeside(FilesBeside),
    FileBeside(FileBeside),
    Done,
    Inks(Option<Inks>),
    Reading(Reading),
    Edge(Option<f64>),
    Snap(Option<SnapPlace>),
    Letter(Option<Letter>),
    Checked(bool),
    Info(Option<Info>),
    Press(Press),
    Stage(Option<Stage>),
    Die(Option<Die>),
    Canceled(bool),
    Meter(Option<Meter>),
    Boxes(Option<PageBoxes>),
    Name(Option<String>),
    Printed(Option<Printed>),
    Ways(Option<Ways>),
    Repeat(Option<RepeatEffect>),
    Layers(Option<Layers>),
    Held(Option<Held>),
    Language(String),
    /// Without JSON: an outside extension is stopped for asking, and reading the tables would add a
    /// third to the size of its component.
    #[serde(skip)]
    Sizes(Vec<SizeTable>),
    Pass(PassFar),
    Raster(Option<(u32, u32)>),
    Mode(Option<String>),
    Whole(Whole),
    SimulationProfile(Option<SimulationProfile>),
    /// (0.39) Without JSON, as [`Query::LeftOut`].
    #[serde(skip)]
    LeftOut(Option<Native>),
    Native(Native),
}

/// A value that crosses the interface as it is, in the process alone: between View and a built-in
/// extension, both built with its type. Two are equal when they are the same value; it has no
/// JSON, so writing or reading one fails.
#[derive(Clone)]
pub struct Native(Arc<dyn Any + Send + Sync>);

impl Native {
    pub fn new<T: Any + Send + Sync>(value: T) -> Native {
        Native(Arc::new(value))
    }

    /// The value, `None` when it is of another type.
    pub fn of<T: Any + Send + Sync>(&self) -> Option<&T> {
        self.0.downcast_ref()
    }

    /// The value itself, not copied: `None` when it is of another type or held elsewhere too.
    pub fn into_inner<T: Any + Send + Sync>(self) -> Option<T> {
        Arc::into_inner(self.0.downcast().ok()?)
    }
}

impl std::fmt::Debug for Native {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Native(..)")
    }
}

impl PartialEq for Native {
    fn eq(&self, other: &Native) -> bool {
        Arc::ptr_eq(&self.0, &other.0)
    }
}

/// Why a [`Native`] is neither written nor read.
const NO_JSON: &str = "a native value has no JSON";

impl Serialize for Native {
    fn serialize<S: serde::Serializer>(&self, _: S) -> Result<S::Ok, S::Error> {
        Err(serde::ser::Error::custom(NO_JSON))
    }
}

impl<'de> Deserialize<'de> for Native {
    fn deserialize<D: serde::Deserializer<'de>>(_: D) -> Result<Native, D::Error> {
        Err(serde::de::Error::custom(NO_JSON))
    }
}

/// Which long lists of the file information a window shows whole, each other one capped: the
/// output intents, the color spaces and the profiles of objects (the Document section's), and the
/// fonts (the Fonts section's).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Whole {
    pub intents: bool,
    pub spaces: bool,
    pub profiles: bool,
    pub fonts: bool,
}

/// A quality control tool's group in the palette.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CheckGroup {
    /// It finds places of the page.
    Find,
    /// It shows the page as a fault of the print would make it.
    Simulate,
}

/// A quality control tool: its id (the form of a command id; its name the message
/// `check-<id, '.' replaced by '-'>`, that in the menu its attribute `.menu`), its group, its icon and the tool its section holds, if any.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CheckDecl {
    pub id: String,
    pub group: CheckGroup,
    pub icon: Icon,
    pub tool: Option<String>,
}

impl CheckDecl {
    /// One whose section holds no tool.
    pub fn new(id: impl Into<String>, group: CheckGroup, icon: Icon) -> CheckDecl {
        CheckDecl {
            id: id.into(),
            group,
            icon,
            tool: None,
        }
    }
}

/// A switch that stands beside any quality control tool (Simulate Seamless Print): its id (the
/// form of a command id), the palette's group its entry joins, its icon.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchDecl {
    pub id: String,
    pub group: CheckGroup,
    pub icon: Icon,
}

impl SwitchDecl {
    pub fn new(id: impl Into<String>, group: CheckGroup, icon: Icon) -> SwitchDecl {
        SwitchDecl {
            id: id.into(),
            group,
            icon,
        }
    }
}

/// A switch's palette entry in a window: its label, whether it is on, what a click runs and its
/// note; then its rows, under the settings of the quality control tool in use.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SwitchPart {
    pub label: Text,
    pub on: bool,
    pub run: Invocation,
    pub note: Option<Text>,
    pub rows: Vec<Content>,
}

impl SwitchPart {
    /// Without a note and rows.
    pub fn new(label: Text, on: bool, run: Invocation) -> SwitchPart {
        SwitchPart {
            label,
            on,
            run,
            note: None,
            rows: Vec::new(),
        }
    }
}

/// A field of the composite an extension may fill.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Field {
    /// One of View's mark passes ([`Treatment::Marking`]) or the extension's own areas
    /// ([`Treatment::Areas`]), asked of the owner of the window's check in use.
    Marking,
    /// The press's printed tones, asked of the owner of the window's check in use.
    Print,
    /// An offset an ink, asked of the owner of the window's check in use.
    Shift,
    /// The repeat, asked of the one on extension that declares it.
    Repeat,
    /// The outlines, asked of the owner of the window's mode ([`Declaration::modes`]) while the
    /// window is in one: several extensions may declare it.
    Outlines,
}

/// What an extension's part of a window's composite is, by its field ([`Field`]); View builds the
/// treatment from the parts and runs its passes, native, on them.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Treatment {
    Marking(Marking),
    Print(Print),
    Shift(Shift),
    Repeat(Repeat),
    Outlines(Outlines),
    /// Areas filled over the page: an answer to [`Field::Marking`]. A native extension's alone, as
    /// it has no JSON: View asks for the treatment at every poll.
    #[serde(skip)]
    Areas(Areas),
}

/// Areas an extension fills over a page. They lie on it: they repeat, turn and scale with the
/// artwork, in the window, the loupe and the navigator. The check's overlay stays over them: give
/// the lines too thin for an area so ([`Shape::Lines`]). Where groups overlap, the page is hatched
/// in their colors. View draws no plate again for them, and another look fills the same shapes
/// anew.
#[derive(Clone, Debug, PartialEq)]
pub struct Areas {
    /// The page the shapes are of, from 1. On another page, and on one whose boxes cannot be read,
    /// the artwork is faded and nothing is filled, and [`Query::Checked`] says no.
    pub page: usize,
    pub shapes: AreaShapes,
    /// A look for each group, in the groups' order.
    pub looks: Vec<AreaLook>,
    /// How much the artwork is faded, percent.
    pub fading: u32,
}

/// How a group of areas looks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct AreaLook {
    /// sRGB.
    pub color: [u8; 3],
    /// Percent; 0: the group is not drawn, and hatches nothing.
    pub opacity: u32,
}

/// A mark pass of View's with its parameters, and how its marks look.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Marking {
    pub pass: MarkPass,
    pub look: MarkLook,
}

/// View's mark passes: each over the window's inks as View counts them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MarkPass {
    /// The places whose counted inks sum over `limit` percent.
    Over { limit: u32 },
    /// The places with a printing ink weaker than `dot` tenths of a percent.
    Weak { dot: u32 },
    /// The places where printing inks lie over each other.
    Overlap,
}

/// How a marking looks: its colors (sRGB) and how much it fades the artwork around its marks, in
/// percent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MarkLook {
    pub colors: MarkColors,
    pub fading: u32,
}

/// The colors of a marking's marks.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MarkColors {
    /// One color for every mark.
    One([u8; 3]),
    /// A color, or none, by the number of inks at a place, from 0.
    ByCount(Vec<Option<[u8; 3]>>),
}

/// What the print of the highlights goes by (Simulate Flexo), tenths of a percent.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Print {
    /// The minimum dot, what it prints at, and the percent up to which the print strengthens.
    Numbers { dot: u32, prints: u32, range: u32 },
    /// The press's curve ([`Query::Press`]): of plates made with the file's compensation or not,
    /// the minimum dot in effect, and Prints at where it is on.
    Curve {
        compensated: bool,
        dot: u32,
        prints: Option<u32>,
    },
}

/// The shift of the window's inks (Simulate Misregistration): the greatest distance between any
/// two, in micrometers; View draws the ways from the window's document.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Shift {
    pub microns: u32,
}

/// What is repeated (Simulate Seamless Print): the frame (left, top, right, bottom, points from the
/// page's top left as shown, y down), the step on each axis, which axes repeat (across, down), the
/// cut by an ink View reads, and the color of the layout's faults, none while they are hidden.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Repeat {
    pub frame: [f64; 4],
    pub step: [f64; 2],
    pub repeats: [bool; 2],
    pub cut: Option<RepeatCut>,
    pub faults: Option<[u8; 3]>,
}

/// The cut of a repeat: by a technical ink's die (the staggered cut) or by an ink's shape; View
/// reads the ink.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepeatCut {
    pub ink: String,
    pub shape: bool,
}

/// The outlines of the window's mode, its owner's answer: how much of the artwork's own color
/// stays, in percent, 0 to 100 (more stops the extension), and whether the images' frames are
/// outlined. With no answer the page shows as in Preview.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Outlines {
    pub artwork: u8,
    pub images: bool,
}

/// A finder: it reads a frame the user drags or a whole page, piece by piece.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FinderDecl {
    pub id: String,
    /// Whether its frame command `<id>.frame` is offered to the MCP server, as a command's
    /// [`CommandDecl::mcp`].
    #[serde(default)]
    pub mcp: bool,
    /// What it reads hangs on the look of the window's inks (their kinds and colors, the
    /// substrate): a frame held is planned again when it changes.
    #[serde(default)]
    pub inks: bool,
    /// Whether its frame command is refused while its window waits for its level, as a command's
    /// [`CommandDecl::refused_waiting`].
    #[serde(default)]
    pub refused_waiting: bool,
}

/// A piece of a finder's search: the page, the region of its raster at `ppi` (left, top, right,
/// bottom, pixels), the inks whose plates View renders, who reads it, and whether View renders
/// its red light too.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Piece {
    pub page: usize,
    pub region: [u32; 4],
    pub ppi: u32,
    pub plates: Vec<String>,
    pub reader: Reader,
    /// One more plate after the named ones, its ink empty: the page's reflectance in red light
    /// over the region, the red channel of the plates View renders there composed as the picture
    /// on the screen is, each spot ink in the color and the tints the file gives it: each
    /// ink but the Technical ones, whatever its eye, in the window's print order with its color
    /// and opacity; the front side; the substrate. It is decoded from sRGB to linear light, 255 a
    /// reflectance of 1. Only of a piece the extension reads.
    #[serde(default)]
    pub red: bool,
}

/// Who reads a piece.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Reader {
    /// The extension, in a job ([`Request::Work`]), with its own input handed back unchanged.
    Guest(Value),
    /// View's own reading of the codes in a frame, for a native extension alone: the frame's region
    /// is drawn and read. What it reads comes back in [`Output::Codes`].
    Codes,
    /// The extension's own pass over the page whole, for a native extension alone: View draws the
    /// page block by block at its rest, in the order the pass names ([`TilePass::order`]), and hands
    /// each to `pass`, an `Arc<dyn TilePass>`, whose readings run beside the drawing; an empty
    /// region is the readings alone, over what is drawn, by the pass in work whatever `key` says.
    /// `key` tells one pass of the finder from another: the pages begun by one are let go when
    /// another is planned with a region. What a reading makes comes back in
    /// [`Output::Native`]. After a command of the extension's a plan that no longer names the page
    /// in work stops it; a page that ended goes on only after such a command. Stop Drawing and the
    /// switch off run the extension's command `<finder>.stop`, where it has one. A long reading that
    /// Stop Drawing or `<finder>.stop` stops begins again only once a command's plan names its page
    /// with a region.
    Pass { key: String, pass: Native },
    /// The extension, in a job, with a native input: for a native one alone. View renders every
    /// plate of whole tiles around the region through a store of the finder's own, let go at the
    /// frame's end (but see `document_store`), and hands the piece over with the region of those
    /// tiles; [`Response::Native`] comes back in [`Output::Native`]. `key` tells what it looks for:
    /// two pieces that differ never share it. A key is read once between two commands of the
    /// extension at one place and resolution, and a frame and its page share it while the frame is
    /// read: planned again, the piece is [`Output::Again`]. `left`, of a frame: its pieces left as far as they
    /// are known, this one among them; View tells its percent by them. `waits`, of a frame: while
    /// the memory is short it does not begin; one with a piece drawn is read on.
    ///
    /// A piece of an empty region (left at or past right, or top at or past bottom), which only
    /// counts, has nothing drawn for it: it comes with no plate, the red light's neither, and with
    /// the region as given, and is counted among those left. It needs no `waits`, and is not the
    /// piece after which a frame is read on.
    ///
    /// `document_store`, of a frame: the piece is drawn through the document's own store, which
    /// holds what the window drew the page from, and what it adds stays for the frames after it.
    /// For a piece of at most 4 tiles a side, the tiles around its region counted; a larger one,
    /// and any piece of a page, goes through the finder's store all the same. Each resolution
    /// leaves a prepared page of its own there: mark only a piece at a resolution that later frames
    /// of the page come back to. A frame of one marked piece gives `waits: false`, to be read while
    /// the memory is short, as View's own frames of one call are.
    Native {
        key: String,
        input: Native,
        left: usize,
        waits: bool,
        document_store: bool,
    },
}

/// The order a page's blocks are drawn in for a pass ([`TilePass::order`]).
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum BlockOrder {
    /// Those the window shows first, from the middle of what it shows outward.
    #[default]
    Middle,
    /// By number: row by row from the top, whatever the window shows.
    Top,
}

/// A pass of a finder over a page drawn whole ([`Reader::Pass`]). View keeps the blocks and which
/// is next, their drawing through a store of the finder's own, one reading beside it, the stop and
/// the page's end; the pass keeps what it makes of the tiles, its bound of memory and the readings
/// due. Of a pass that panics the page fails and the extension is stopped.
pub trait TilePass: Send + Sync {
    /// The resolutions it works at, the finest first.
    fn ppis(&self) -> Vec<u32>;
    /// Whether a page of these pixels and plates fits the memory it allows itself. View takes the
    /// first resolution that does; where none does, the last refusal is the page's end. Before a
    /// page begins it may be asked more than once, with other plates.
    fn fits(&self, raster: (u32, u32), plates: usize) -> Result<(), Failure>;
    /// The tiles of one block, across and down, for a page of `tiles` across and down. View cuts the
    /// page by them, row by row, a block at the right and lower edge smaller. It takes at least one
    /// tile and at most the page's, and of a block of over 64 tiles the rows that fit, at least one.
    fn block_tiles(&self, tiles: (u32, u32)) -> (u32, u32) {
        let _ = tiles;
        (4, 4)
    }
    /// The order of the page's blocks, asked with their size, once for a page begun. By
    /// [`BlockOrder::Top`] View promises, whatever windows show the document:
    ///
    /// 1. One block of a page at a time: `take` of a block comes after `taken` of the one before it.
    /// 2. A block whose job was stopped is not told by `taken`, though its `take` may have ended,
    ///    and is drawn again before any later one.
    /// 3. After `let_tiles_go` the page begins again from block 0, and `taken` tells no block whose
    ///    job began before it; the `take` of such a job may still come, and what it made is dropped.
    fn order(&self) -> BlockOrder {
        BlockOrder::Middle
    }
    /// A block is drawn: what the pass makes of it. Called in the drawing's job, the samples
    /// borrowed, nothing copied. It changes nothing of the pass: the job may end after View let the
    /// page go.
    fn take(&self, page: &PassPage, block: usize, tiles: &[PassTile<'_>]) -> Native;
    /// That value, on the session's thread, while View still holds the page, the block among those
    /// drawn: once a block, and never of a job stopped or of a page forgotten.
    fn taken(&self, page: &PassPage, block: usize, made: Native);
    /// What it reads next of what is drawn, if anything is due; on the session's thread. View asks
    /// it also of a page about to give way to another: one with every block drawn and nothing due
    /// is done and keeps its place. Never asked of a page whose urgent reading runs.
    fn next(&self, page: &PassPage) -> Option<PassRead>;
    /// Another page is searched, or other layers are chosen: the tiles go, the answers stay, and the
    /// blocks are drawn anew when the page is searched on. `page` tells the blocks drawn until now.
    fn let_tiles_go(&self, page: &PassPage);
    /// The page's record goes, answers too: an older choice of layers, a page made anew, the
    /// document closed.
    fn forget(&self, page: &PassPage);
}

/// A reading of a pass, in a job of its own beside the drawing.
pub struct PassRead {
    /// It goes before a reading that is not: View stops that one and asks for it again.
    pub urgent: bool,
    /// Runs in a job on what [`TilePass::next`] gave it, and holds no lock of the pass; it is given
    /// what tells that it is stopped, and then gives none.
    pub run: PassRun,
}

/// What a reading runs: it is given what tells that it is stopped.
pub type PassRun = Box<dyn FnOnce(&dyn Fn() -> bool) -> Option<Native> + Send>;

/// A page in a pass: the document's and the layers' numbers, the page (from 1), the resolution it
/// is drawn at and its pixels there, and its blocks.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PassPage {
    pub document: u64,
    pub layers: u64,
    pub page: usize,
    pub ppi: u32,
    pub raster: (u32, u32),
    /// From the points of the page as shown to its default user space.
    pub to_page: [f64; 6],
    /// The trim box in points of the page as shown.
    pub trim: Option<[f64; 4]>,
    /// The pixels of each block (left, top, right, bottom), row by row.
    pub blocks: Arc<[[u32; 4]]>,
    /// By block, whether it is drawn.
    pub drawn: Vec<bool>,
    /// The blocks the window shows.
    pub shown: Vec<usize>,
    /// Why it ended before its end; none while it is searched.
    pub ended: Option<PassEnd>,
}

/// Why a page of a pass ended before its end.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum PassEnd {
    /// By the extension's command or View's: what is drawn may still be read.
    Stopped,
    /// A block could not be drawn: what is drawn may still be read.
    Failed,
    /// A reading failed: View asks for no other.
    Broken,
}

/// A tile of a block as drawn: its place and its sides in pixels of the page, and its plates.
#[derive(Clone, Debug)]
pub struct PassTile<'a> {
    pub x: u32,
    pub y: u32,
    pub width: u32,
    pub height: u32,
    pub plates: Vec<PassPlate<'a>>,
}

/// A plate of a tile: its ink and its samples, a byte a pixel, row by row.
#[derive(Clone, Copy, Debug)]
pub struct PassPlate<'a> {
    pub ink: &'a str,
    pub samples: &'a [u8],
}

/// How far a finder's pass is ([`Query::Pass`]): the pages begun, ascending, and whether a piece of
/// a search flies in the window.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PassFar {
    pub pages: Vec<PageFar>,
    pub flies: bool,
}

/// How far a pass is over one page.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageFar {
    pub page: PassPage,
    /// What the window shows of it, its pixels.
    pub seen: Option<[f64; 4]>,
    /// The next block to draw, and whether the window shows it; none once all are drawn.
    pub next: Option<bool>,
    /// The error it ended with.
    pub failed: Option<Failure>,
}

/// A plate of a piece: its ink, its sides in pixels and its samples, a byte a pixel, row by row.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Plate {
    pub ink: String,
    pub width: u32,
    pub height: u32,
    pub samples: Arc<[u8]>,
}

/// A piece's output ([`Request::Found`]).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Output {
    /// The extension's own, from [`Request::Work`].
    Guest(Value),
    /// What View read of the codes in a frame ([`Reader::Codes`]).
    Codes(Native),
    /// The extension's own of a [`Reader::Native`] piece, or of a reading of its
    /// [`Reader::Pass`].
    Native(Native),
    /// A [`Reader::Native`] piece not rendered: over the bound of its memory.
    Memory,
    /// A piece read since the extension's last command and planned again; it is not read a second
    /// time, and what it gave came before.
    Again,
}

/// What a panel is. Where it stands and in which form is View's, but for [`PanelPlace::Structure`].
///
/// A [`PanelPlace::Detail`] never takes the place of a [`PanelPlace::Source`] or a
/// [`PanelPlace::Work`]: it stands beside them, and only in a window too narrow for all does View take
/// the details away first. In View's window a `Source` and a `Work` take turns.
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PanelPlace {
    /// A section of the side panel. By its meaning: [`PanelPlace::Detail`].
    Side,
    /// A drawer with its icon. By its meaning: [`PanelPlace::Source`] or [`PanelPlace::Work`].
    Drawer(Icon),
    /// A list one picks from: the pages, the fonts, the objects. What is picked there shows in the
    /// working area, in View on the page. A list one works in, deciding and mending, is a
    /// [`PanelPlace::Work`].
    Source(PanelFace),
    /// What there is to say of the thing chosen or of what the working area shows, and what one
    /// sets of it. Several are in sight together, and the person orders and folds them.
    Detail(PanelFace),
    /// Where the person works for a while: it stays open beside the working area, one at a time.
    Work(PanelFace),
    /// (0.49) The content of the view Structure of the drawer `view.objects`, in place of View's own list
    /// (the crate's document, "The list of Structure"). A built-in extension's or a module's alone, one
    /// panel in the program.
    Structure,
}

/// What a panel shows of itself where it is not open, and the form it is read in. Made by
/// [`PanelFace::new`], for it may get fields. A [`PanelPlace::Detail`] has no form today for any of the
/// three: neither the icon nor the word is shown, and `wide` changes nothing.
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelFace {
    /// Empty: the generic icon. Not every form of a panel shows one.
    pub icon: Icon,
    /// (0.51) A message of the extension's own texts: one short word for the panel where the panels are
    /// told apart by words. None: its title. In a column of tabs the panel has no title line: the tooltip
    /// of its tab and a screen reader tell the title.
    #[serde(default)]
    pub word: Option<String>,
    /// (0.51) The panel is read in a wide column: a table, a picture. How wide that is is View's.
    #[serde(default)]
    pub wide: bool,
}

impl PanelFace {
    /// `icon` in the form of an [`Icon`]. The rest is written over it with `..`.
    pub fn new(icon: impl Into<String>) -> PanelFace {
        PanelFace {
            icon: Icon(icon.into()),
            ..PanelFace::default()
        }
    }
}

/// When a panel is offered: while a tool is in hand, or while the extension says so, asked by
/// [`Request::Offered`].
#[non_exhaustive]
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum PanelContext {
    Tool(String),
    Asked,
}

/// A panel: its id, its place, when it is offered (always, with none), whether it has a full
/// mode, and its title's text key. One that says only what differs: [`PanelDecl::new`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PanelDecl {
    pub id: String,
    pub place: PanelPlace,
    pub contexts: Vec<PanelContext>,
    pub full_mode: bool,
    pub title: String,
    /// Its own window, opened by a button in the panel's header.
    #[serde(default)]
    pub window: Option<OwnWindow>,
}

impl PanelDecl {
    /// A panel always offered, without a full mode and a window of its own. Its title is the message
    /// `panel-<id, '.' replaced by '-'>`, the only one View takes.
    pub fn new(id: impl Into<String>, place: PanelPlace) -> PanelDecl {
        let id = id.into();
        PanelDecl {
            title: format!("panel-{}", id.replace('.', "-")),
            id,
            place,
            contexts: Vec::new(),
            full_mode: false,
            window: None,
        }
    }
}

/// A panel's own window ([`PanelDecl::window`]): the extension's command that opens and closes it. What
/// it shows is asked by [`Request::Window`].
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct OwnWindow {
    pub command: String,
}

impl OwnWindow {
    pub fn new(command: impl Into<String>) -> OwnWindow {
        OwnWindow {
            command: command.into(),
        }
    }
}

/// What a panel's own window shows. A part left out leaves its place to the others; the kinds in
/// `above` and `beside` are those of a panel. By what each part is, not where it stands:
/// [`WindowContent::new`] and what follows it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WindowContent {
    pub title: Text,
    /// A [`Content::Picture`] or a [`Content::Canvas`]: it takes what the others leave.
    pub picture: Option<Content>,
    /// A row across the top.
    pub above: Option<Content>,
    /// A column at the right.
    pub beside: Option<Content>,
    /// The line at the bottom.
    pub status: Option<Text>,
}

impl WindowContent {
    /// Nothing but its title, for the methods to fill.
    pub fn new(title: Text) -> WindowContent {
        WindowContent {
            title,
            picture: None,
            above: None,
            beside: None,
            status: None,
        }
    }

    /// The main thing, a [`Content::Picture`] or a [`Content::Canvas`]: it takes what the others
    /// leave.
    pub fn picture(self, picture: impl Into<Option<Content>>) -> WindowContent {
        WindowContent {
            picture: picture.into(),
            ..self
        }
    }

    /// What one sets: today the row across the top (`above`).
    pub fn controls(self, controls: impl Into<Option<Content>>) -> WindowContent {
        WindowContent {
            above: controls.into(),
            ..self
        }
    }

    /// What there is to say of the thing shown: today the column at the right (`beside`).
    pub fn details(self, details: impl Into<Option<Content>>) -> WindowContent {
        WindowContent {
            beside: details.into(),
            ..self
        }
    }

    /// How it stands now: today the line at the bottom (`status`).
    pub fn state(self, state: impl Into<Option<Text>>) -> WindowContent {
        WindowContent {
            status: state.into(),
            ..self
        }
    }
}

/// What View keeps ready while a tool is in hand.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Read {
    /// The painted edges ([`Query::Edge`], [`Query::Snap`]).
    Geometry,
    /// The live text ([`Query::Letter`]).
    Letters,
    /// The plates' samples, so the treatment's filter of images applies.
    Samples,
}

/// What a reading reads: a point, or an area (left, bottom, right, top in the page's default user
/// space).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ReadAt {
    Point(PagePoint),
    Area {
        page: usize,
        left: f64,
        bottom: f64,
        right: f64,
        top: f64,
    },
}

/// The answer of a reading.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Reading {
    /// Nothing to read there.
    None,
    /// A pass reads it; asked again later.
    Wait,
    Ready(Values),
}

/// What a reading found over its region (left, top, right, bottom, pixels) of the page raster at
/// its ppi: the pixels, Σ v of each ink with a plate, Σ of the counted inks' Σ v, and its most.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Values {
    pub page: usize,
    pub ppi: u32,
    pub region: [u32; 4],
    pub pixels: u64,
    pub sums: BTreeMap<String, u64>,
    pub total_sum: u64,
    pub total_max: u32,
}

/// The inks a window shows, in print order, and whether black shows as such; and every ink listed
/// for its document, shown or hidden.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Inks {
    /// The listed inks that are shown.
    pub inks: Vec<ShownInk>,
    pub black: bool,
    /// Every listed ink in print order, shown or hidden, used by the page or not. A process ink is
    /// listed only where the document has it or the person asks for all four, so none is found by
    /// its place.
    #[serde(default)]
    pub listed: Vec<ListedInk>,
    /// What the inks are printed on.
    #[serde(default)]
    pub substrate: Substrate,
}

/// What the inks are printed on: its kind and its color as shown, of a clear film its tint.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Substrate {
    pub kind: SubstrateKind,
    pub color: [u8; 3],
}

impl Default for Substrate {
    /// White paper.
    fn default() -> Substrate {
        Substrate {
            kind: SubstrateKind::Paper,
            color: [255; 3],
        }
    }
}

/// A substrate's kind.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SubstrateKind {
    Paper,
    Clear,
    Metallized,
}

/// A listed ink: its name; whether the page shown uses it, on a hidden layer too; whether its eye
/// is open (shown); its kind as it applies; its own color (its shade while its kind is Opaque, Technical
/// or Varnish and it has one, else its screen color; none while not known); and the display color
/// the person chose for it, none while it shows its own.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ListedInk {
    pub name: String,
    pub on_page: bool,
    pub shown: bool,
    pub kind: InkKind,
    pub own: Option<[u8; 3]>,
    pub chosen: Option<[u8; 3]>,
    /// Its shade while that is its own color; none while its own color is the swatch.
    #[serde(default)]
    pub shade: Option<[u8; 3]>,
    /// By which of the loaded file's curves it prints (`flexo.ink`), whatever curve is loaded; none
    /// for an ink with no choice: a process one, which prints by its own, or a Technical one.
    #[serde(default)]
    pub curve: Option<CurveOf>,
}

/// One of a file's curves an ink prints by in Simulate Flexo: the common one, a process ink's own,
/// or none.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveOf {
    Common,
    None,
    Cyan,
    Magenta,
    Yellow,
    Black,
}

/// An ink shown: its name, its color (none: not known), its kind and its opacity, 0 to 255 (full).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ShownInk {
    pub name: String,
    pub color: Option<[u8; 3]>,
    pub kind: InkKind,
    pub opacity: u8,
}

/// How an ink is laid.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum InkKind {
    Normal,
    Opaque,
    Technical,
    Varnish,
}

/// Where an end of a measure snaps, shown points, and what is there.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SnapPlace {
    pub at: [f64; 2],
    pub kind: SnapKind,
}

/// What a place is: an end of a line, a corner, a crossing of two lines, the nearest place on a
/// line. One that is several is the first of them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum SnapKind {
    End,
    Corner,
    Crossing,
    Line,
}

/// The live text under a point: its run's size and corners (points of the page as shown), its font
/// and whether that is embedded, and the run's box on the surface (left, top, right, bottom,
/// logical pixels). The heights of a lower case letter and of a capital at that size, points, are
/// those measured on a letter of that very font; none where the file only claims one or the font is
/// drawn with a substitute.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Letter {
    pub size: f64,
    pub x_height: Option<f64>,
    pub cap_height: Option<f64>,
    pub corners: [[f64; 2]; 4],
    pub font: String,
    pub embedded: bool,
    pub target: [f64; 4],
}

/// The press: the minimum dot in effect, tenths of a percent, and the curve read from a file.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Press {
    pub dot: u32,
    pub curve: Option<Arc<PressCurve>>,
    /// The print goes by the curve: its way is chosen and a curve is loaded; with the numbers
    /// chosen a loaded curve is kept but not in effect, and `dot` is the numbers'.
    #[serde(default)]
    pub in_effect: bool,
    /// The name of the file a command's read of a curve has on its way, without its folder.
    #[serde(default)]
    pub reading: Option<String>,
    /// What the last look after the curve's file found.
    #[serde(default)]
    pub note: Option<CurveNote>,
    /// The plates of the curve loaded are made with its file's compensation: the file holds one
    /// and they are chosen so (`flexo.plates`); false with no curve. The print by the curve and
    /// its first printing point go by them.
    #[serde(default)]
    pub compensated: bool,
}

/// The curve of the press: its file's name, whether it holds the file's compensation, and its first
/// printing point without and with it, tenths of a percent; its file's path, its points (tint and
/// print, percent), whether its print is mostly lighter than the file and whether the file is of a
/// version over those known; and its print of each tenth of a percent from 0 to 100 (1001 pairs,
/// percent), without and with the file's compensation. Of a file with a curve per ink `first` is the
/// least of its curves', `prints` and `points` are the common one's, `inks` holds each, Cyan,
/// Magenta, Yellow, Black and the common one, and `past` says that a curve that names no ink was
/// left out; of one curve `inks` is empty.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PressCurve {
    pub name: String,
    pub compensates: bool,
    pub first: [u32; 2],
    #[serde(default)]
    pub path: String,
    #[serde(default)]
    pub points: Vec<[f64; 2]>,
    #[serde(default)]
    pub weakens: bool,
    #[serde(default)]
    pub newer: bool,
    #[serde(default)]
    pub prints: Vec<[f64; 2]>,
    #[serde(default)]
    pub inks: Vec<InkCurve>,
    #[serde(default)]
    pub past: bool,
}

/// One of the curves of a file with a curve per ink: whose it is; its first printing point, tenths
/// of a percent, none where it never prints; and its print of each tenth of a percent from 0 to 100
/// (1001 of them, percent).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InkCurve {
    pub of: CurveOf,
    pub first: Option<u32>,
    pub prints: Vec<f64>,
}

/// What a look after the curve's file found: the file read again gives another curve or none, or
/// there is no file there, or it may not be opened.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CurveNote {
    Changed,
    Gone,
}

/// The print a window's picture carries (Simulate Flexo's status): what it goes by, as asked of
/// View by [`Print`]; whether the curve holds its file's compensation (`false` by the numbers);
/// and the name of the curve's file, none by the numbers.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Printed {
    pub print: Print,
    pub compensates: bool,
    pub file: Option<String>,
}

/// The ways of a shift on a window's document (Simulate Misregistration), at the ppi its picture is
/// drawn at: each ink listed but the Technical ones, sorted by name, with where it stands from its
/// place; how far an ink may stand, half the shift in whole pixels rounded down (0: none moves);
/// and the micrometers of the shift the picture shown carries over its whole visible region,
/// whatever shift is asked now, none while it carries none; and whether that shift is of these
/// very ways, the document's number (Shift Again) included.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Ways {
    pub inks: Vec<InkOffset>,
    pub reach: u32,
    pub shown: Option<u32>,
    #[serde(default)]
    pub present: bool,
}

/// Where an ink stands from its place, whole pixels right and down.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InkOffset {
    pub ink: String,
    pub offset: [i32; 2],
}

/// What Simulate Seamless Print's settings make of a window's page, as View computes it, whether
/// the repeat is on or not: the box the frame is taken from; the frame (left, top, right, bottom,
/// points from the page's top left as shown, y down), the step and the axes that repeat; on each
/// axis (across, down) whether the plate trim cuts it, why the trim cuts nothing and why Overhang
/// lends nothing (the names of View's messages); while Staggered cut is on, the die line's ink and
/// where its cut stands; while By ink… is chosen, the ink and where its frame stands; the frame in
/// the hand while its sides are moved; and the own frame kept for the artwork and page, cut to it.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepeatEffect {
    pub by: FrameBox,
    pub frame: [f64; 4],
    pub step: [f64; 2],
    pub repeats: [bool; 2],
    pub trimmed: [bool; 2],
    pub trim_why: [Option<String>; 2],
    pub overhang_why: [Option<String>; 2],
    pub die: Option<(String, CutState)>,
    pub ink: Option<(String, InkFrame)>,
    pub held: Option<[f64; 4]>,
    pub own: Option<[f64; 4]>,
    /// Whether the window's Simulate Seamless Print is on.
    #[serde(default)]
    pub on: bool,
    /// The settings as View holds them, with what their rows show of the window's page.
    #[serde(default)]
    pub settings: Option<Box<RepeatSettings>>,
    /// The color of the layout's faults, none while they are hidden ([`Repeat::faults`]).
    #[serde(default)]
    pub faults: Option<[u8; 3]>,
    /// The repeat the window shows, none while it repeats nothing.
    #[serde(default)]
    pub shown: Option<Box<RepeatShown>>,
}

/// Simulate Seamless Print's settings as View holds them (they are View's): the file's box chosen
/// and the box in effect on this page; Custom; By ink… and its shape; the axes the copies repeat
/// on (across, down); the plate trim and Overhang on each axis (micrometers), none while off;
/// the seam lines and the layout's faults shown; the lines' color, its words and its value; the
/// window's unit of lengths; then what the rows show of the page: each file box's frame (Trim,
/// Bleed, Crop, Media), the inks a frame can be taken from and the technical inks of a die line.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepeatSettings {
    pub by: FrameBox,
    pub boxed: FrameBox,
    pub own: bool,
    pub ink: bool,
    pub shape: bool,
    pub copies: [bool; 2],
    pub trim: Option<[u32; 2]>,
    pub overhang: Option<[u32; 2]>,
    pub lines: bool,
    pub faults: bool,
    pub color: (Text, [u8; 3]),
    pub unit: Unit,
    pub boxes: [BoxFrame; 4],
    pub frame_inks: Vec<String>,
    pub die_inks: Vec<String>,
}

/// A file box's frame on a page: absent, its frame (left, top, right, bottom, points from the
/// page's top left as shown, y down), or why it cannot be repeated (the end of View's message
/// `repeat-<why>`).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum BoxFrame {
    Absent,
    Frame([f64; 4]),
    Unfit(String),
}

/// The repeat a window shows (its stage): the frame, step and axes as [`Repeat`]'s, whether a cut
/// stands in it, and whether the picture shown carries it and covers what the window shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RepeatShown {
    pub frame: [f64; 4],
    pub step: [f64; 2],
    pub repeats: [bool; 2],
    pub cut: bool,
    pub drawn: bool,
}

/// The box a repeat's frame is taken from: a box of the page, the artwork's own frame (`custom`),
/// or an ink's box or shape (`ink`).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum FrameBox {
    Trim,
    Bleed,
    Crop,
    Media,
    Custom,
    Ink,
}

/// Where Staggered cut stands on a page: its cut in effect; its die line being read (the repeat
/// goes by the frame); open (no panel, or outlines holding under half the frame's area); or its
/// reading failed (why).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum CutState {
    Cut,
    Reading,
    Open,
    Failed(String),
}

/// Where By ink… stands on a page: the ink's box is the frame; its shape's cut is in effect, the
/// frame its box; it is being read; it paints no frame of 1 mm or more; its box reaches outside
/// the area of the page shown; its shape is not closed (the repeat goes by its box); or its reading
/// failed (why).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum InkFrame {
    Frame,
    Shape,
    Reading,
    Empty,
    Outside,
    Open,
    Failed(String),
}

/// The stage of a window's repeat: its frame, step and axes as [`Repeat`]'s, and the offsets of the
/// copies it shows.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Stage {
    pub frame: [f64; 4],
    pub step: [f64; 2],
    pub repeats: [bool; 2],
    pub offsets: Vec<[f64; 2]>,
}

/// An ink's die on a window's page, as View reads it: being read (asked again after the window's
/// next news), its reading failed (why), or read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Die {
    Reading,
    Failed(String),
    /// Its box as a frame (left, top, right, bottom, points from the page's top left as shown, y
    /// down) cut to the page, none where it paints nothing or one side is under 1 mm; `outside`
    /// where it reaches past the area of the page shown, the crop box or with Show Whole Media Box
    /// the media box (no frame then); and the area its outlines close, square
    /// points, none where they close none or it was read for its box alone.
    Read {
        frame: Option<[f64; 4]>,
        outside: bool,
        area: Option<f64>,
    },
}

/// The file information of a window's document: being read, its reading failed (the error, as a
/// command's), or read.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Info {
    Reading,
    Failed(Failure),
    Ready(Arc<FileFacts>),
}

/// A part of the file information, read or refused (the refusal's reason).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Part<T> {
    Read(T),
    Refused(String),
}

/// What the Document and Fonts sections show of the file information: its size in bytes, its
/// version and its header's, the names of the PDF/X parts it is recognized to claim, the PDF/X
/// version it gives where none is recognized, its output intents, color spaces, profiles of objects
/// and fonts, the page ranges it could not read, and the profile its pictures are shown through.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FileFacts {
    pub bytes: u64,
    pub version: String,
    pub header: String,
    pub claims: Part<Vec<String>>,
    pub given: Option<String>,
    pub intents: Part<Vec<Intent>>,
    pub spaces: Part<Vec<ColorSpace>>,
    pub profiles: Part<Vec<ProfileUse>>,
    pub fonts: Part<Vec<Font>>,
    pub unread: Vec<[u32; 2]>,
    pub simulation: Simulation,
    /// The format of a file that is not a PDF: what only a PDF has is then empty.
    #[serde(default)]
    pub format: Option<FormatFacts>,
    /// The name of the format of the file a PDF was made of ([`Gives::Pdf`]): `bytes` is that file's,
    /// `version`, `header`, `claims` and `given` speak of a file the person does not have, and the
    /// lists are of the made PDF.
    #[serde(default)]
    pub made: Option<String>,
}

/// The profile a document's pictures are shown through: the file's own, of its output intent;
/// View's built-in one, ISO Coated v2, with why the file's is not used (none for a file that is not
/// a PDF, and where the intent's own entry tells it: more profiles in the file than are read); or one
/// an extension gave ([`Effect::SimulationProfile`]), with what is shown without it, never another
/// `Given`. One given with the very bytes of the file's changes nothing: it is told as the file's.
/// (0.43) Of a given one of five to seven inks the picture alone is by it, and the ink values are by
/// `file` ([`SimulationProfile::picture_alone`]).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Simulation {
    Own { description: Option<String> },
    BuiltIn { reason: Option<IntentUnused> },
    Given { name: String, file: Box<Simulation> },
}

/// What [`Query::SimulationProfile`] tells.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SimulationProfile {
    pub simulation: Simulation,
    /// The SHA-256 of the profile in force, by which the picture is made, 64 lower-case digits.
    pub sha256: String,
    /// That of the file's: the same where nothing is given, or what is given has the same bytes.
    pub file_sha256: String,
    /// Whose profile stands in place of the file's; none with nothing given.
    pub given: Option<Giver>,
    /// A profile of the asking extension is being read.
    pub reading: bool,
    /// (0.41) Whether the window's pictures use the profiles embedded in objects: the window's own
    /// choice, told so for a document without such an object too. Off, a CMYK object with a profile
    /// is drawn by its numbers. A change brings [`Request::Simulation`].
    pub object_profiles: bool,
    /// (0.43) Whether the profile in force is of the picture alone: one given of five to seven inks.
    /// The plates and every ink value stay those by the file's own profile, and the picture is these
    /// inks shown through the given one. Which of its inks are cyan, magenta, yellow and black its
    /// tag `clrt` tells by their names, or else their colors. A spot ink with the name of one of the
    /// others (the case of ASCII letters aside) is shown as that ink of the profile; any other by the
    /// color the file gives it, one given in CMYK through the profile.
    pub picture_alone: bool,
}

/// Whose the given profile is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Giver {
    Asking,
    Another,
}

/// Why a given profile is not taken: larger than View or its engine takes; no ICC profile; not
/// whole, or not to be read; of too many inks, from 0.43 on 8 to 15 (how many); of another color space
/// than CMYK or 5 to 7 inks (its ICC signature); of another class than an output device's, `prtr` (its
/// signature); or no conversion to its inks or from them can be built.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum ProfileRefused {
    TooLarge,
    NotIcc,
    Damaged,
    TooManyInks(u8),
    NotCmyk(String),
    NotPrint(String),
    NoConversion,
    /// (0.43) Which of its inks (how many) are cyan, magenta, yellow and black is clear neither by
    /// their names nor by their colors.
    UnknownInks(u8),
}

/// Why no profile of the output intents is used: there is no intent; it embeds no profile; its
/// profile lies outside the file; it is of another color space than CMYK (the space's ICC
/// signature); it is a CMYK profile of another class than an output device's, `prtr` (the class's ICC
/// signature); it is larger than View takes; or it is damaged.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum IntentUnused {
    NoIntent,
    NoProfile,
    External,
    Space(String),
    /// (0.41)
    Class(String),
    TooLarge,
    Damaged,
}

/// A file that is not a PDF: its format's name ([`FormatDecl::name`]) and the shown page's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormatFacts {
    pub name: String,
    pub page: Option<String>,
}

/// An output intent: its condition's identifier and condition, its subtype, its embedded profile,
/// whether it refers to a profile outside the file, and its registry's name.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Intent {
    pub condition_identifier: Option<String>,
    pub condition: Option<String>,
    pub subtype: Option<String>,
    pub profile: Option<Profile>,
    pub profile_ref: bool,
    pub registry_name: Option<String>,
}

/// An ICC profile's header as read: its description, its space, its class and its version.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Profile {
    pub description: Option<String>,
    pub space: Option<String>,
    pub class: Option<String>,
    pub version: Option<String>,
}

/// A color space of the file: its family, its components and the page ranges that use it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ColorSpace {
    pub family: String,
    pub components: u32,
    pub pages: Vec<[u32; 2]>,
}

/// A profile of objects: the profile, the page ranges that use it and where it is used.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ProfileUse {
    pub profile: Profile,
    pub pages: Vec<[u32; 2]>,
    pub contexts: Vec<UseContext>,
}

/// Where a profile of objects is used.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum UseContext {
    Page,
    Annotation,
    Smask,
}

/// A font of the file: its name, whether it is a subset, its subtype and its descendant's, whether
/// it is embedded, the font file shown in its place, and the page ranges that use it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Font {
    pub name: Option<String>,
    pub subset: bool,
    pub subtype: Option<String>,
    pub descendant: Option<String>,
    pub embedded: bool,
    pub substitute: Option<String>,
    pub pages: Vec<[u32; 2]>,
}

/// A window's Inkspector as View holds it: `meter.point`, `meter.area`, `meter.clear`,
/// `meter.live`, `meter.mode` and `meter.ppi` are View's commands, and the held places are read
/// in View's jobs. What is held; each held place's reading as its job read it, at the measurement
/// resolution, in the order of the places (shorter while the last ones are not read); the point
/// a held button carries; the mode; the epoch, raised wherever a press is cut from outside the
/// tool (another tool, page or file); the measurement resolution set; whether the picture shown
/// has its inks shifted there by a pixel at least, and whether its copies lend (Overhang) or a
/// cut decides there (the staggered cut); the print of Simulate Flexo while it is the window's
/// check in use; and, `switched`, whether the layers are switched from what the layer configuration
/// shown prints: the picture, and what is read of it, shows what they were switched to.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meter {
    pub mark: Option<MeterMark>,
    pub readings: Vec<Values>,
    pub carried: Option<Carried>,
    pub mode: MeterMode,
    pub epoch: u64,
    pub ppi: u32,
    pub shifted: bool,
    pub lent: bool,
    pub print: Option<MeterPrint>,
    pub switched: bool,
}

/// What the Inkspector holds, in the page's default user space: points in the order of their
/// numbers, never none, or an area (left, bottom, right, top).
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum MeterMark {
    Points(Vec<PagePoint>),
    Area {
        page: usize,
        left: f64,
        bottom: f64,
        right: f64,
        top: f64,
    },
}

/// The point a held button carries: `add`, it joins the held ones at the release, else it takes
/// their place.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Carried {
    pub point: PagePoint,
    pub add: bool,
}

/// What a press of the Inkspector measures.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum MeterMode {
    Points,
    Area,
}

/// The print of the picture shown while Simulate Flexo is the check in use: the printed sample of
/// each sample of the file (256 bytes), none while the picture shown holds no print yet; and the
/// tables of the listed inks that print otherwise.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MeterPrint {
    pub table: Option<Vec<u8>>,
    #[serde(default)]
    pub inks: Vec<InkTable>,
}

/// The printed sample of each sample of an ink (256 bytes).
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct InkTable {
    pub ink: String,
    pub table: Vec<u8>,
}

/// The five boxes of a page as shown, with its `/Rotate` (0, 90, 180, 270) and its `/UserUnit`
/// (1 when absent).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageBoxes {
    pub media: PageBox,
    pub crop: PageBox,
    pub bleed: PageBox,
    pub trim: PageBox,
    pub art: PageBox,
    pub rotate: u16,
    pub user_unit: f64,
}

/// A box of a page: whether the file gives it (Media always, Crop its own or inherited); the
/// effective box (left, top, right, bottom, points from the page's top left as shown, y down;
/// ISO 32000-2:2020, 14.11.2); and as Simulate Seamless Print takes a box for its frame, as
/// [`Die::Read`]: cut to the page, none where it is not given, one side is under 1 mm or it
/// reaches past the area of the page shown, `outside` then.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct PageBox {
    pub declared: bool,
    pub rect: [f64; 4],
    pub frame: Option<[f64; 4]>,
    pub outside: bool,
}

/// The window's choice of the file's layers ([`Query::Layers`]): how many of the file's layers are
/// off in it, and a key of the choice, equal for equal choices (the key View's tile store keys the
/// pictures of that choice by, the same in every process).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Layers {
    pub off: usize,
    pub key: u64,
}

/// A frame a window holds for a finder ([`Query::Held`]): its page (from 1); the frame as dragged
/// (left, bottom, right, top, the page's default user space, in the copy of a repeat it was dragged
/// in); the same at home (left, top, right, bottom, points of the page as shown: what is read); how
/// far its reading is; whether it has read for View's delay before "Reading…" shows or longer; the
/// part of its calls made in whole percent, at most 99, where it has more than one; why it failed,
/// once it has; and whether its pop-ups are the extension's own by [`Response::Showing`] or
/// [`Response::PlanShowing`] (`showing`), false again as soon as the frame is read anew.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Held {
    pub page: usize,
    pub rect: [f64; 4],
    pub home: [f64; 4],
    pub state: HeldState,
    pub late: bool,
    pub percent: Option<usize>,
    pub failed: Option<Failure>,
    #[serde(default)]
    pub showing: bool,
}

/// How far the reading of a frame held is.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum HeldState {
    /// For the memory: a frame of more than one call waits for the window's picture. Or for the
    /// census of the file, where its plates cannot be counted without it.
    Waiting,
    Reading,
    /// Read: its output has come by [`Request::Found`].
    Read,
    Failed,
}

/// A file format an extension reads: its id, its name as it is
/// shown (plain text), the file name extensions it is told by (lowercase, no dot), the leading
/// bytes it is told by, any one of them, and what its files hold. View gives it a file that
/// begins as a PDF only where it says so ([`Gives::Pdf`]). A format whose files go to a command is told
/// by its extensions alone; one that opens may name the same extension, another that goes to a command
/// may not (the crate's page, "Which files come").
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormatDecl {
    pub id: String,
    pub name: String,
    #[serde(default)]
    pub extensions: Vec<String>,
    #[serde(default)]
    pub starts: Vec<Start>,
    pub gives: Gives,
    /// (0.55) Its reader draws a page turned by any angle ([`Request::Draw`]'s `turn`): of a format with
    /// [`Gives::Pages`]. Where it does not, the pages of its files are shown upright alone. A PDF the
    /// extension makes can always be turned: View draws it.
    #[serde(default)]
    pub turns: bool,
}

/// Bytes a format's file has at `at`. In a file longer than a PDF may be (2 GiB) they are looked for
/// in the first 1 MiB alone: one told by bytes past it is refused there as a PDF too long.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Start {
    pub at: u32,
    pub bytes: Vec<u8>,
}

/// What a format's files hold.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Gives {
    /// Pages of inks: a document.
    Pages,
    /// No document: View runs the command `id` with `{ "path": <the file> }` in the window the
    /// file came to. A built-in extension's or a module's
    /// alone. Where a format that opens names the extension too, the way the file comes decides,
    /// and which of the two is on (the crate's page, "Which files come").
    Command {
        id: String,
        /// (0.40) The files of one act of the person come together, `{ "path": [<file>, ..] }`: an array
        /// for one file too, in the order the system gave them.
        #[serde(default)]
        several: bool,
    },
    /// A PDF the extension makes of the file ([`Request::Make`]). A built-in extension's or a
    /// module's alone.
    Pdf {
        /// It is also asked about files that have a PDF's header (`%PDF-` in the first 1024 bytes), by
        /// the extension of the file's name alone ([`Request::TakesPdf`]): it then declares at least one
        /// extension.
        #[serde(default)]
        from_pdf: bool,
        /// Every page the extension makes is of lines; View draws them itself, thin and smooth on the
        /// pixels of the display. Letters, solids and dashes are shown where the page tells of them
        /// (the crate's page, "A page of lines").
        #[serde(default)]
        lines: bool,
    },
}

/// What a file holds, as [`Gives`] says.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum Described {
    Pages(Sheets),
}

/// The most pages and inks of a file ([`Sheets`]).
pub const PAGES_MAX: usize = 10_000;
pub const INKS_MAX: usize = 64;
/// The most remarks of a made PDF View shows ([`Response::Made`]); what goes over it goes from the
/// notes first, then from the warnings.
pub const REMARKS_MAX: usize = 100;
/// The longest name of a page, an ink or a format, bytes of UTF-8.
pub const NAME_MAX: usize = 255;

/// (0.48) The files of a format beside the opened one ([`Query::FilesBeside`]).
#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FilesBeside {
    /// By name, those added last.
    pub files: Vec<Neighbor>,
    /// There are more than are listed.
    pub more: bool,
    /// Why the folder was not listed: then `files` is the opened one and those added.
    pub closed: Option<Closed>,
}

/// (0.48) A file listed. A number belongs to one file as long as the document is open, over a reload
/// and a description anew; that of a file gone is given to no other.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Neighbor {
    /// For [`Reach::read`]; 0 is the opened file.
    pub file: u32,
    /// As the system writes it.
    pub name: String,
    /// The person picked it, of any folder.
    pub added: bool,
}

/// (0.48) What stands under a name or a number ([`Query::FileNamed`], [`Query::FileOf`]). None of it is a
/// failure.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case", deny_unknown_fields)]
pub enum FileBeside {
    There {
        file: u32,
        length: u64,
        /// When it was last changed, nanoseconds since 1970; none where the system tells none or an
        /// earlier time.
        modified: Option<u64>,
    },
    /// No such file.
    Absent,
    /// It is there, but over what this call may still read: by [`Query::FileNamed`] alone.
    Large { length: u64 },
    /// It is there and is no plain file, or the system does not let it be read; or the folder is not to
    /// be looked into.
    Closed(Closed),
}

/// (0.48) Why a file or a folder is not looked into.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Closed {
    /// The system hands over the opened file alone, so nobody can tell what else is there.
    Portal,
    /// The person or the system refused, or it is a link, a folder, a pipe, a device.
    Refused,
}

/// The pages of a file and the inks they hold, at least one page and one ink; at most
/// [`PAGES_MAX`] and [`INKS_MAX`], and no name over [`NAME_MAX`].
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheets {
    pub pages: Vec<Sheet>,
    pub inks: Vec<SheetInk>,
    /// (0.48) The extension's own JSON about this document, which View does not read and gives back by
    /// [`Query::About`]; at most [`SHEETS_ABOUT_MAX`]. No question is asked by it.
    #[serde(default)]
    pub about: Option<Value>,
}

/// A page: its name, its size in points, and its bleed and trim boxes in points from its top left
/// corner, y down (left, top, right, bottom); `inks` the places of its inks in [`Sheets::inks`].
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Sheet {
    #[serde(default)]
    pub name: Option<String>,
    pub size: [f64; 2],
    #[serde(default)]
    pub bleed: Option<[f64; 4]>,
    #[serde(default)]
    pub trim: Option<[f64; 4]>,
    pub inks: Vec<u32>,
    /// (0.48) Where the top left corner of the opened file's own page lies on this one, points from the
    /// top left corner, y down: what stays at its place on the screen where the page is described anew
    /// with another size.
    #[serde(default)]
    pub anchor: [f64; 2],
}

/// An ink: `Cyan`, `Magenta`, `Yellow` and `Black` are the process inks, any other name a spot
/// ink; `cmyk` a spot ink's equivalent at 100 %, tenths of a percent.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SheetInk {
    pub name: String,
    #[serde(default)]
    pub cmyk: Option<[u32; 4]>,
}

#[cfg(test)]
mod tests {
    use super::*;

    /// the WIT package names the version of [`INTERFACE`].
    #[test]
    fn the_wit_package_has_the_interface_version() {
        let package = WIT
            .lines()
            .find_map(|line| line.trim().strip_prefix("package "))
            .expect("a package line");
        assert_eq!(
            package,
            format!("ifpdf:view-extension@{};", package_version())
        );
    }

    /// A declaration written before 0.18 names no place of its pages of settings: behind the row.
    #[test]
    fn a_page_of_settings_with_no_place_stands_behind_the_row() {
        let mut written = serde_json::to_value(Declaration::default()).expect("it is written");
        written["settings_tabs"] = serde_json::json!([{ "id": "shop.settings", "title": "shop" }]);
        let read: Declaration = serde_json::from_value(written).expect("it is read");
        let page = SettingsTabDecl {
            id: "shop.settings".to_string(),
            title: "shop".to_string(),
            place: SettingsPlace::Page,
        };
        assert_eq!(read.settings_tabs, [page]);
    }

    /// a native value has no JSON, as a query and as an answer, either way;
    /// it holds its own type alone and equals itself alone.
    #[test]
    fn a_native_value_has_no_json() {
        let native = Native::new(7_u32);
        let refused = |written: serde_json::Result<String>| {
            written.is_err_and(|error| error.to_string().contains(NO_JSON))
        };
        assert!(refused(serde_json::to_string(&Query::Native(
            native.clone()
        ))));
        assert!(refused(serde_json::to_string(&Answer::Native(
            native.clone()
        ))));
        for value in ["null", "7", "{}", "[]"] {
            let text = format!(r#"{{"native":{value}}}"#);
            assert!(serde_json::from_str::<Query>(&text).is_err(), "{text}");
            assert!(serde_json::from_str::<Answer>(&text).is_err(), "{text}");
        }
        assert_eq!(native.of::<u32>(), Some(&7));
        assert_eq!(native.of::<u64>(), None);
        assert_eq!(native, native.clone());
        assert_ne!(native, Native::new(7_u32));
    }

    /// shapes View cannot hold are refused, never cut short; and the same value alone is
    /// equal, or a copy made at every poll would look kept.
    #[test]
    fn shapes_refused() {
        let square = |at: f64| vec![[at, 0.0], [at + 1.0, 0.0], [at + 1.0, 1.0], [at, 1.0]];
        let group = |outlines: Vec<Vec<[f64; 2]>>| AreaGroup {
            rule: FillRule::NonZero,
            objects: vec![outlines],
        };
        // Ten points in two groups, over a limit of nine and not of ten.
        let ten = || {
            let triangle = vec![[0.0, 0.0], [1.0, 0.0], [0.0, 1.0]];
            let line = vec![[0.0, 0.0], [1.0, 0.0], [2.0, 0.0]];
            vec![group(vec![square(0.0), triangle]), group(vec![line])]
        };
        assert!(AreaShapes::within(ten(), 10).is_ok());
        assert_eq!(
            AreaShapes::within(ten(), 9),
            Err(Failure::new("areas.points")
                .arg("points", 10)
                .arg("most", 9))
        );
        for bad in [f64::NAN, f64::INFINITY] {
            let mut outline = square(0.0);
            outline[2][1] = bad;
            let refused = AreaShapes::new(vec![group(vec![square(0.0)]), group(vec![outline])]);
            let refused = refused.expect_err("a number that is not finite");
            assert_ne!(refused.key, "areas.points");
        }
        let many = |count| AreaShapes::new(vec![group(vec![square(0.0)]); count]);
        assert!(many(AreaShapes::GROUPS_MAX).is_ok());
        let refused = many(AreaShapes::GROUPS_MAX + 1).expect_err("too many groups");
        assert_ne!(refused.key, "areas.points");

        let shapes = AreaShapes::new(ten()).expect("the shapes");
        assert_eq!(shapes, shapes.clone());
        assert_ne!(shapes, AreaShapes::new(ten()).expect("the same shapes"));
    }
}
