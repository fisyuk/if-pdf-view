//! What the engine said of a page while drawing it:
//! its notes, its record of each object it left out
//! and of each it drew with a repair, kept by the cache's page key.
//!
//! A note is a reason, not an object: the engine gives one note per code and text on a page, so
//! three objects left out for one reason give one note. An [`Omission`] is an object: the engine
//! gives one per occurrence it leaves out. A [`Repair`] is an object and one cause; the repairs
//! of one reason, code and text are a [`Defect`]. The objects a note concerns that the page draws
//! as written are a third set, of records of the type [`Repair`] that are no repairs and enter none
//! of their lists. The
//! engine's texts are kept word for word; nothing here rewrites them.

use std::collections::HashMap;
use std::hash::{Hash, Hasher};
use std::sync::Arc;

use ifpdf_model::RepairedSet;

/// The engine's code of the smoothing of one call (`ifpdf_preview::NO_AA`): not the page's.
pub(crate) const NO_AA: &str = ifpdf_preview::NO_AA;

/// The engine's code of a note on optional content ([`PageNote::of_optional_content`]).
const OPTIONAL_CONTENT: &str = "pdf.oc";

/// One note of the engine on a page: its code, its text word for word, the object it names, and that
/// object's name where it is a layer.
/// Whether it stands for an object not drawn is the record's to say ([`PageNotes::carried`]),
/// never its words'.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PageNote {
    code: String,
    text: String,
    object: Option<[u32; 2]>,
    layer: Option<String>,
}

impl PageNote {
    /// The note of the engine's `code` and `text` on the object `object` (its number and
    /// generation); the text is kept as it is.
    pub fn new(code: impl Into<String>, text: impl Into<String>, object: Option<[u32; 2]>) -> Self {
        PageNote {
            code: code.into(),
            text: text.into(),
            object,
            layer: None,
        }
    }

    /// The same on a layer of the name `name`; an empty one is none.
    pub fn with_layer(mut self, name: impl Into<String>) -> Self {
        self.layer = Some(name.into()).filter(|name| !name.is_empty());
        self
    }

    /// The engine's code: for [`PageNotes::carried`] and the store, never shown.
    ///
    pub fn code(&self) -> &str {
        &self.code
    }

    /// The engine's text, word for word.
    pub fn text(&self) -> &str {
        &self.text
    }

    /// The number and generation of the object the engine names.
    pub fn object(&self) -> Option<[u32; 2]> {
        self.object
    }

    /// The name of the layer the note is on: of an optional content group (`/Type /OCG`), read from
    /// the file with the note, for a layer missing from the file's `/OCGs` is in no list of layers.
    /// `None` for a membership dictionary, a dictionary of no type and a layer without a name.
    pub fn layer(&self) -> Option<&str> {
        self.layer.as_deref()
    }

    /// Whether the note is on a layer or a rule over layers it names: its place is that of their
    /// content on the page ([`crate::Painted::layer`]).
    pub fn of_optional_content(&self) -> bool {
        self.code == OPTIONAL_CONTENT && self.object.is_some()
    }
}

/// Whether the note's text `note` stands for a record's `record`: the same text, or that text
/// whole and the engine's tail " (more such cases: N)" after it, on the one note of the seventeenth
/// operator of a text and all after it.
///
fn stands_for(note: &str, record: &str) -> bool {
    note.strip_prefix(record)
        .is_some_and(|rest| rest.is_empty() || is_tail(rest))
}

fn is_tail(text: &str) -> bool {
    (text.strip_prefix(" (more such cases: "))
        .and_then(|rest| rest.strip_suffix(')'))
        .is_some_and(|count| !count.is_empty() && count.bytes().all(|digit| digit.is_ascii_digit()))
}

/// The name of the layer `id` of `document`: the text of the `/Name` of an optional content group;
/// `None` for any other object, a missing or an empty name, or an object that cannot be read.
pub(crate) fn layer_name(
    document: &ifpdf_model::Document,
    id: ifpdf_model::ObjId,
) -> Option<String> {
    use ifpdf_model::Object;
    let group = document.value(id).ok()??;
    let read = |key: &[u8]| match group.dict()?.get(key)? {
        Object::Ref(id) => document.value(*id).ok()??.object().cloned(),
        object => Some(object.clone()),
    };
    if read(b"Type")?.as_name() != Some(b"OCG") {
        return None;
    }
    match read(b"Name")? {
        Object::Str(bytes) => Some(ifpdf_model::text(&bytes)).filter(|name| !name.is_empty()),
        _ => None,
    }
}

/// The kind of an object the engine left out or repaired: View's own, one per kind of the
/// engine's record, and [`Kind::Other`] for a kind the engine adds later.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    Fill,
    Stroke,
    FillStroke,
    Text,
    Image,
    InlineImage,
    Form,
    Shading,
    Annotation,
    Stream,
    XObject,
    Other,
}

impl Kind {
    /// Every kind, [`Kind::Other`] last.
    pub const ALL: [Kind; 12] = [
        Kind::Fill,
        Kind::Stroke,
        Kind::FillStroke,
        Kind::Text,
        Kind::Image,
        Kind::InlineImage,
        Kind::Form,
        Kind::Shading,
        Kind::Annotation,
        Kind::Stream,
        Kind::XObject,
        Kind::Other,
    ];

    /// View's name of the kind: its message is `omitted-kind-<name>`, and the store and the MCP
    /// output carry it.
    pub fn name(self) -> &'static str {
        match self {
            Kind::Fill => "fill",
            Kind::Stroke => "stroke",
            Kind::FillStroke => "fill-stroke",
            Kind::Text => "text",
            Kind::Image => "image",
            Kind::InlineImage => "inline-image",
            Kind::Form => "form",
            Kind::Shading => "shading",
            Kind::Annotation => "annotation",
            Kind::Stream => "stream",
            Kind::XObject => "xobject",
            Kind::Other => "other",
        }
    }

    /// The kind of the name `name` ([`Kind::name`]); [`Kind::Other`] for a name not known.
    pub fn of_name(name: &str) -> Kind {
        (Kind::ALL.into_iter())
            .find(|kind| kind.name() == name)
            .unwrap_or(Kind::Other)
    }

    /// View's kind of the engine's.
    fn of_engine(kind: ifpdf_model::Painted) -> Kind {
        use ifpdf_model::Painted;
        match kind {
            Painted::Fill => Kind::Fill,
            Painted::Stroke => Kind::Stroke,
            Painted::FillStroke => Kind::FillStroke,
            Painted::Text => Kind::Text,
            Painted::Image => Kind::Image,
            Painted::InlineImage => Kind::InlineImage,
            Painted::Form => Kind::Form,
            Painted::Shading => Kind::Shading,
            Painted::Annotation => Kind::Annotation,
            Painted::Stream => Kind::Stream,
            Painted::XObject => Kind::XObject,
            _ => Kind::Other,
        }
    }
}

/// The engine's warning code of a record whose object is of a kind the engine does not draw yet:
/// born with records of its
/// new reason ([`Reason::Unmodeled`]) and with some of other reasons, a font or an annotation's
/// appearance the engine does not draw yet. See [`Omission::not_drawn_yet`].
pub const NOT_DRAWN_YET_CODE: &str = "render.unmodelled";

