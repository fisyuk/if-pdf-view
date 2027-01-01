//! An FDF file (ISO 32000-1, 12.7.7) as the walk of the comments takes it. The body is walked from
//! its start, for the cross-reference table is optional (12.7.7.1): where each object stands is
//! kept, not its value. A value that a reference gives is parsed once more, brought to what the walk
//! looks at and kept so.

use std::collections::BTreeMap;
use std::rc::Rc;

use ifpdf_cos::lexer::{self, Lexer};
use ifpdf_cos::operand;
use ifpdf_host::Cancel;
use ifpdf_model::{Dict, Limits, Name, ObjId, Object};

use super::beside::{Brought, Refusal, taken_length};
use super::{Limit, NAME, Stopped, TEXT, go_on};

/// The most objects read of a file.
const OBJECTS: usize = 200_000;
/// The header stands within these bytes.
const HEADER: usize = 1_024;
/// The bytes gone over again, in lengths of the file, past which its rest is not read.
const AGAIN: usize = 4;

/// What a key of an annotation takes.
#[derive(Clone, Copy)]
enum Takes {
    Name,
    Whole,
    Text(Limit),
    Rect,
    File,
}

const KEYS: [(&[u8], Takes); 13] = [
    (b"Subtype", Takes::Name),
    (b"RT", Takes::Name),
    (b"F", Takes::Whole),
    (b"Rect", Takes::Rect),
    (b"NM", Takes::Text(Limit::Characters(NAME))),
    (b"T", Takes::Text(Limit::Characters(NAME))),
    (b"M", Takes::Text(Limit::Characters(NAME))),
    (b"CreationDate", Takes::Text(Limit::Characters(NAME))),
    (b"State", Takes::Text(Limit::Characters(NAME))),
    (b"StateModel", Takes::Text(Limit::Characters(NAME))),
    (b"Contents", Takes::Text(Limit::Bytes(TEXT))),
    (b"Subj", Takes::Text(Limit::Bytes(TEXT))),
    (b"FS", Takes::File),
];

pub(super) fn read(bytes: &[u8], cancel: &Cancel) -> Result<Result<Brought, Refusal>, Stopped> {
    let window = bytes.get(..HEADER).unwrap_or(bytes);
    let Some(header) = find(window, b"%FDF-") else {
        return Ok(Err(Refusal::Form));
    };
    let mut body = Body {
        bytes,
        lexer: Lexer::new(bytes, header),
        limits: Limits::default(),
        again: 0,
        objects: BTreeMap::new(),
        first: None,
        trailer: None,
        damage: None,
        cut: false,
    };
    body.walk(cancel)?;
    let trailer = body.trailer.take();
    if trailer.is_none() && !body.cut && body.damage.is_none() {
        body.damage = Some(bytes.len());
    }
    let trailer = trailer.unwrap_or_default();
    if !matches!(trailer.get(b"Encrypt"), None | Some(Object::Null)) {
        return Ok(Err(Refusal::Encrypted));
    }
    let mut making = Brought::new(body.cut, body.damage);
    let mut values = Values {
        body: &body,
        ends: BTreeMap::new(),
        kept: BTreeMap::new(),
    };
    let entry = |values: &mut Values<'_, '_>, root: Object| match values.whole(&root)? {
        Object::Dict(root) => values.whole(root.get(b"FDF")?),
        _ => None,
    };
    let named = trailer.get(b"Root").cloned();
    let fdf = named
        .and_then(|root| entry(&mut values, root))
        .or_else(|| entry(&mut values, Object::Ref(body.first?)));
    let Some(Object::Dict(fdf)) = fdf else {
        // A header and nothing it leads to.
        making.damage = making.damage.or(Some(bytes.len()));
        return Ok(Ok(making));
    };
    making.ids = values.ids(&fdf);
    match fdf.get(b"Annots").map(|annots| values.whole(annots)) {
        None | Some(Some(Object::Null)) => {}
        Some(Some(Object::Array(annots))) => values.annots(&annots, &mut making, cancel)?,
        Some(_) => making.unread += 1,
    }
    Ok(Ok(making))
}

