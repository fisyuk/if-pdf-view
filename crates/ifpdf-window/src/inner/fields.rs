//! The fields of a window: whether one is typed into, what its text runs, the steps of its number by the
//! arrows, the chords it gives away, and the text of several lines ([`LinesOf`]).

use ifpdf_program::Invocation;
use ifpdf_program::content::Content;
use ifpdf_program::input::KeyEvent;
use ifpdf_program::keys::{Chord, Key, Mods};
use ifpdf_ui::amount::{Amount, AmountAct, Typed};
use ifpdf_ui::combo_box::{ComboAct, ComboBox};
use ifpdf_ui::press::Platform;
use ifpdf_ui::root::Tree;
use ifpdf_ui::text_edit::TextEdit;
use masonry::core::keyboard::Key as Logical;
use masonry::core::{ErasedAction, KeyboardEvent, Widget, WidgetId, WidgetMut};

use crate::inner::content::{
    self, Around, Bound, Ran, Read, Stood, amount, count, entry, number_in, with_length,
};
use crate::inner::focus::Focus;
use crate::inner::key_events::of;
use crate::inner::shown::without;

/// Whether a text is half typed in the field `id`, or its list is open: of a panel's own window too.
pub fn typed_into(tree: &impl Tree, id: WidgetId) -> bool {
    let busy = tree.look(id, |field| {
        if let Some(field) = field.downcast::<ComboBox>() {
            field.inner().typing() || field.inner().list().is_some()
        } else if let Some(field) = field.downcast::<Amount>() {
            field.inner().typing()
        } else if let Some(field) = field.downcast::<Typed>() {
            field.inner().typing()
        } else {
            false
        }
    });
    busy == Some(true)
}

/// Whether a text is half typed in the field `id`: a list merely open is none.
pub fn typing_in(tree: &impl Tree, id: WidgetId) -> bool {
    let typing = tree.look(id, |field| {
        if let Some(field) = field.downcast::<ComboBox>() {
            field.inner().typing()
        } else if let Some(field) = field.downcast::<Amount>() {
            field.inner().typing()
        } else if let Some(field) = field.downcast::<Typed>() {
            field.inner().typing()
        } else {
            false
        }
    });
    typing == Some(true)
}

/// Whether `action` is a field's that gives its text, entered or left.
pub fn gives_text(action: &ErasedAction) -> bool {
    matches!(
        action.downcast_ref(),
        Some(ComboAct::Entered(_) | ComboAct::Left(_))
    ) || matches!(
        action.downcast_ref(),
        Some(AmountAct::Entered(_) | AmountAct::Left(_))
    )
}

/// Whether what is bound so is typed into or opens a list.
pub fn takes_hands(bound: &Bound) -> bool {
    matches!(
        bound,
        Bound::Amount { .. }
            | Bound::Number { .. }
            | Bound::Count { .. }
            | Bound::Field { .. }
            | Bound::Entry { .. }
            | Bound::Pick
            | Bound::Split(_)
            | Bound::Menu
    )
}

/// The text areas of the fields among `bound`, in its order.
pub fn areas(tree: &mut impl Tree, bound: &[(WidgetId, Bound)]) -> Vec<WidgetId> {
    let area = |(id, bound): &(WidgetId, Bound)| match bound {
        Bound::Amount { .. } | Bound::Number { .. } | Bound::Count { .. } => {
            tree.edit_id(*id, |mut field| field.downcast::<Amount>().widget.area())
        }
        Bound::Entry { .. } => (tree.edit_id(*id, |mut field| {
            field.downcast::<ComboBox>().widget.text_area()
        }))
        .flatten(),
        Bound::Field { .. } => {
            tree.edit_id(*id, |mut field| field.downcast::<Typed>().widget.area())
        }
        _ => None,
    };
    bound.iter().filter_map(area).collect()
}