/// Why the engine left an object out: View's own reason, one per id of the engine's closed list,
/// and [`Reason::Other`] for an id this View does not know. [`Reason::Other`] has no text
/// of View's: the engine's text stands for it.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Reason {
    Operands,
    Unparsed,
    Misplaced,
    Font,
    FontMissing,
    ResourceMissing,
    ResourceKind,
    ExternalFile,
    Form,
    FormLoop,
    Group,
    ImageDict,
    ImageData,
    MaskDropped,
    Color,
    Shading,
    Place,
    AnnotationRect,
    AnnotationAppearance,
    Matrix,
    Cut,
    Draft,
    Limit,
    StreamData,
    Pattern,
    Unmodeled,
    Other,
}

impl Reason {
    /// Every reason this View knows, without [`Reason::Other`]: each has the message
    /// `omitted-reason-<name>`.
    pub const ALL: [Reason; 26] = [
        Reason::Operands,
        Reason::Unparsed,
        Reason::Misplaced,
        Reason::Font,
        Reason::FontMissing,
        Reason::ResourceMissing,
        Reason::ResourceKind,
        Reason::ExternalFile,
        Reason::Form,
        Reason::FormLoop,
        Reason::Group,
        Reason::ImageDict,
        Reason::ImageData,
        Reason::MaskDropped,
        Reason::Color,
        Reason::Shading,
        Reason::Place,
        Reason::AnnotationRect,
        Reason::AnnotationAppearance,
        Reason::Matrix,
        Reason::Cut,
        Reason::Draft,
        Reason::Limit,
        Reason::StreamData,
        Reason::Pattern,
        Reason::Unmodeled,
    ];

    /// The reason of the engine's id `id` (`ifpdf_model::REASONS`); [`Reason::Other`] for an id
    /// this View does not know.
    pub fn of(id: &str) -> Reason {
        match id {
            "operands" => Reason::Operands,
            "unparsed" => Reason::Unparsed,
            "misplaced" => Reason::Misplaced,
            "font" => Reason::Font,
            "font_missing" => Reason::FontMissing,
            "resource_missing" => Reason::ResourceMissing,
            "resource_kind" => Reason::ResourceKind,
            "external_file" => Reason::ExternalFile,
            "form" => Reason::Form,
            "form_loop" => Reason::FormLoop,
            "group" => Reason::Group,
            "image_dict" => Reason::ImageDict,
            "image_data" => Reason::ImageData,
            "mask_dropped" => Reason::MaskDropped,
            "colour" => Reason::Color,
            "shading" => Reason::Shading,
            "place" => Reason::Place,
            "annotation_rect" => Reason::AnnotationRect,
            "annotation_appearance" => Reason::AnnotationAppearance,
            "matrix" => Reason::Matrix,
            "cut" => Reason::Cut,
            "draft" => Reason::Draft,
            "limit" => Reason::Limit,
            "stream_data" => Reason::StreamData,
            "pattern" => Reason::Pattern,
            "unmodelled" => Reason::Unmodeled,
            _ => Reason::Other,
        }
    }

    /// View's name of the reason: the engine's id with `-` for `_`, but View's own names `color`
    /// for the color reason and `unmodeled` for [`Reason::Unmodeled`], and `other` for
    /// [`Reason::Other`]. Its message is `omitted-reason-<name>`; the MCP output carries it.
    pub fn name(self) -> &'static str {
        match self {
            Reason::Operands => "operands",
            Reason::Unparsed => "unparsed",
            Reason::Misplaced => "misplaced",
            Reason::Font => "font",
            Reason::FontMissing => "font-missing",
            Reason::ResourceMissing => "resource-missing",
            Reason::ResourceKind => "resource-kind",
            Reason::ExternalFile => "external-file",
            Reason::Form => "form",
            Reason::FormLoop => "form-loop",
            Reason::Group => "group",
            Reason::ImageDict => "image-dict",
            Reason::ImageData => "image-data",
            Reason::MaskDropped => "mask-dropped",
            Reason::Color => "color",
            Reason::Shading => "shading",
            Reason::Place => "place",
            Reason::AnnotationRect => "annotation-rect",
            Reason::AnnotationAppearance => "annotation-appearance",
            Reason::Matrix => "matrix",
            Reason::Cut => "cut",
            Reason::Draft => "draft",
            Reason::Limit => "limit",
            Reason::StreamData => "stream-data",
            Reason::Pattern => "pattern",
            Reason::Unmodeled => "unmodeled",
            Reason::Other => "other",
        }
    }
}

/// What the engine did to draw an object the file gives against the standard: View's own reason,
/// one per id of the engine's closed list of repairs, and [`RepairReason::Other`] for an id this
/// View does not know. A type of its own beside [`Reason`]: an id of the two lists may mean two
/// things (`operands`: missing there, read another way here).
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum RepairReason {
    ColorSpace,
    Color,
    GraphicsState,
    TextState,
    Font,
    Operands,
    Misplaced,
    ResourceKind,
    ImageDict,
    ImageData,
    Shading,
    Annotation,
    Other,
}

impl RepairReason {
    /// Every reason this View knows, without [`RepairReason::Other`]: each has the message
    /// `repaired-reason-<name>`.
    pub const ALL: [RepairReason; 12] = [
        RepairReason::ColorSpace,
        RepairReason::Color,
        RepairReason::GraphicsState,
        RepairReason::TextState,
        RepairReason::Font,
        RepairReason::Operands,
        RepairReason::Misplaced,
        RepairReason::ResourceKind,
        RepairReason::ImageDict,
        RepairReason::ImageData,
        RepairReason::Shading,
        RepairReason::Annotation,
    ];

    /// The reason of the engine's id `id` (`ifpdf_model::REPAIR_REASONS`);
    /// [`RepairReason::Other`] for an id this View does not know.
    pub fn of(id: &str) -> RepairReason {
        match id {
            "colour_space" => RepairReason::ColorSpace,
            "colour" => RepairReason::Color,
            "graphics_state" => RepairReason::GraphicsState,
            "text_state" => RepairReason::TextState,
            "font" => RepairReason::Font,
            "operands" => RepairReason::Operands,
            "misplaced" => RepairReason::Misplaced,
            "resource_kind" => RepairReason::ResourceKind,
            "image_dict" => RepairReason::ImageDict,
            "image_data" => RepairReason::ImageData,
            "shading" => RepairReason::Shading,
            "annotation" => RepairReason::Annotation,
            _ => RepairReason::Other,
        }
    }

    /// View's name of the reason, and `other` for [`RepairReason::Other`]. Its message is
    /// `repaired-reason-<name>`; the MCP output carries it.
    pub fn name(self) -> &'static str {
        match self {
            RepairReason::ColorSpace => "color-space",
            RepairReason::Color => "color",
            RepairReason::GraphicsState => "graphics-state",
            RepairReason::TextState => "text-state",
            RepairReason::Font => "font",
            RepairReason::Operands => "operands",
            RepairReason::Misplaced => "misplaced",
            RepairReason::ResourceKind => "resource-kind",
            RepairReason::ImageDict => "image-dict",
            RepairReason::ImageData => "image-data",
            RepairReason::Shading => "shading",
            RepairReason::Annotation => "annotation",
            RepairReason::Other => "other",
        }
    }
}

/// A place in the content: the stream that holds it and the offset in the stream's decoded data,
/// each where the engine gives it.
pub(crate) type Place = (Option<[u32; 2]>, Option<u64>);