fn find(bytes: &[u8], word: &[u8]) -> Option<usize> {
    bytes.windows(word.len()).position(|part| part == word)
}

/// Where the value of an object stands.
#[derive(Clone, Copy)]
enum Place {
    Value(usize),
    /// It does not parse, or is a stream.
    Bad,
}

/// The walk over the body.
struct Body<'a> {
    bytes: &'a [u8],
    lexer: Lexer<'a>,
    limits: Limits,
    /// The bytes gone over after a string, a stream or an object without its end.
    again: usize,
    objects: BTreeMap<ObjId, Place>,
    /// The first object with a dictionary `/FDF`.
    first: Option<ObjId>,
    trailer: Option<Dict>,
    /// Where the file breaks off.
    damage: Option<usize>,
    cut: bool,
}

/// The rest of the file is not read.
struct Break;

/// A value that does not parse.
struct Unparsed;

impl Body<'_> {
    fn walk(&mut self, cancel: &Cancel) -> Result<(), Stopped> {
        // The two numbers before the word `obj`, and where they stand.
        let mut head = [None, None];
        loop {
            go_on(cancel)?;
            self.lexer.skip_trivia();
            let start = self.lexer.position();
            let step = match self.lexer.next() {
                Ok(None) => return Ok(()),
                Err(_) => {
                    self.again += self.bytes.len().saturating_sub(start);
                    self.resume(start, start)
                }
                Ok(Some(token)) if token.is_unsigned(self.bytes) => {
                    let number = lexer::integer(token.bytes(self.bytes)).ok();
                    head = [head[1], Some((start, number))];
                    continue;
                }
                Ok(Some(token)) if token.is_word(self.bytes, b"obj") => match head {
                    [Some((start, number)), Some((_, generation))] => {
                        if self.objects.len() == OBJECTS {
                            self.cut = true;
                            return Ok(());
                        }
                        let number = number.and_then(|number| u32::try_from(number).ok());
                        let generation = generation.and_then(|number| u16::try_from(number).ok());
                        let id = number.zip(generation).map(|(n, g)| ObjId::new(n, g));
                        self.object(id, start)
                    }
                    _ => Ok(()),
                },
                Ok(Some(token)) if token.is_word(self.bytes, b"trailer") => self.trailer(start),
                Ok(Some(_)) => Ok(()),
            };
            head = [None, None];
            if step.is_err() {
                return Ok(());
            }
        }
    }

    /// The value at the lexer: none at the end of the file, and an error for one that does not parse.
    fn value(&mut self) -> Result<Option<Object>, Unparsed> {
        let from = self.lexer.position();
        let length = self.bytes.len();
        let token = match self.lexer.next() {
            Ok(Some(token)) => token,
            Ok(None) => return Ok(None),
            Err(_) => {
                self.again += length.saturating_sub(from);
                return Err(Unparsed);
            }
        };
        match operand(&mut self.lexer, token, &self.limits) {
            Ok((value, _)) => Ok(Some(value)),
            Err(error) => {
                // A string without its end is looked for to the end of the file, and the lexer stays
                // before it.
                let at = self.lexer.position();
                let to = if error.offset == Some(at) { length } else { at };
                self.again += to.saturating_sub(from);
                Err(Unparsed)
            }
        }
    }

    /// The object whose number stands at `start`, the lexer behind the word `obj`.
    fn object(&mut self, id: Option<ObjId>, start: usize) -> Result<(), Break> {
        self.lexer.skip_trivia();
        let at = self.lexer.position();
        let Ok(value) = self.value() else {
            self.put(id, Place::Bad);
            return self.resume(start, at);
        };
        let next = self.lexer.peek();
        // One that nothing follows may go on in the part that is missing.
        let (Some(value), false) = (value, matches!(next, Ok(None))) else {
            return self.breaks(start);
        };
        if let Ok(Some(word)) = next
            && word.is_word(self.bytes, b"stream")
        {
            self.put(id, Place::Bad);
            return match self.data(value.as_dict(), word.span.end) {
                true => Ok(()),
                false => self.resume(start, word.span.end),
            };
        }
        let holds = |dict: &Dict| !matches!(dict.get(b"FDF"), None | Some(Object::Null));
        if self.first.is_none() && value.as_dict().is_some_and(holds) {
            self.first = id;
        }
        self.put(id, Place::Value(at));
        Ok(())
    }

    fn put(&mut self, id: Option<ObjId>, place: Place) {
        if let Some(id) = id {
            self.objects.insert(id, place);
        }
    }

    /// Passes the data of a stream over; `at` is behind the word `stream`.
    fn data(&mut self, dict: Option<&Dict>, at: usize) -> bool {
        const END: &[u8] = b"endstream";
        let from = match self.bytes.get(at..) {
            Some([b'\r', b'\n', ..]) => at + 2,
            Some([b'\r' | b'\n', ..]) => at + 1,
            _ => at,
        };
        let length = dict.and_then(|dict| dict.get(b"Length")?.as_int());
        let end = length
            .and_then(|length| usize::try_from(length).ok())
            .and_then(|length| from.checked_add(length));
        if let Some(rest) = end.and_then(|end| self.bytes.get(end..)) {
            let space = rest.iter().take(2);
            let space = space.take_while(|byte| lexer::whitespace(**byte)).count();
            if rest.get(space..).is_some_and(|rest| rest.starts_with(END)) {
                let end = self.bytes.len() - rest.len();
                self.lexer.set_position(end + space + END.len());
                return true;
            }
        }
        let rest = self.bytes.get(from..).unwrap_or_default();
        match find(rest, END) {
            Some(end) => self.lexer.set_position(from + end + END.len()),
            None => {
                self.again += rest.len();
                return false;
            }
        }
        true
    }

    fn trailer(&mut self, start: usize) -> Result<(), Break> {
        let at = self.lexer.position();
        match self.value() {
            Ok(Some(value)) => {
                if let Object::Dict(dict) = value {
                    self.trailer = Some(dict);
                }
                Ok(())
            }
            Ok(None) => self.breaks(start),
            Err(Unparsed) => self.resume(start, at),
        }
    }

    /// Goes on behind the next `endobj` from `from`, for what stands at `start` cannot be read.
    fn resume(&mut self, start: usize, from: usize) -> Result<(), Break> {
        const END: &[u8] = b"endobj";
        let rest = self.bytes.get(from..).unwrap_or_default();
        if self.again <= AGAIN * self.bytes.len()
            && let Some(end) = find(rest, END)
        {
            self.lexer.set_position(from + end + END.len());
            return Ok(());
        }
        self.breaks(start)
    }

    fn breaks(&mut self, start: usize) -> Result<(), Break> {
        self.damage = Some(start);
        Err(Break)
    }

    /// The value that stands at `at`.
    fn parse(&self, at: usize) -> Option<Object> {
        let mut lexer = Lexer::new(self.bytes, at);
        let token = lexer.next().ok()??;
        operand(&mut lexer, token, &self.limits)
            .ok()
            .map(|(value, _)| value)
    }

    /// The reference that is the whole value at `at`.
    fn reference(&self, at: usize) -> Option<ObjId> {
        if !self.bytes.get(at).is_some_and(u8::is_ascii_digit) {
            return None;
        }
        self.parse(at)?.as_ref_id()
    }
}