/// The focus given to the nearest control of `around` among `bound` now, a field's in its text: one that is
/// off or takes no focus is passed by. The one that has it.
pub fn focus_nearest<T: Tree + Focus>(
    tree: &mut T,
    around: &Around,
    bound: &[(WidgetId, Bound)],
) -> Option<WidgetId> {
    around.nearest(bound, |own| {
        let area = areas(tree, std::slice::from_ref(own)).first().copied();
        let takes = tree.look(area.unwrap_or(own.0), |widget| {
            !widget.ctx().is_disabled() && widget.accepts_focus()
        });
        takes == Some(true)
            && match area {
                Some(area) => tree.focus_text(area),
                None => tree.focus(own.0),
            }
    })
}

/// A field whose Enter gave the focus up, by its place among the bindings of its panel: Tab goes on from
/// it, though its own command, or a job's end, makes it anew.
pub struct Entered {
    field: WidgetId,
    stood: Option<Stood>,
    /// How many fields stand before it, and how many there are: for one in a long list, whose own place
    /// is not told ([`Stood`]).
    among: (usize, usize),
}

impl Entered {
    /// Of the `field` among `bound`, in a `long` list's rows or not; none where it is not there.
    pub fn of(bound: &[(WidgetId, Bound)], field: WidgetId, long: bool) -> Option<Entered> {
        let before = typed_in(bound).position(|id| id == field)?;
        Some(Entered {
            field,
            stood: Stood::of(bound, field, long),
            among: (before, typed_in(bound).count()),
        })
    }

    /// Puts the place Tab goes on from on the field that stands there among `bound` now, where that was
    /// made anew; the field. Nothing has the focus.
    pub fn follow<T: Tree + Focus>(
        &self,
        tree: &mut T,
        bound: &[(WidgetId, Bound)],
    ) -> Option<WidgetId> {
        if typed_in(bound).any(|id| id == self.field) {
            return Some(self.field);
        }
        let stood = (self.stood.as_ref()).and_then(|stood| stood.find(bound, false));
        let (before, all) = self.among;
        let alike = || {
            let now = typed_in(bound).count() == all;
            typed_in(bound).nth(before).filter(|_| now)
        };
        let field = stood.or_else(alike)?;
        let own = bound.iter().find(|(id, _)| *id == field)?;
        let area = areas(tree, std::slice::from_ref(own)).first().copied()?;
        tree.anchor(area);
        Some(field)
    }
}

/// The fields typed into among `bound`, in its order.
fn typed_in(bound: &[(WidgetId, Bound)]) -> impl Iterator<Item = WidgetId> {
    let fields = bound.iter().filter(|(_, bound)| is_typed(bound));
    fields.map(|(id, _)| *id)
}

/// Whether what is bound so is typed into.
fn is_typed(bound: &Bound) -> bool {
    matches!(
        bound,
        Bound::Amount { .. }
            | Bound::Number { .. }
            | Bound::Count { .. }
            | Bound::Entry { .. }
            | Bound::Field { .. }
    )
}

/// Whether a text half typed among `bound` is in the way of another content in its place:
/// in a field of several lines always, in one of a line not where that content is of
/// another document, `elsewhere`. Of another page the text of a line is taken before this is asked.
pub fn holds_typed(tree: &impl Tree, bound: &[(WidgetId, Bound)], elsewhere: bool) -> bool {
    bound.iter().any(|(id, bound)| {
        let holds = is_typed(bound) && (!elsewhere || LinesOf::is(bound));
        holds && typing_in(tree, *id)
    })
}

/// Whether a text is half typed in a field of one line among `bound`.
pub fn line_typed(tree: &impl Tree, bound: &[(WidgetId, Bound)]) -> bool {
    let line = |bound: &Bound| is_typed(bound) && !LinesOf::is(bound);
    (bound.iter()).any(|(id, bound)| line(bound) && typing_in(tree, *id))
}

/// The text typed in the field `id` and not taken yet, the value in effect shown in it again: for a
/// chord taken from it and for its window's close. The toolbar's fields, which have no binding, and
/// a tool's own are one widget, a number another, a form's text a third.
pub fn take_edit(tree: &mut impl Tree, id: WidgetId, bound: Option<&Bound>) -> Option<String> {
    let take = |mut widget: WidgetMut<'_, dyn Widget>| match bound {
        None | Some(Bound::Entry { .. }) => ComboBox::take(&mut widget.downcast()),
        Some(Bound::Amount { .. } | Bound::Number { .. } | Bound::Count { .. }) => {
            Amount::take(&mut widget.downcast())
        }
        Some(Bound::Field { .. }) => Typed::take(&mut widget.downcast()),
        _ => None,
    };
    tree.edit_id(id, take).flatten()
}