/// What the engine says of one object, whichever set it is of: its kind, the engine's reason id
/// as given (so a later View maps an id it has learned), the clause of ISO 32000-2, the code and
/// text of the note born with it, its bounds, its object, and the place of its painting operator,
/// which tells it from another object of the same fields and is never shown.
///
/// Two are equal when every field is, the bounds by the bits of their numbers: a record read from
/// disk equals the engine's next one, and the union does not double it. The strings are shared:
/// the records of one defect hold one text.
#[derive(Clone, Debug)]
pub(crate) struct Told {
    pub(crate) kind: Kind,
    pub(crate) reason: Arc<str>,
    pub(crate) clause: Option<Arc<str>>,
    pub(crate) code: Arc<str>,
    pub(crate) text: Arc<str>,
    pub(crate) bounds: Option<[f64; 4]>,
    pub(crate) object: Option<[u32; 2]>,
    pub(crate) place: Place,
}

impl Told {
    /// The bounds as the bits of their numbers: the key of equality and hashing.
    fn bounds_bits(&self) -> Option<[u64; 4]> {
        (self.bounds).map(|bounds| bounds.map(f64::to_bits))
    }

    /// Every field, for equality and hashing.
    fn key(&self) -> impl Eq + Hash {
        (
            self.kind,
            &self.reason,
            &self.clause,
            &self.code,
            &self.text,
            self.bounds_bits(),
            self.object,
            self.place,
        )
    }
}

impl PartialEq for Told {
    fn eq(&self, other: &Self) -> bool {
        self.key() == other.key()
    }
}

impl Eq for Told {}

impl Hash for Told {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.key().hash(state);
    }
}

/// The number and generation of the engine's object id.
fn numbers(id: ifpdf_model::ObjId) -> [u32; 2] {
    [id.num, u32::from(id.r#gen)]
}

/// The engine's place as View keeps it.
fn place(stream: Option<ifpdf_model::ObjId>, offset: Option<usize>) -> Place {
    (
        stream.map(numbers),
        offset.map(|offset| u64::try_from(offset).unwrap_or(u64::MAX)),
    )
}

/// The engine's box as View keeps it.
fn sides(rect: ifpdf_model::Rect) -> [f64; 4] {
    [rect.left, rect.bottom, rect.right, rect.top]
}

/// One object the engine left out of a page, as View keeps it: what the engine says of it,
/// and whether it is left out wholly. Two omissions are equal when every field is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Omission {
    told: Told,
    whole: bool,
}

/// One object the engine drew with a repair, under one cause: what the engine says
/// of it, and the place of what was skipped or replaced. An object with two causes has two
/// repairs; the cause tells them apart ([`Defect::objects`]) and is never shown.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Repair {
    told: Told,
    cause: Place,
}

/// The calls and the readers of what the engine says of one object, the same for both records.
macro_rules! told {
    ($record:ident) => {
        impl $record {
            /// The same with the clause `clause`.
            pub fn with_clause(mut self, clause: impl Into<Arc<str>>) -> Self {
                self.told.clause = Some(clause.into());
                self
            }

            /// The same with the bounds `bounds`: left, bottom, right, top, in points of the
            /// page's default user space.
            pub fn with_bounds(mut self, bounds: [f64; 4]) -> Self {
                self.told.bounds = Some(bounds);
                self
            }

            /// The same on the object `object` (its number and generation).
            pub fn with_object(mut self, object: [u32; 2]) -> Self {
                self.told.object = Some(object);
                self
            }

            /// The same painted by the operator at `offset` in the decoded data of the content
            /// stream `stream` (its number and generation).
            pub fn at(
                mut self,
                stream: impl Into<Option<[u32; 2]>>,
                offset: impl Into<Option<u64>>,
            ) -> Self {
                self.told.place = (stream.into(), offset.into());
                self
            }

            /// The kind of the object.
            pub fn kind(&self) -> Kind {
                self.told.kind
            }

            /// The engine's reason id as given: for the store, never shown.
            pub fn reason_id(&self) -> &str {
                &self.told.reason
            }

            /// The clause of ISO 32000-2 that names the defect, where one does.
            pub fn clause(&self) -> Option<&str> {
                self.told.clause.as_deref()
            }

            /// The code of the note born with the record: for the store and the note it
            /// carries, never shown.
            pub fn code(&self) -> &str {
                &self.told.code
            }

            /// The engine's text of the object, word for word.
            pub fn text(&self) -> &str {
                &self.told.text
            }

            /// The object's box: left, bottom, right, top, in points of the page's default user
            /// space, unrotated, before clipping; `None` where the engine does not know it.
            pub fn bounds(&self) -> Option<[f64; 4]> {
                self.told.bounds
            }

            /// The number and generation of the object.
            pub fn object(&self) -> Option<[u32; 2]> {
                self.told.object
            }

            /// The place of the painting operator, the stream and the offset, each where the
            /// engine gives it: it tells one object from another, and is never shown.
            pub fn place(&self) -> (Option<[u32; 2]>, Option<u64>) {
                self.told.place
            }

            /// Whether `note` was born with the record, or stands for it among others: the same
            /// code, and a text that stands for the record's ([`stands_for`]).
            fn carries(&self, note: &PageNote) -> bool {
                *self.told.code == *note.code && stands_for(&note.text, &self.told.text)
            }
        }
    };
}

told!(Omission);
told!(Repair);

impl Omission {
    /// An object of `kind` left out wholly for the engine's reason id `reason`, born with the
    /// note of `code` and `text`; no clause, bounds, object or place until given by the calls
    /// below.
    pub fn new(
        kind: Kind,
        reason: impl Into<Arc<str>>,
        code: impl Into<Arc<str>>,
        text: impl Into<Arc<str>>,
    ) -> Self {
        Omission {
            told: Told::new(kind, reason.into(), code.into(), text.into()),
            whole: true,
        }
    }

    /// The same left out in part: a mask not applied while its object is drawn.
    pub fn in_part(self) -> Self {
        Omission {
            whole: false,
            ..self
        }
    }

    /// The engine's record as View keeps it.
    fn of_engine(record: &ifpdf_model::Omitted) -> Self {
        Omission {
            told: Told {
                kind: Kind::of_engine(record.kind),
                reason: record.reason.into(),
                clause: record.clause.map(Arc::from),
                code: record.code.into(),
                text: record.text.as_str().into(),
                bounds: record.bounds.map(sides),
                object: record.object.map(numbers),
                place: place(record.stream, record.offset),
            },
            whole: record.whole,
        }
    }

    /// View's reason, of the engine's id.
    pub fn reason(&self) -> Reason {
        Reason::of(&self.told.reason)
    }

    /// Whether the engine left the object out because it does not draw its kind yet, by its
    /// reason id ([`Reason::Unmodeled`]) or by the warning born with the record:
    ///
    /// the file is not at fault, the object is in it and prints; only the
    /// screen lacks it.
    pub fn not_drawn_yet(&self) -> bool {
        self.reason() == Reason::Unmodeled || self.code() == NOT_DRAWN_YET_CODE
    }

    /// Whether the object is left out wholly; `false` for a mask not applied while its object
    /// is drawn.
    pub fn whole(&self) -> bool {
        self.whole
    }
}

impl Repair {
    /// An object of `kind` drawn with a repair for the engine's reason id `reason`, born with
    /// the note of `code` and `text`; no clause, bounds, object, place or cause until given.
    pub fn new(
        kind: Kind,
        reason: impl Into<Arc<str>>,
        code: impl Into<Arc<str>>,
        text: impl Into<Arc<str>>,
    ) -> Self {
        Repair {
            told: Told::new(kind, reason.into(), code.into(), text.into()),
            cause: (None, None),
        }
    }

    /// The same caused by what stands at `offset` in the decoded data of the content stream
    /// `stream` (its number and generation).
    pub fn caused(
        self,
        stream: impl Into<Option<[u32; 2]>>,
        offset: impl Into<Option<u64>>,
    ) -> Self {
        Repair {
            cause: (stream.into(), offset.into()),
            ..self
        }
    }