/// The values of the objects.
struct Values<'a, 'b> {
    body: &'a Body<'b>,
    /// The end of the chain of references from an object; none of a loop.
    ends: BTreeMap<ObjId, Option<ObjId>>,
    /// What a key can take of an object, by the object and whether an array or a dictionary is
    /// among it.
    kept: BTreeMap<(ObjId, bool), Rc<Object>>,
}

impl Values<'_, '_> {
    /// Each object on the way is looked at once for the whole file.
    fn end(&mut self, id: ObjId) -> Option<ObjId> {
        let mut way = Vec::new();
        let mut at = id;
        let end = loop {
            if let Some(end) = self.ends.get(&at) {
                break *end;
            }
            // Met again, it is a loop.
            self.ends.insert(at, None);
            way.push(at);
            let next = match self.body.objects.get(&at) {
                Some(Place::Value(place)) => self.body.reference(*place),
                _ => None,
            };
            match next {
                Some(next) => at = next,
                None => break Some(at),
            }
        };
        for id in way {
            self.ends.insert(id, end);
        }
        end
    }

    /// The object `id`: null where there is none, none where it cannot be read.
    fn object(&self, id: ObjId) -> Option<Object> {
        match self.body.objects.get(&id) {
            None => Some(Object::Null),
            Some(Place::Bad) => None,
            Some(Place::Value(at)) => self.body.parse(*at),
        }
    }