/// What the field being typed in among `bound` runs before a command of the person's: what it
/// runs when the focus leaves it, one that Enter alone enters too.
pub fn half_typed<'a>(
    tree: &mut impl Tree,
    mut bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
) -> Read<Ran> {
    let typed = bound.find(|(id, _)| typing_in(tree, *id));
    let text = typed.and_then(|(id, bound)| Some((take_edit(tree, id, Some(bound))?, bound)));
    text.map_or(Ok(None), |(text, bound)| {
        typed_run(bound.clone(), &text, true)
    })
}

/// What the field being typed in among `bound` runs as its window closes: what it runs when the
/// focus leaves it. Nothing where Enter alone enters it (a new
/// printing method's name).
pub fn closing_run<'a>(
    tree: &mut impl Tree,
    bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
) -> Read<Ran> {
    let mut fields = bound.filter(|(_, bound)| {
        let entered = matches!(
            bound,
            Bound::Entry {
                entered: Some(_),
                ..
            }
        );
        !entered
    });
    let typed = fields.find_map(|(id, bound)| Some((take_edit(tree, id, Some(bound))?, bound)));
    typed.map_or(Ok(None), |(text, bound)| {
        typed_run(bound.clone(), &text, true)
    })
}

/// The same of a field in any window.
pub fn typed_run(bound: Bound, text: &str, left: bool) -> Read<Ran> {
    let read = match bound {
        Bound::Number {
            run,
            key,
            takes,
            shown,
        } => return content::number_run(run, key, &takes, &shown, (text, left)),
        Bound::Amount {
            run,
            key,
            decimals,
            length,
            range,
        } => amount(run, key, (decimals, length), range, text),
        Bound::Count { run, key, given } => count(run, key, &given, text),
        Bound::Entry {
            run,
            key,
            length,
            angle,
            given,
            entered,
        } => entry(run, key, (length, angle), &given, (text, left), entered),
        Bound::Field { run, key, .. } => content::left(run, key, text),
        _ => Ok(None),
    };
    read.map(|run| run.map(Ran::from))
}

/// The chord a field in use gives away in every window: a key down with Primary or Control held (on
/// macOS a person's own chord may have Control alone, and no menu item carries it), a character key, a
/// chord the registry or a tool binds (`bound`), its character not a, c, v or x (the text's select all,
/// copy and cut, the window's paste); with Shift, a is given away too. Nor is it the text's undo and
/// redo, Primary with Z and on Windows with Y: they never run a command of the page from a field. The
/// chord is by the key's sign, as the window has read it, under a layout of another alphabet by its
/// place. What stays and types nothing the window drops after.
pub fn field_chord(
    event: &KeyboardEvent,
    bound: impl Fn(Chord) -> bool,
    platform: Platform,
) -> Option<(Chord, KeyEvent)> {
    let Logical::Character(text) = &event.key else {
        return None;
    };
    let is = |letter: &str| text.eq_ignore_ascii_case(letter);
    if ["c", "v", "x"].into_iter().any(is) || is("a") && !event.modifiers.shift() {
        return None;
    }
    let (chord, key) = of(event)?;
    let held = chord.mods.primary || chord.mods.control;
    let redoes = platform == Platform::Windows && chord == Chord::new(Mods::PRIMARY, Key::Y);
    let undoes = chord.mods.primary && (chord.key == Key::Z || is("z")) || redoes;
    (held && !undoes && bound(chord)).then_some((chord, key))
}

/// Ctrl+Tab and its other way, where a command has them: taken before the widgets whatever has
/// the focus, for the toolkit moves the focus by any Tab.
pub fn turns_tab(
    event: &KeyboardEvent,
    bound: impl Fn(Chord) -> bool,
) -> Option<(Chord, KeyEvent)> {
    of(event).filter(|(chord, _)| is_turn(*chord) && bound(*chord))
}