    /// The engine's record as View keeps it.
    fn of_engine(record: &ifpdf_model::Repaired) -> Self {
        Repair {
            told: Told {
                kind: Kind::of_engine(record.kind),
                reason: record.reason.into(),
                clause: record.clause.map(Arc::from),
                code: record.code.into(),
                text: Arc::clone(&record.text),
                bounds: record.bounds.map(sides),
                object: record.object.map(numbers),
                place: place(record.stream, record.offset),
            },
            cause: place(record.cause_stream, record.cause_offset),
        }
    }

    /// View's reason, of the engine's id.
    pub fn reason(&self) -> RepairReason {
        RepairReason::of(&self.told.reason)
    }
}

impl Told {
    fn new(kind: Kind, reason: Arc<str>, code: Arc<str>, text: Arc<str>) -> Self {
        Told {
            kind,
            reason,
            clause: None,
            code,
            text,
            bounds: None,
            object: None,
            place: (None, None),
        }
    }
}

/// A record as the store writes and reads it, one form for every set: what the engine says of the
/// object, an omission's `whole` and a repair's cause.
pub(crate) trait Record: Clone + Eq + Hash {
    /// Whether the record has a cause of its own, and no `whole`.
    const CAUSED: bool;
    fn told(&self) -> &Told;
    fn whole(&self) -> bool;
    fn cause(&self) -> Place;
    fn of(told: Told, whole: bool, cause: Place) -> Self;
}

impl Record for Omission {
    const CAUSED: bool = false;

    fn told(&self) -> &Told {
        &self.told
    }

    fn whole(&self) -> bool {
        self.whole
    }

    fn cause(&self) -> Place {
        (None, None)
    }

    fn of(told: Told, whole: bool, _: Place) -> Self {
        Omission { told, whole }
    }
}

impl Record for Repair {
    const CAUSED: bool = true;

    fn told(&self) -> &Told {
        &self.told
    }

    fn whole(&self) -> bool {
        false
    }

    fn cause(&self) -> Place {
        self.cause
    }

    fn of(told: Told, _: bool, cause: Place) -> Self {
        Repair { told, cause }
    }
}

/// The records of one of the engine's sets: a multiset in the engine's order, and its count by
/// reason id of the records past its list.
#[derive(Clone, Debug, PartialEq, Eq)]
struct Records<T> {
    list: Vec<T>,
    more: Vec<(String, u64)>,
}

impl<T> Default for Records<T> {
    fn default() -> Self {
        Records {
            list: Vec::new(),
            more: Vec::new(),
        }
    }
}

impl<T: Clone + Eq + Hash> Records<T> {
    /// The records `list` in their order, repeats kept, and the counts `more` by reason id, a
    /// repeated id's counts added.
    fn new(
        list: impl IntoIterator<Item = T>,
        more: impl IntoIterator<Item = (String, u64)>,
    ) -> Self {
        let mut set = Records {
            list: list.into_iter().collect(),
            more: Vec::new(),
        };
        for (reason, count) in more {
            match set.more.iter_mut().find(|(id, _)| *id == reason) {
                Some((_, sum)) => *sum = sum.saturating_add(count),
                None => set.more.push((reason, count)),
            }
        }
        set.more.sort();
        set
    }

    fn is_empty(&self) -> bool {
        self.list.is_empty() && self.more.is_empty()
    }

    /// The union with the set of another call; whether this one gained.
    ///
    /// - The list, a multiset: each distinct record is kept as many times as the set that holds
    ///   it most often; the occurrences this set lacks are appended in `other`'s order. An equal
    ///   list, the engine contract's common case, costs one comparison. A union only appends, so
    ///   a record's index never changes.
    /// - `more`: per reason id the larger count.
    fn union(&mut self, other: &Self) -> bool {
        let mut gained = false;
        if self.list != other.list {
            let mut here: HashMap<&T, usize> = HashMap::new();
            for record in &self.list {
                *here.entry(record).or_default() += 1;
            }
            let mut seen: HashMap<&T, usize> = HashMap::new();
            let mut lacked = Vec::new();
            for record in &other.list {
                let seen = seen.entry(record).or_default();
                *seen += 1;
                if *seen > here.get(record).copied().unwrap_or(0) {
                    lacked.push(record.clone());
                }
            }
            gained |= !lacked.is_empty();
            self.list.extend(lacked);
        }
        for (reason, count) in &other.more {
            match self.more.iter_mut().find(|(id, _)| id == reason) {
                Some((_, here)) if *here >= *count => {}
                Some((_, here)) => {
                    *here = *count;
                    gained = true;
                }
                None => {
                    self.more.push((reason.clone(), *count));
                    self.more.sort();
                    gained = true;
                }
            }
        }
        gained
    }
}

/// The repairs of one reason, code and text. Its number is its place in
/// [`PageNotes::defects`], from 1; it never changes.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Defect {
    first: usize,
    objects: Vec<usize>,
    cut: bool,
}

impl Defect {
    /// The place of its first repair in [`PageNotes::repairs`], for its reason, clause and text.
    pub fn first(&self) -> usize {
        self.first
    }

    /// The places in [`PageNotes::repairs`] of its objects that stand, one repair for each: an
    /// object the set also holds as left out wholly does not. An object has a repair per
    /// cause, so of the repairs of one operator's place, box and object number those count whose
    /// cause is the first one's: a form placed twice at one spot is two objects. Two such
    /// placements that each have a cause of their own count as one: nothing in the records tells
    /// them from one object with two causes.
    pub fn objects(&self) -> &[usize] {
        &self.objects
    }

    /// Whether the engine may have counted objects of it that it does not list.
    pub fn cut(&self) -> bool {
        self.cut
    }
}

/// How far apart, in points, the sides of one object's box may stand in the two sets.
const SAME_BOX: f64 = 0.01;

/// What tells one painting operator from another: its place, or, for an object with no place (an
/// annotation), its number.
#[derive(PartialEq, Eq, Hash)]
enum Painter {
    At([u32; 2], u64),
    Object([u32; 2]),
}

impl Painter {
    /// The painter of an object; `None` where nothing tells it.
    fn of(told: &Told) -> Option<Painter> {
        match told.place {
            (Some(stream), Some(offset)) => Some(Painter::At(stream, offset)),
            _ => told.object.map(Painter::Object),
        }
    }
}

/// The boxes one painting operator was left out at, by their left sides.
#[derive(Default)]
struct Boxes {
    known: Vec<[f64; 4]>,
    /// An omission of it has no box: it may be at any.
    unknown: bool,
}

/// The objects a set holds as left out wholly, by their painting operators.
struct Gone(HashMap<Painter, Boxes>);

impl Gone {
    fn of(omissions: &[Omission]) -> Gone {
        let mut gone: HashMap<Painter, Boxes> = HashMap::new();
        for omission in omissions.iter().filter(|omission| omission.whole) {
            let Some(painter) = Painter::of(&omission.told) else {
                continue;
            };
            let boxes = gone.entry(painter).or_default();
            match omission.told.bounds {
                Some(bounds) => boxes.known.push(bounds),
                None => boxes.unknown = true,
            }
        }
        for boxes in gone.values_mut() {
            boxes.known.sort_by(|a, b| a[0].total_cmp(&b[0]));
        }
        Gone(gone)
    }