    /// `object` past its references, whole: for what is asked for once.
    fn whole(&mut self, object: &Object) -> Option<Object> {
        match object {
            Object::Ref(id) => {
                let end = self.end(*id)?;
                self.object(end)
            }
            direct => Some(direct.clone()),
        }
    }

    /// What a key can take of the object `id`; without `deep` neither an array nor a dictionary.
    fn kept(&mut self, id: ObjId, deep: bool) -> Rc<Object> {
        let Some(end) = self.end(id) else {
            return Rc::new(WRONG);
        };
        if let Some(kept) = self.kept.get(&(end, deep)) {
            return Rc::clone(kept);
        }
        let value = self.object(end).unwrap_or(WRONG);
        let slim = match value {
            Object::Str(mut bytes) => {
                bytes.truncate(taken_length(&bytes, Limit::Bytes(TEXT)));
                bytes.shrink_to_fit();
                Object::Str(bytes)
            }
            Object::Array(_) if deep => self.take(&value, Takes::Rect).unwrap_or(WRONG),
            Object::Dict(_) if deep => self.take(&value, Takes::File).unwrap_or(WRONG),
            Object::Null | Object::Name(_) | Object::Int(_) | Object::Real(_) => value,
            _ => WRONG,
        };
        let slim = Rc::new(slim);
        self.kept.insert((end, deep), Rc::clone(&slim));
        slim
    }

    /// What a key takes of `value`: a value of its own type without a reference in it, none for
    /// null, and [`WRONG`] in the place of any other, which is not copied.
    fn take(&mut self, value: &Object, takes: Takes) -> Option<Object> {
        let held;
        let value = match value {
            Object::Ref(id) => {
                held = self.kept(*id, matches!(takes, Takes::Rect | Takes::File));
                &*held
            }
            direct => direct,
        };
        Some(match (takes, value) {
            (_, Object::Null) => return None,
            (Takes::Name, Object::Name(name)) => Object::Name(name.clone()),
            (Takes::Whole, Object::Int(whole)) => Object::Int(*whole),
            (Takes::Text(limit), Object::Str(bytes)) => cut(bytes, limit),
            (Takes::File, Object::Str(bytes)) => cut(bytes, Limit::Characters(NAME)),
            (Takes::File, Object::Dict(file)) => {
                let mut slim = Dict::default();
                for key in [&b"UF"[..], b"F"] {
                    let name = Takes::Text(Limit::Characters(NAME));
                    if let Some(name) = file.get(key).and_then(|value| self.take(value, name)) {
                        slim.insert(Name::new(key), name);
                    }
                }
                Object::Dict(slim)
            }
            (Takes::Rect, Object::Array(items)) if items.len() == 4 => {
                let sides = items.iter().map(|side| match side {
                    Object::Ref(id) => (*self.kept(*id, false)).clone(),
                    Object::Int(_) | Object::Real(_) => side.clone(),
                    _ => WRONG,
                });
                let sides: Vec<Object> = sides.collect();
                let numbers = |side: &Object| matches!(side, Object::Int(_) | Object::Real(_));
                if sides.iter().all(numbers) {
                    Object::Array(sides)
                } else {
                    WRONG
                }
            }
            _ => WRONG,
        })
    }