pub fn is_turn(chord: Chord) -> bool {
    chord.key == Key::Tab && (chord.mods.primary || chord.mods.control)
}

/// Up or Down, with Shift or not, in the field in use of any window, bound by `field`, where it is
/// one of `Content::Stepped`: taken before the text area moves its caret, for
/// the number is stepped ([`step_run`]).
pub fn stepped<'a>(
    mut field: impl Iterator<Item = &'a Bound>,
    event: &KeyboardEvent,
) -> Option<(Chord, KeyEvent)> {
    let steps = field.any(|bound| matches!(bound, Bound::Stepped(..)));
    let (chord, key) = of(event)?;
    (steps && step_chord(chord)).then_some((chord, key))
}

/// Up or Down, with Shift or not.
pub fn step_chord(chord: Chord) -> bool {
    let mods = chord.mods;
    let arrow = matches!(chord.key, Key::Up | Key::Down);
    arrow && !mods.primary && !mods.alt && !mods.control
}

/// What a step from the number of a stepped field, bound by `field`, runs:
/// from the one `typed`, where the field reads it, else from the value in effect. Up adds,
/// Down takes away, the first step, with Shift the second, no further than the end of the field's
/// range, without one than 0; a length keeps the unit typed with it. Nothing where that is the value
/// in effect. None for another chord or field.
pub fn step_run<'a>(
    field: impl Iterator<Item = &'a Bound>,
    typed: Option<&str>,
    chord: Chord,
) -> Option<Option<Invocation>> {
    let (mut steps, mut amount) = (None, None);
    for bound in field {
        match bound {
            Bound::Stepped(value, step) => steps = Some((*value, *step)),
            Bound::Amount {
                run,
                key,
                decimals,
                length,
                range,
            } => amount = Some((run, key, (*decimals, length.as_ref()), *range)),
            _ => {}
        }
    }
    let ((value, [small, large]), (run, key, takes, range)) = steps.zip(amount)?;
    let by = if chord.mods.shift { large } else { small };
    let by = match chord.key {
        Key::Up => by,
        Key::Down => -by,
        _ => return None,
    };
    let own = takes.1.map(|(field, _)| field.shown);
    let typed = typed.and_then(|text| number_in(text, takes, range));
    let (from, unit) = typed.unwrap_or((value, own));
    let to = range.map_or((from + by).max(0.0), |[least, most]| {
        (from + by).clamp(least, most)
    });
    // One in another unit is another value, whatever its number.
    if to == value && unit == own {
        return Some(None);
    }
    let unit = takes.1.zip(unit);
    Some(with_length(run.clone(), key.clone(), to, unit))
}

/// Of the bindings `bound` of the Settings window or a panel's own, those of its field in use.
pub fn of_field<'a>(
    bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
    field: Option<WidgetId>,
) -> impl Iterator<Item = &'a Bound> {
    let own = bound.filter(move |(id, _)| Some(*id) == field);
    own.map(|(_, bound)| bound)
}

/// What a step of the number of `field`, the field in use of the Settings window or a panel's own
/// among `bound`, runs ([`step_run`]), the value in effect shown again; the focus stays in the field.
/// None where `chord` is no step of it.
pub fn step_in<'a>(
    tree: &mut impl Tree,
    bound: impl Iterator<Item = (WidgetId, &'a Bound)>,
    field: Option<WidgetId>,
    chord: Chord,
) -> Option<Option<Invocation>> {
    let own: Vec<&Bound> = of_field(bound, field).collect();
    if !step_chord(chord) || !own.iter().any(|bound| matches!(bound, Bound::Stepped(..))) {
        return None;
    }
    let take = |mut field: WidgetMut<'_, dyn Widget>| Amount::take(&mut field.downcast());
    let typed = tree.edit_id(field?, take).flatten();
    step_run(own.into_iter(), typed.as_deref(), chord)
}