    /// Whether the object of `told` is one of them: the same painting operator, and the boxes
    /// equal within [`SAME_BOX`] or one of them unknown.
    fn holds(&self, told: &Told) -> bool {
        let Some(boxes) = Painter::of(told).and_then(|painter| self.0.get(&painter)) else {
            return false;
        };
        let Some(bounds) = told.bounds else {
            return true;
        };
        let from = (boxes.known).partition_point(|known| known[0] < bounds[0] - SAME_BOX);
        boxes.unknown
            || (boxes.known.iter().skip(from))
                .take_while(|known| known[0] <= bounds[0] + SAME_BOX)
                .any(|known| {
                    (known.iter().zip(bounds)).all(|(known, side)| (known - side).abs() <= SAME_BOX)
                })
    }
}

/// The records a note leads to ([`PageNotes::records`]), each list in the page's order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct NoteRecords {
    /// Places in [`PageNotes::omissions`].
    pub omissions: Vec<usize>,
    /// Objects of defects: the defect's place in [`PageNotes::defects`] and the object's in
    /// [`PageNotes::repairs`], one of [`Defect::objects`].
    pub objects: Vec<(usize, usize)>,
}

/// What the engine said of a page: its notes in the engine's order without repeats, and its three
/// sets of records, what it left out, what it drew with a repair and what a note
/// concerns that it drew as written ([`PageNotes::concerned`]). The defects of the repairs are found
/// when a set is built or gains, not at every picture.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct PageNotes {
    notes: Vec<PageNote>,
    omitted: Records<Omission>,
    repaired: Records<Repair>,
    noted: Records<Repair>,
    defects: Vec<Defect>,
    unlisted: Vec<RepairReason>,
    /// By digest, each once.
    profiles: Vec<CmykProfile>,
}

/// A CMYK profile the drawing met outside soft masks, other than the simulation profile
/// (`ifpdf_render::CmykSource`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CmykProfile {
    /// The SHA-256 of its bytes.
    pub sha256: [u8; 32],
    pub description: Option<String>,
    /// Every space with it was read as `DeviceCMYK`: false while the profiles are honored, and for
    /// a space the engine converts all the same (a `/Range` of its own).
    pub replaced: bool,
}

impl CmykProfile {
    /// The profiles of one call's objects; `kept` ([`crate::kept_intent`]) is left out where the
    /// whole of it was read as `DeviceCMYK`: under a given profile it converts nothing.
    pub(crate) fn of_engine(
        dependence: &ifpdf_render::OutputDependence,
        kept: Option<[u8; 32]>,
    ) -> Vec<CmykProfile> {
        (dependence.cmyk_sources.iter())
            .filter(|source| !source.equals_output)
            .filter(|source| !(source.replaced && Some(source.sha256) == kept))
            .map(|source| CmykProfile {
                sha256: source.sha256,
                description: source.description.clone(),
                replaced: source.replaced,
            })
            .collect()
    }
}

impl PageNotes {
    /// The notes of `notes` in their order, a repeat left out; no omission.
    pub fn new(notes: impl IntoIterator<Item = PageNote>) -> Self {
        let mut set = PageNotes::default();
        for note in notes {
            set.add(note);
        }
        set
    }

    /// The same with the omissions `omissions` in their order, repeats kept, and the counts
    /// `more` by reason id, a repeated id's counts added.
    pub fn with_omissions(
        self,
        omissions: impl IntoIterator<Item = Omission>,
        more: impl IntoIterator<Item = (String, u64)>,
    ) -> Self {
        let mut set = PageNotes {
            omitted: Records::new(omissions, more),
            ..self
        };
        set.find_defects();
        set
    }

    /// The same with the repairs `repairs` in their order, repeats kept, and the counts `more` by
    /// reason id, a repeated id's counts added.
    pub fn with_repairs(
        self,
        repairs: impl IntoIterator<Item = Repair>,
        more: impl IntoIterator<Item = (String, u64)>,
    ) -> Self {
        let mut set = PageNotes {
            repaired: Records::new(repairs, more),
            ..self
        };
        set.find_defects();
        set
    }

    /// The same with the objects `noted` its notes concern, in their order, repeats kept, and the
    /// counts `more` by reason id, a repeated id's counts added.
    pub fn with_noted(
        self,
        noted: impl IntoIterator<Item = Repair>,
        more: impl IntoIterator<Item = (String, u64)>,
    ) -> Self {
        PageNotes {
            noted: Records::new(noted, more),
            ..self
        }
    }

    /// The same with the CMYK profiles `profiles`, joined by digest ([`PageNotes::union`]).
    pub fn with_profiles(mut self, profiles: impl IntoIterator<Item = CmykProfile>) -> Self {
        for profile in profiles {
            self.add_profile(&profile);
        }
        self
    }

    /// Joins a profile: replaced only where every answer says so. Whether the set changed.
    fn add_profile(&mut self, profile: &CmykProfile) -> bool {
        let found = (self.profiles).binary_search_by(|known| known.sha256.cmp(&profile.sha256));
        match found.map(|at| self.profiles.get_mut(at)) {
            Ok(Some(known)) => {
                let changed = known.replaced && !profile.replaced;
                known.replaced &= profile.replaced;
                changed
            }
            Ok(None) => false,
            Err(at) => {
                self.profiles.insert(at, profile.clone());
                true
            }
        }
    }