    /// `/ID` (Table 243).
    fn ids(&mut self, fdf: &Dict) -> Option<[Vec<u8>; 2]> {
        let Object::Array(ids) = self.whole(fdf.get(b"ID")?)? else {
            return None;
        };
        let [first, second] = ids.as_slice() else {
            return None;
        };
        match (self.whole(first)?, self.whole(second)?) {
            (Object::Str(first), Object::Str(second)) => Some([first, second]),
            _ => None,
        }
    }

    fn annots(
        &mut self,
        annots: &[Object],
        making: &mut Brought,
        cancel: &Cancel,
    ) -> Result<(), Stopped> {
        // The page of each object taken and its place there, and those that refer to one.
        let mut placed: BTreeMap<ObjId, Option<(usize, usize)>> = BTreeMap::new();
        let mut parents: Vec<((usize, usize), ObjId)> = Vec::new();
        for (index, item) in annots.iter().enumerate() {
            go_on(cancel)?;
            let nth = index + 1;
            let id = match item {
                Object::Ref(id) => {
                    let end = self.end(*id).unwrap_or(*id);
                    if placed.contains_key(&end) {
                        continue;
                    }
                    placed.insert(end, None);
                    Some(end)
                }
                _ => None,
            };
            if !making.another() {
                break;
            }
            let held;
            let dict = match (id, item) {
                (Some(id), _) => {
                    held = self.object(id);
                    held.as_ref().and_then(Object::as_dict)
                }
                (None, direct) => direct.as_dict(),
            };
            let page = dict.and_then(|dict| self.take(dict.get(b"Page")?, Takes::Whole)?.as_int());
            let page = page.and_then(|page| usize::try_from(page).ok());
            let (Some(dict), Some(page)) = (dict, page) else {
                making.unread += 1;
                continue;
            };
            let mut slim = Dict::default();
            for (key, takes) in KEYS {
                if let Some(value) = dict.get(key).and_then(|value| self.take(value, takes)) {
                    slim.insert(Name::new(key), value);
                }
            }
            let mut parent = None;
            match dict.get(b"IRT") {
                Some(Object::Ref(to)) => parent = self.end(*to),
                Some(Object::Str(name)) => {
                    let name = cut(name, Limit::Characters(NAME));
                    slim.insert(Name::new(&b"IRT"[..]), name);
                }
                _ => {}
            }
            let Some(index) = making.put(page, slim, nth) else {
                break;
            };
            if let Some(id) = id {
                placed.insert(id, Some((page, index)));
            }
            parents.extend(parent.map(|to| ((page, index), to)));
        }
        for ((page, index), to) in parents {
            go_on(cancel)?;
            if let Some(&Some((there, parent))) = placed.get(&to) {
                if there == page {
                    making.refer((page, index), Object::Int(parent as i64));
                }
                continue;
            }
            // The name by a reference.
            if let Some(name) = self.take(&Object::Ref(to), Takes::Text(Limit::Characters(NAME)))
                && matches!(name, Object::Str(_))
            {
                making.refer((page, index), name);
            }
        }
        Ok(())
    }
}

/// What stands in the place of a value that a key does not take: the walk takes it as it takes a
/// wrong value of a PDF.
const WRONG: Object = Object::Bool(false);

fn cut(bytes: &[u8], limit: Limit) -> Object {
    let length = taken_length(bytes, limit);
    Object::Str(bytes.get(..length).unwrap_or(bytes).to_vec())
}