/// What makes a field of several lines the same one while its value changes and its panel is made anew:
/// the panel, the key and the rest of what it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct LinesOf {
    panel: String,
    key: String,
    run: Invocation,
}

impl LinesOf {
    pub fn new(panel: &str, run: &Invocation, key: &str) -> LinesOf {
        LinesOf {
            panel: panel.to_string(),
            key: key.to_string(),
            run: without(run, key),
        }
    }

    pub fn is(bound: &Bound) -> bool {
        matches!(bound, Bound::Field { many: true, .. })
    }

    /// The one bound so in `panel`, where it is one of several lines.
    pub fn of(panel: &str, bound: &Bound) -> Option<LinesOf> {
        match bound {
            Bound::Field {
                run,
                key,
                many: true,
            } => Some(LinesOf::new(panel, run, key)),
            _ => None,
        }
    }

    /// Its widget among those `bound` of `panel`.
    pub fn among<'a>(
        &self,
        panel: &str,
        bound: &'a [(WidgetId, Bound)],
    ) -> Option<&'a (WidgetId, Bound)> {
        (bound.iter()).find(|(_, bound)| LinesOf::of(panel, bound).as_ref() == Some(self))
    }
}

/// The fields of several lines among the items of `content` of `panel`, and whether each asks for the
/// focus.
pub fn lines_given(panel: &str, content: &Content, given: &mut Vec<(LinesOf, bool)>) {
    match content {
        Content::List(items) => {
            for item in items {
                lines_given(panel, item, given);
            }
        }
        Content::Parts {
            head, items, foot, ..
        } => {
            for item in head.iter().chain(items).chain(foot) {
                lines_given(panel, item, given);
            }
        }
        Content::Lines {
            run, key, focus, ..
        } => given.push((LinesOf::new(panel, run, key), *focus)),
        _ => {}
    }
}

/// Of the fields given `now` the first that asks for the focus and that the refresh before was not
/// given; `before` is brought to them, so a wish not granted now is spent. None where
/// this refresh does not go on from the one before (`goes_on`): of another tab, document or language
/// the field only came along.
pub fn first_given(
    now: Vec<(LinesOf, bool)>,
    before: &mut Vec<LinesOf>,
    goes_on: bool,
) -> Option<LinesOf> {
    let asks = |(field, focus): &&(LinesOf, bool)| *focus && !before.contains(field);
    let first = now.iter().find(asks).map(|(field, _)| field.clone());
    *before = now.into_iter().map(|(field, _)| field).collect();
    first.filter(|_| goes_on)
}

/// The field of several lines among `bound` of `panel` that has the focus, with its text area.
pub fn lines_focused(
    tree: &mut impl Tree,
    panel: &str,
    bound: &[(WidgetId, Bound)],
) -> Option<(WidgetId, LinesOf)> {
    let focused = tree.focused()?;
    bound.iter().find_map(|own| {
        let field = LinesOf::of(panel, &own.1)?;
        let has = areas(tree, std::slice::from_ref(own)).contains(&focused);
        has.then_some((focused, field))
    })
}

/// The focus given to the field of several lines `own`, its caret at the end of the text and nothing
/// selected: the first letter typed wipes no long text. Whether it took it.
pub fn focus_lines(tree: &mut (impl Tree + Focus), own: &(WidgetId, Bound)) -> bool {
    let area = areas(tree, std::slice::from_ref(own)).first().copied();
    let Some(area) = area.filter(|area| tree.focus(*area)) else {
        return false;
    };
    tree.edit_id(area, |mut area| {
        let mut area = area.downcast::<TextEdit>();
        let end = area.widget.text().len();
        TextEdit::select_byte_range(&mut area, end, end);
    });
    true
}

/// The edit of a field of several lines among `bound` taken and thrown away: the document it was typed
/// for is gone.
pub fn drop_lines<'a>(tree: &mut impl Tree, bound: impl Iterator<Item = (WidgetId, &'a Bound)>) {
    for (id, bound) in bound.filter(|(_, bound)| LinesOf::is(bound)) {
        if typed_into(tree, id) {
            take_edit(tree, id, Some(bound));
        }
    }
}