    /// The set of an engine call: its warnings without [`NO_AA`], which speaks of the call's
    /// smoothing, those on optional content with the layer's name as `layer` reads it, its record of
    /// what it left out, its record of what it repaired and that of what its warnings concern.
    pub(crate) fn of_engine(
        warnings: &[ifpdf_model::Warning],
        layer: impl Fn(ifpdf_model::ObjId) -> Option<String>,
        omitted: &ifpdf_model::Omissions,
        repaired: &RepairedSet,
        noted: &RepairedSet,
    ) -> Self {
        let counts = |more: &std::collections::BTreeMap<&'static str, u64>| {
            (more.iter())
                .map(|(reason, count)| (reason.to_string(), *count))
                .collect::<Vec<_>>()
        };
        PageNotes::new(
            (warnings.iter())
                .filter(|warning| warning.code != NO_AA)
                .map(|warning| {
                    let note = PageNote::new(
                        warning.code,
                        warning.text.as_str(),
                        warning.object.map(numbers),
                    );
                    let named = warning.object.filter(|_| note.of_optional_content());
                    match named.and_then(&layer) {
                        Some(name) => note.with_layer(name),
                        None => note,
                    }
                }),
        )
        .with_omissions(
            omitted.list.iter().map(Omission::of_engine),
            counts(&omitted.more),
        )
        .with_repairs(
            repaired.list.iter().map(Repair::of_engine),
            counts(&repaired.more),
        )
        .with_noted(
            noted.list.iter().map(Repair::of_engine),
            counts(&noted.more),
        )
    }

    /// Finds the defects of the repairs, in the order of their first ones, and the reasons with a
    /// count and no defect in the list.
    fn find_defects(&mut self) {
        let list = &self.repaired.list;
        let counted: Vec<&str> = (self.repaired.more.iter())
            .filter(|(_, count)| *count > 0)
            .map(|(reason, _)| reason.as_str())
            .collect();
        if list.is_empty() && counted.is_empty() {
            return;
        }
        let gone = Gone::of(&self.omitted.list);
        // Per defect how many repairs it has and what is told of it; per object of a defect the
        // cause that counts it.
        let mut defects: Vec<(usize, Defect)> = Vec::new();
        let mut numbers = HashMap::new();
        let mut causes = HashMap::new();
        for (index, repair) in list.iter().enumerate() {
            let told = &repair.told;
            let number = *numbers
                .entry((&told.reason, &told.code, &told.text))
                .or_insert(defects.len());
            if number == defects.len() {
                let defect = Defect {
                    first: index,
                    objects: Vec::new(),
                    cut: false,
                };
                defects.push((0, defect));
            }
            let Some((repairs, defect)) = defects.get_mut(number) else {
                continue;
            };
            *repairs += 1;
            let cause = *causes
                .entry((number, told.place, told.bounds_bits(), told.object))
                .or_insert(repair.cause);
            if cause == repair.cause && !gone.holds(told) {
                defect.objects.push(index);
            }
        }
        let full = list.len() >= RepairedSet::MAX;
        let reason = |defect: &Defect| list.get(defect.first).map(Repair::reason_id);
        self.unlisted = (counted.iter())
            .filter(|id| !(defects.iter()).any(|(_, defect)| reason(defect) == Some(**id)))
            .map(|id| RepairReason::of(id))
            .collect();
        self.defects = (defects.into_iter())
            .map(|(repairs, defect)| Defect {
                cut: (full || repairs >= RepairedSet::PER_DEFECT as usize)
                    && reason(&defect).is_some_and(|id| counted.contains(&id)),
                ..defect
            })
            .collect();
    }

    /// Appends `note` unless an equal one (code, text and object) is here: whether it did.
    fn add(&mut self, note: PageNote) -> bool {
        let new = !self.notes.contains(&note);
        if new {
            self.notes.push(note);
        }
        new
    }

    /// The union with the set of another call of the same page key; whether this set gained.
    /// Notes: those of `other` this set lacks, appended in their order. The records of each set:
    /// a multiset that only appends, and per reason the larger count of those past the list, so an
    /// omission's index and a defect's number never change. The profiles: by digest, replaced only where
    /// both sets say so.
    pub fn union(&mut self, other: &PageNotes) -> bool {
        let mut gained = false;
        for note in &other.notes {
            gained |= self.add(note.clone());
        }
        let omitted = self.omitted.union(&other.omitted);
        let repaired = self.repaired.union(&other.repaired);
        let noted = self.noted.union(&other.noted);
        if omitted || repaired {
            self.find_defects();
        }
        for profile in &other.profiles {
            gained |= self.add_profile(profile);
        }
        gained | omitted | repaired | noted
    }

    /// The CMYK profiles of the page's objects other than the simulation profile, by digest.
    pub fn profiles(&self) -> &[CmykProfile] {
        &self.profiles
    }

    /// The notes in order.
    pub fn notes(&self) -> &[PageNote] {
        &self.notes
    }

    /// The omissions in the engine's order, repeats kept.
    pub fn omissions(&self) -> &[Omission] {
        &self.omitted.list
    }

    /// The omissions past the engine's list, counted by its reason id, in the order of the ids.
    pub fn more(&self) -> &[(String, u64)] {
        &self.omitted.more
    }

    /// The repairs in the engine's order, repeats kept.
    pub fn repairs(&self) -> &[Repair] {
        &self.repaired.list
    }

    /// The repairs past the engine's list, counted by its reason id, in the order of the ids:
    /// the most one call counted, records and not objects.
    pub fn more_repairs(&self) -> &[(String, u64)] {
        &self.repaired.more
    }

    /// The objects the notes concern, in the engine's order, repeats kept: for the store.
    pub(crate) fn noted(&self) -> &[Repair] {
        &self.noted.list
    }

    /// Those past the engine's list, counted by its reason id, in the order of the ids.
    pub(crate) fn more_noted(&self) -> &[(String, u64)] {
        &self.noted.more
    }

    /// The objects `note` concerns that the page draws as written and whose bounds the engine knows,
    /// in the page's order, and whether there may be more than it lists, by the rule of
    /// [`Defect::cut`]. A note belongs to the records caused in the stream it names, for the engine
    /// gives both the operator's one; the one with the tail ([`stands_for`]) names the stream of the
    /// first of its operators alone, so it leads to every record of its text.
    pub fn concerned(&self, note: &PageNote) -> (Vec<&Repair>, bool) {
        let told: Vec<&Repair> = (self.noted.list.iter())
            .filter(|record| record.carries(note))
            .collect();
        let full = self.noted.list.len() >= RepairedSet::MAX
            || told.len() >= RepairedSet::PER_DEFECT as usize;
        let more = full
            && (self.noted.more.iter()).any(|(reason, count)| {
                *count > 0 && told.iter().any(|record| record.reason_id() == reason)
            });
        let objects = (told.into_iter())
            .filter(|record| record.text() != note.text || record.cause.0 == note.object)
            .filter(|record| record.bounds().is_some())
            .collect();
        (objects, more)
    }

    /// The defects of the repairs, in the order of their first ones.
    pub fn defects(&self) -> &[Defect] {
        &self.defects
    }

    /// The reasons with a count of repairs and no defect in the list, which only a full list has.
    pub fn unlisted(&self) -> &[RepairReason] {
        &self.unlisted
    }

    /// Whether the engine may have counted repairs of a defect past its full list.
    pub fn defects_cut(&self) -> bool {
        self.repaired.list.len() >= RepairedSet::MAX && !self.repaired.more.is_empty()
    }

    /// Whether an omission was born with `note` (the same code and text, but for the tail of a note
    /// that stands for many): the note stands for an object not drawn.
    pub fn carried(&self, note: &PageNote) -> bool {
        (self.omitted.list.iter()).any(|omission| omission.carries(note))
    }

    /// Whether a repair was born with `note` (as [`PageNotes::carried`]): the note stands for an
    /// object drawn with a repair.
    pub fn repaired(&self, note: &PageNote) -> bool {
        (self.repaired.list.iter()).any(|repair| repair.carries(note))
    }

    /// The records `note` leads to. Of the notes of its code and text, a record belongs to the one
    /// that names its object (the outer paint of a pattern's cell has the pattern's number, and the
    /// cell's note names the pattern), else to the one that names its stream, an omission's own, a
    /// repair's that of its cause. A note leads to its records; one without any, or without an
    /// object, to those that belong to none (a glyph's note names the glyph's stream, its record the
    /// text's). A note with the tail ([`stands_for`]) stands for operators of any stream and names the
    /// first one's alone, so it leads to every record of its text.
    pub fn records(&self, note: &PageNote) -> NoteRecords {
        let named: Vec<[u32; 2]> = (self.notes.iter())
            .filter(|other| other.code == note.code && other.text == note.text)
            .filter_map(PageNote::object)
            .collect();
        let owner = |object: Option<[u32; 2]>, stream: Option<[u32; 2]>| {
            let known = |id: &[u32; 2]| named.contains(id);
            object.filter(known).or(stream.filter(known))
        };
        // The owner of the note itself, where the record's text is the note's without its tail.
        let own_of = |told: &Told, stream: Option<[u32; 2]>| match *told.text == *note.text {
            true => owner(told.object, stream),
            false => note.object,
        };
        let omissions: Vec<_> = (self.omitted.list.iter().enumerate())
            .filter(|(_, omission)| omission.carries(note))
            .map(|(at, omission)| (at, own_of(&omission.told, omission.place().0)))
            .collect();
        let objects: Vec<_> = (self.defects.iter().enumerate())
            .flat_map(|(defect, of)| of.objects.iter().map(move |&at| (defect, at)))
            .filter_map(|of| Some((of, self.repaired.list.get(of.1)?)))
            .filter(|(_, repair)| repair.carries(note))
            .map(|(of, repair)| (of, own_of(&repair.told, repair.cause.0)))
            .collect();
        let owners = (omissions.iter().map(|(_, of)| of)).chain(objects.iter().map(|(_, of)| of));
        let mut owners = owners.flatten();
        let own = note.object.filter(|id| owners.any(|of| of == id));
        NoteRecords {
            omissions: (omissions.into_iter().filter(|(_, of)| *of == own))
                .map(|(at, _)| at)
                .collect(),
            objects: (objects.into_iter().filter(|(_, of)| *of == own))
                .map(|(of, _)| of)
                .collect(),
        }
    }

    /// Whether there is no note and no record of any set.
    pub fn is_empty(&self) -> bool {
        self.notes.is_empty()
            && self.omitted.is_empty()
            && self.repaired.is_empty()
            && self.noted.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// an engine record with every field off its default gives the omission
    /// field by field. Defect: a field mapped wrong or left at a default.
    ///
    #[test]
    fn a_record_keeps_every_field() {
        let record = ifpdf_model::Omitted {
            kind: ifpdf_model::Painted::InlineImage,
            reason: "mask_dropped",
            clause: Some("test clause 1.2.3"),
            code: "test.mask",
            text: "the mask of the inline image is not applied".to_string(),
            bounds: Some(ifpdf_model::Rect {
                left: 1.5,
                bottom: -2.25,
                right: 30.125,
                top: 44.0,
            }),
            object: Some(ifpdf_model::ObjId::new(7, 3)),
            stream: Some(ifpdf_model::ObjId::new(9, 0)),
            offset: Some(120),
            whole: false,
        };
        let omission = Omission::of_engine(&record);
        assert_eq!(omission.kind(), Kind::InlineImage);
        assert_eq!(omission.reason(), Reason::MaskDropped);
        assert_eq!(omission.reason_id(), "mask_dropped");
        assert_eq!(omission.clause(), Some("test clause 1.2.3"));
        assert_eq!(omission.code(), "test.mask");
        assert_eq!(
            omission.text(),
            "the mask of the inline image is not applied"
        );
        assert_eq!(omission.bounds(), Some([1.5, -2.25, 30.125, 44.0]));
        assert_eq!(omission.object(), Some([7, 3]));
        assert_eq!(omission.place(), (Some([9, 0]), Some(120)));
        assert!(!omission.whole());
    }

    /// the same of a repair, its cause too. Defect: a field mapped wrong or
    /// left at a default, the operator's place and the cause's swapped.
    #[test]
    fn a_repair_keeps_every_field() {
        let mut record = ifpdf_model::Repaired::new(
            ifpdf_model::Painted::Shading,
            "image_dict",
            "test.repair",
            "an entry is read another way".into(),
        );
        record.clause = Some("test clause 4.5.6");
        record.bounds = Some(ifpdf_model::Rect {
            left: -1.5,
            bottom: 2.25,
            right: 31.125,
            top: 45.0,
        });
        record.object = Some(ifpdf_model::ObjId::new(8, 2));
        record.stream = Some(ifpdf_model::ObjId::new(10, 1));
        record.offset = Some(130);
        record.cause_stream = Some(ifpdf_model::ObjId::new(11, 4));
        record.cause_offset = Some(90);
        let repair = Repair::of_engine(&record);
        assert_eq!(repair.kind(), Kind::Shading);
        assert_eq!(repair.reason(), RepairReason::ImageDict);
        assert_eq!(repair.reason_id(), "image_dict");
        assert_eq!(repair.clause(), Some("test clause 4.5.6"));
        assert_eq!(repair.code(), "test.repair");
        assert_eq!(repair.text(), "an entry is read another way");
        assert_eq!(repair.bounds(), Some([-1.5, 2.25, 31.125, 45.0]));
        assert_eq!(repair.object(), Some([8, 2]));
        assert_eq!(repair.place(), (Some([10, 1]), Some(130)));
        assert_eq!(repair.cause, (Some([11, 4]), Some(90)));
    }

    fn fill(text: &str, left: f64) -> Omission {
        Omission::new(Kind::Fill, "operands", "test.fill", text)
            .with_bounds([left, 0.0, 10.0, 10.0])
    }

    fn set(omissions: &[Omission], more: &[(&str, u64)]) -> PageNotes {
        PageNotes::default().with_omissions(
            omissions.iter().cloned(),
            more.iter().map(|(id, count)| (id.to_string(), *count)),
        )
    }



    #[test]
    fn the_union_keeps_each_occurrence_once() {
        let (a, b, c) = (fill("a", 0.0), fill("b", 1.0), fill("c", 2.0));
        let mut page = set(&[a.clone(), b.clone()], &[("image_data", 5)]);

        // An equal call changes nothing and says so.
        let before = page.clone();
        assert!(!page.union(&before));
        assert_eq!(page, before);

        // A call that holds `a` twice, where the set holds it once, leaves it twice; a new
        // omission comes at the end, and earlier indices stay.
        let gained = page.union(&set(&[a.clone(), c.clone(), a.clone()], &[]));
        assert!(gained);
        assert_eq!(
            page.omissions(),
            [a.clone(), b.clone(), c.clone(), a.clone()]
        );

        // The same call again: nothing more.
        assert!(!page.union(&set(&[a.clone(), a.clone(), c.clone()], &[])));
        assert_eq!(page.omissions().len(), 4);

        // `more` takes the larger count per reason, and a new reason is kept.
        assert!(page.union(&set(&[], &[("image_data", 3), ("font", 2)])));
        assert!(page.union(&set(&[], &[("image_data", 7)])));
        assert_eq!(
            page.more(),
            [("font".to_string(), 2), ("image_data".to_string(), 7)]
        );
    }




    #[test]
    fn the_painting_operator_tells_two_objects_apart() {
        let text = |offset| Omission::new(Kind::Text, "font", "test.font", "x").at([9, 0], offset);
        let mut page = set(&[text(10)], &[]);
        assert!(page.union(&set(&[text(50)], &[])));
        assert_eq!(page.omissions(), [text(10), text(50)]);
    }

    /// A repair of the text `text` by the operator at `offset`, caused at `cause`.
    fn repair(text: &str, offset: u64, cause: u64) -> Repair {
        Repair::new(Kind::Fill, "operands", "test.repair", text)
            .at([9, 0], offset)
            .caused([9, 0], cause)
    }

    fn repaired(repairs: impl IntoIterator<Item = Repair>, more: &[(&str, u64)]) -> PageNotes {
        PageNotes::default().with_repairs(
            repairs,
            more.iter().map(|(id, count)| (id.to_string(), *count)),
        )
    }

    /// The numbers of objects of the defects of `page`.
    fn objects(page: &PageNotes) -> Vec<usize> {
        (page.defects().iter())
            .map(|defect| defect.objects().len())
            .collect()
    }




    #[test]
    fn a_defect_counts_each_object_once() {
        let at = |repair: Repair, left: f64| repair.with_bounds([left, 0.0, 10.0, 10.0]);
        let page = repaired(
            [
                at(repair("a", 10, 1), 0.0),
                at(repair("b", 10, 5), 0.0),
                at(repair("a", 10, 2), 0.0),
                at(repair("a", 10, 3), 0.0),
                at(repair("a", 20, 1), 5.0),
            ],
            &[],
        );
        let firsts: Vec<usize> = page.defects().iter().map(Defect::first).collect();
        assert_eq!(firsts, [0, 1], "in the order found");
        assert_eq!(objects(&page), [2, 1], "three causes, one object");

        // A form's text with no box, two causes in the form, the form placed three times.
        let placed = [repair("t", 30, 6), repair("t", 30, 7)];
        let page = repaired((0..3).flat_map(|_| placed.clone()), &[]);
        assert_eq!(objects(&page), [3]);
    }





    #[test]
    fn a_defect_past_the_engines_limits_says_so() {
        let many = |text: &'static str, count: u64| (0..count).map(move |n| repair(text, n, n));
        let cuts = |page: &PageNotes| page.defects().iter().map(Defect::cut).collect::<Vec<_>>();
        let page = repaired(many("a", 128).chain(many("b", 127)), &[("operands", 5)]);
        assert_eq!(cuts(&page), [true, false]);
        let page = repaired(many("a", 128), &[]);
        assert_eq!(cuts(&page), [false], "no count");
        assert!(!page.defects_cut());

        let texts = ["a", "b", "c", "d", "e", "f", "g", "h", "i"];
        let full = (texts.into_iter()).flat_map(|text| many(text, 114).take(1024 / 9 + 1));
        let page = repaired(full.take(1024), &[("operands", 1), ("font", 2)]);
        assert_eq!(page.repairs().len(), 1024);
        assert_eq!(cuts(&page), [true; 9], "the list is full");
        assert_eq!(page.unlisted(), [RepairReason::Font]);
        assert!(page.defects_cut());
    }




    #[test]
    fn a_repair_gives_way_to_its_objects_omission() {
        let bounds = [10.0, 20.0, 30.0, 40.0];
        let own = repair("a", 10, 1).with_bounds(bounds);
        let page = repaired([own, repair("b", 90, 1)], &[]);
        let left = |offset: u64, bounds: [f64; 4]| {
            Omission::new(Kind::Fill, "image_data", "test.lost", "lost")
                .at([9, 0], offset)
                .with_bounds(bounds)
        };
        let near = bounds.map(|side| side + 0.005);
        let far = [10.0, 20.0, 30.0, 40.5];
        for (omission, stands) in [
            (left(10, bounds), 0),
            (left(10, near), 0),
            (left(10, bounds).in_part(), 1),
            (left(11, bounds), 1),
            (left(10, far), 1),
        ] {
            let mut union = page.clone();
            assert!(union.union(&set(std::slice::from_ref(&omission), &[])));
            assert_eq!(objects(&union), [stands, 1], "{omission:?}");
            let mut other = set(&[omission], &[]);
            assert!(other.union(&page));
            assert_eq!(other.defects(), union.defects());
        }

        // An annotation has no operator: its number tells it.
        let annotation = Repair::new(Kind::Annotation, "annotation", "test.a", "a");
        let page = repaired([annotation.with_object([5, 0])], &[]);
        for (number, stands) in [(5, 0), (6, 1)] {
            let lost = Omission::new(Kind::Annotation, "annotation_rect", "test.l", "l");
            let mut union = page.clone();
            union.union(&set(&[lost.with_object([number, 0])], &[]));
            assert_eq!(objects(&union), [stands]);
        }
    }

    /// a note leads to the objects caused in the stream it names, the one with the tail
    /// to all of its text; what has no bounds has no place; there may be more only where the engine's
    /// list is full and it counted the reason. Defects: the note with the tail leading nowhere, though
    /// it stands for the most objects; a note leading to another stream's object; a cut list told as
    /// whole, or a whole one as cut.
    #[test]
    fn a_note_leads_to_the_objects_it_concerns() {
        let text = "the color is set by the wrong operator";
        let folded = format!("{text} (more such cases: 21)");
        let note = |text: &str, stream| PageNote::new("test.color", text, Some([stream, 0]));
        let notes = [note(text, 4), note(text, 9), note(&folded, 9)];
        let object = |at: u32, stream: u32| {
            Repair::new(Kind::Fill, "operator", "test.color", text)
                .with_bounds([f64::from(at), 0.0, 10.0, 10.0])
                .at([4, 0], u64::from(at))
                .caused([stream, 0], u64::from(at))
        };
        let unplaced = Repair::new(Kind::Text, "operator", "test.color", text).caused([4, 0], 90);
        let list = [object(0, 4), object(1, 4), object(2, 9), object(3, 10)];
        let page =
            PageNotes::new(notes.clone()).with_noted(list.iter().cloned().chain([unplaced]), []);
        let told = |page: &PageNotes, note: &PageNote| {
            let (objects, more) = page.concerned(note);
            (objects.into_iter().cloned().collect::<Vec<_>>(), more)
        };
        assert_eq!(told(&page, &notes[0]), (list[..2].to_vec(), false));
        assert_eq!(told(&page, &notes[1]), (list[2..3].to_vec(), false));
        assert_eq!(told(&page, &notes[2]), (list.to_vec(), false));

        let many = || (0..128).map(|at| object(at, 4));
        for (more, cut) in [(None, false), (Some(("operator", 5)), true)] {
            let more = more.map(|(id, count): (&str, u64)| (id.to_string(), count));
            let page = PageNotes::new(notes.clone()).with_noted(many(), more);
            let (objects, plus) = page.concerned(&notes[0]);
            assert_eq!((objects.len(), plus), (128, cut));
        }
    }

    /// the tail of a note hides its records of the two older sets no longer, and the
    /// note asks for no owner, for the stream it names is one of many. Defects: a folded warning
    /// without its mark and place; one that leads to the objects of the seventeenth operator's stream
    /// alone; texts matched by their beginning.
    #[test]
    fn a_folded_note_leads_to_every_record_of_its_text() {
        let (text, tail) = ("read as empty", " (more such cases: 3)");
        let note = |text: String, stream| PageNote::new("test.fold", text, Some([stream, 0]));
        let own = note(text.into(), 4);
        let folded = note(format!("{text}{tail}"), 9);
        let longer = note(format!("{text} by the reader{tail}"), 9);
        let lost = |text: &str, stream: u32| {
            Omission::new(Kind::Image, "image_data", "test.fold", text).at([stream, 0], 10)
        };
        let mended = |stream: u32| {
            Repair::new(Kind::Fill, "operands", "test.fold", text)
                .at([20, 0], u64::from(stream))
                .caused([stream, 0], 1)
        };
        let page = PageNotes::new([
            own.clone(),
            note(text.into(), 8),
            folded.clone(),
            longer.clone(),
        ])
        .with_omissions([lost(text, 4), lost("another", 9), lost(text, 9)], [])
        .with_repairs([mended(4), mended(8)], []);
        let marks = |note: &PageNote| (page.carried(note), page.repaired(note));
        assert_eq!(marks(&folded), (true, true));
        let all = NoteRecords {
            omissions: vec![0, 2],
            objects: vec![(0, 0), (0, 1)],
        };
        assert_eq!(page.records(&folded), all);
        let its = NoteRecords {
            omissions: vec![0],
            objects: vec![(0, 0)],
        };
        assert_eq!(page.records(&own), its);
        assert_eq!(marks(&longer), (false, false));
        assert_eq!(page.records(&longer), NoteRecords::default());
    }



    #[test]
    fn every_reason_and_kind_of_the_engine_is_known() {
        for (id, _) in ifpdf_model::REASONS {
            assert_ne!(Reason::of(id), Reason::Other, "{id}");
        }
        for (id, _) in ifpdf_model::REPAIR_REASONS {
            assert_ne!(RepairReason::of(id), RepairReason::Other, "{id}");
        }
        for kind in ifpdf_model::Painted::ALL {
            assert_ne!(Kind::of_engine(kind), Kind::Other, "{kind:?}");
        }
    }
}
