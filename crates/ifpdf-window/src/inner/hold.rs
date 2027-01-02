//! What is under the pointer stays where it stood through any refresh, while the pointer is over a panel:
//! where the pointer is, as the window's root saw it last;
//! and the least tops of a list's items, which keep the place of the lines that went blank. No blank is
//! left over a row: with a row, or what stands under one, under the pointer, the rows close up
//! as with the pointer elsewhere; only within a row that stays open do its own lines leave their place.
//! Nor is there a large one: past [`MOST_BLANK`] in sight all of them close, and what is under the
//! pointer keeps its place by the scroll alone, as far as that goes.

use std::borrow::Cow;
use std::cell::{Cell, RefCell};
use std::collections::HashMap;

use ifpdf_program::content::Content;
use masonry::core::{EventCtx, LayoutCtx, PointerEvent, Widget, WidgetId, WidgetMut, WidgetRef};
use masonry::kurbo::{Point, Rect};
use masonry::layout::AsUnit;
use masonry::widgets::{Flex, SizedBox};

use crate::inner::content::{Bound, Close, RowKey, Stood};
use ifpdf_ui::listing::Listing;
use ifpdf_ui::root::Tree;
use ifpdf_ui::scroll::{Blank, Scroll};

/// What the blanks in sight take of the height of the scroll's view together at most, a line or two that
/// come and go and not a part of the panel that went at once.
const MOST_BLANK: f64 = 0.25;

/// How an item of a list as it is now is one of the list as it was.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Same {
    /// They are equal.
    pub equal: bool,
    /// They are one row, of an equal [`RowKey`](crate::inner::content::RowKey), or the texts under one.
    pub key: bool,
    /// They are rows: another order of the list is told by its rows alone, for a line of the row that
    /// closed may well be equal to one of the row that opened.
    pub rows: bool,
}

/// The item under the pointer, before a change of its list and after it: its index, and how far what is
/// held stands under its top.
#[derive(Clone, Copy, Debug)]
pub struct Kept {
    pub item: [usize; 2],
    pub inside: [f64; 2],
}

/// The least tops of the `count` items of a list, by the `tops` of its items before the change: an item
/// from the first to the kept one stands where the same one stood, nearer ones first, an equal one
/// before one of the same key; what is new has none, 0. `None`: an item went from one side of the kept
/// one to the other, an order that changed, and nothing is held.
pub fn least_tops(
    tops: &[f64],
    count: usize,
    kept: Kept,
    same: impl Fn(usize, usize) -> Same,
) -> Option<Vec<f64>> {
    let [was, is] = kept.item;
    let find = |new: usize, olds: &mut dyn DoubleEndedIterator<Item = usize>| {
        let olds: Vec<usize> = olds.collect();
        let equal = olds.iter().find(|old| same(new, **old).equal);
        equal
            .or_else(|| olds.iter().find(|old| same(new, **old).key))
            .copied()
    };
    // Up from the kept one and down from it, each side of its own.
    let mut above = Vec::new();
    let mut end = was;
    for new in (0..is).rev() {
        let old = find(new, &mut (0..end).rev());
        end = old.unwrap_or(end);
        above.push(old);
    }
    above.reverse();
    let mut below = Vec::new();
    let mut start = was + 1;
    for new in is + 1..count {
        let old = find(new, &mut (start..tops.len()));
        start = old.map_or(start, |old| old + 1);
        below.push(old);
    }
    let lone = |found: &[Option<usize>], from: usize| -> Vec<usize> {
        let new = (from..).zip(found);
        new.filter(|(_, old)| old.is_none())
            .map(|(new, _)| new)
            .collect()
    };
    let crossed = |news: Vec<usize>, mut olds: std::ops::Range<usize>, found: &[Option<usize>]| {
        olds.any(|old| {
            let row = |new: &usize| {
                let same = same(*new, old);
                same.rows && (same.equal || same.key)
            };
            !found.contains(&Some(old)) && news.iter().any(row)
        })
    };
    if crossed(lone(&above, 0), was + 1..tops.len(), &below)
        || crossed(lone(&below, is + 1), 0..was, &above)
    {
        return None;
    }
    let top = |old: usize| tops.get(old).copied().unwrap_or_default();
    let mut least: Vec<f64> = above.iter().map(|old| old.map_or(0.0, top)).collect();
    least.push((top(was) + kept.inside[0] - kept.inside[1]).max(0.0));
    least.resize(count.max(is + 1), 0.0);
    Some(least)
}

/// The last place of the pointer in the window, and the scroll it is over: kept by the window's root,
/// which sees every event, and shared with what the window keeps beside its widgets. Not the toolkit's
/// hover: over a button that its own press has disabled nothing is hovered.
#[derive(Default)]
pub struct Pointer {
    /// None once it has left the window.
    at: Cell<Option<Point>>,
    over: Cell<Option<WidgetId>>,
    /// The scrolls the window shows and their boxes.
    scrolls: RefCell<Vec<(WidgetId, Rect)>>,
    /// Those of a panel in the middle of the window, their boxes from its corner ([`Pointer::inside`]).
    inside: RefCell<Vec<(WidgetId, Rect)>>,
    /// The contents of sections kept higher than they are, for what is under them to stay, each with
    /// its own height.
    higher: RefCell<Vec<(WidgetId, f64)>>,
    /// What went up from under the pointer, the panel having nothing more to scroll by, until the pointer
    /// moves or presses.
    owed: Cell<Option<Owed>>,
    /// How many times the person has pressed, scrolled or struck a key.
    acts: Cell<u64>,
    /// The field whose Enter gave the focus up, which Tab goes on from until a press puts that place
    /// elsewhere ([`Entered`](crate::inner::fields::Entered)).
    entered: Cell<Option<WidgetId>>,
}

/// A control of a panel that is to stand lower by `short` once there is room: what went over it may come
/// back in another shape, as a list that is empty for a moment.
#[derive(Clone, Copy)]
struct Owed {
    scroll: WidgetId,
    /// The offset it was left at.
    offset: f64,
    widget: WidgetId,
    short: f64,
}

impl Pointer {
    /// The field whose Enter gave the focus up last, where no press came since.
    pub fn entered(&self) -> Option<WidgetId> {
        self.entered.get()
    }

    /// Enter gave the focus of `field` up, or Tab goes on from none.
    pub fn enter(&self, field: Option<WidgetId>) {
        self.entered.set(field);
    }

    /// Where the pointer is, in the window.
    pub fn at(&self) -> Option<Point> {
        self.at.get()
    }

    /// The scroll it is over.
    pub fn over(&self) -> Option<WidgetId> {
        self.over.get()
    }

    /// How many times the person has acted so far: what is kept for one wait ends with the next act.
    pub fn acts(&self) -> u64 {
        self.acts.get()
    }

    /// The person pressed, scrolled or struck a key.
    pub fn act(&self) {
        self.acts.update(|acts| acts.wrapping_add(1));
    }

    /// The root sees `event` before it goes to a widget.
    pub fn capture(&self, ctx: &mut EventCtx<'_>, event: &PointerEvent) {
        if matches!(event, PointerEvent::Down(_)) {
            self.enter(None);
        }
        let at = match event {
            PointerEvent::Down(e) | PointerEvent::Up(e) => Some(e.state.position),
            PointerEvent::Move(e) => Some(e.current.position),
            PointerEvent::Scroll(e) => Some(e.state.position),
            PointerEvent::Gesture(e) => Some(e.state.position),
            PointerEvent::Leave(_) | PointerEvent::Cancel(_) => None,
            PointerEvent::Enter(_) => return,
        };
        let at = at.map(|at| ctx.local_position(at));
        let acts = matches!(event, PointerEvent::Down(_) | PointerEvent::Scroll(_));
        if acts {
            self.act();
        }
        if self.at.replace(at) != at || acts {
            self.owed.set(None);
        }
        for (scroll, over) in self.moved() {
            ctx.mutate_later(scroll, move |scroll| tell(scroll, over));
        }
    }

    /// The root has laid the `scrolls` it shows out, each in its box.
    pub fn placed(&self, ctx: &mut LayoutCtx<'_>, scrolls: Vec<(WidgetId, Rect)>) {
        self.scrolls.replace(scrolls);
        for (scroll, over) in self.moved() {
            ctx.mutate_later(scroll, move |scroll| tell(scroll, over));
        }
    }

    /// A panel in the middle has laid its `scrolls` out, before the root that holds it and places it.
    pub fn inside(&self, scrolls: Vec<(WidgetId, Rect)>) {
        self.inside.replace(scrolls);
    }

    /// The scrolls of the middle, which stands at `at`, for the root's [`Pointer::placed`].
    pub fn of_middle(&self, at: Point) -> Vec<(WidgetId, Rect)> {
        let inside = self.inside.borrow();
        let placed = |(id, place): &(WidgetId, Rect)| (*id, *place + at.to_vec2());
        inside.iter().map(placed).collect()
    }

    /// The scroll the pointer has left and the one it has come over since the last time.
    fn moved(&self) -> Vec<(WidgetId, bool)> {
        let at = self.at.get();
        let scrolls = self.scrolls.borrow();
        let holds = |(_, place): &&(WidgetId, Rect)| at.is_some_and(|at| place.contains(at));
        let now = scrolls.iter().find(holds).map(|(scroll, _)| *scroll);
        let before = self.over.replace(now);
        if before == now {
            return Vec::new();
        }
        let left = before.map(|scroll| (scroll, false));
        left.into_iter()
            .chain(now.map(|scroll| (scroll, true)))
            .collect()
    }
}

fn tell(mut scroll: WidgetMut<'_, dyn Widget>, over: bool) {
    Scroll::pointed(&mut scroll.downcast::<Scroll<Flex>>(), over);
}

/// An end of a panel in parts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum End {
    Head,
    Foot,
}

/// A panel in a scroll: the drawer, a section of the side panel, the rows of a panel in its own window.
pub struct Panel<'b, 'a> {
    pub id: &'a str,
    /// Of a drawer in parts what keeps its place over or under the scroll, where a control of it is
    /// looked for ([`control`]).
    pub end: Option<End>,
    pub folded: bool,
    /// The bindings of its title.
    pub head: &'b [(WidgetId, Bound)],
    /// The items of its list, none of another content.
    pub shown: &'a [Content],
    /// Their bindings, or those of the other content as of one item.
    pub items: Vec<&'b [(WidgetId, Bound)]>,
    pub list: Option<WidgetId>,
    /// The box around its content; of a section, the whole of it too.
    pub body: Option<WidgetId>,
    pub whole: Option<WidgetId>,
}

/// An item of a panel's list as the rule takes them: a list of rows within the list, as a check has it,
/// is no item of its own, its items are. One of lines alone, as the page's facts over the thumbnails, is.
struct Leaf<'b, 'a> {
    content: Option<&'a Content>,
    own: Cow<'b, [(WidgetId, Bound)]>,
    /// The list it is in and its place there; of a content that is no list there is none.
    of: Option<WidgetId>,
    at: usize,
}

/// The list within the item `at` of `list` whose items are the `count` of a content, and what widgets
/// each of them holds; none where that is laid out another way.
fn within(
    tree: &impl Tree,
    list: WidgetId,
    at: usize,
    count: usize,
) -> Option<(WidgetId, HashMap<WidgetId, usize>)> {
    fn held(widget: &WidgetRef<'_, dyn Widget>, item: usize, out: &mut HashMap<WidgetId, usize>) {
        out.insert(widget.id(), item);
        for child in widget.children() {
            held(&child, item, out);
        }
    }
    // Alone in what is around it, which keeps it off its neighbors.
    fn find(
        widget: &WidgetRef<'_, dyn Widget>,
        count: usize,
    ) -> Option<(WidgetId, HashMap<WidgetId, usize>)> {
        let children = widget.children();
        if let Some(list) = widget.downcast::<Listing>() {
            let mut out = HashMap::new();
            for (item, child) in children.iter().take(count).enumerate() {
                held(child, item, &mut out);
            }
            return (list.inner().stand().len() == count).then_some((widget.id(), out));
        }
        let [child] = children.as_slice() else {
            return None;
        };
        find(child, count)
    }
    tree.look(list, |list| find(list.children().get(at)?, count))?
}

/// What an item of a list is to the rule.
struct Item<'a> {
    content: Option<&'a Content>,
    /// Of a row and of the text under one, the row's item and its key.
    row: Option<(usize, RowKey)>,
    under: bool,
}

/// The items of a panel, its rows and its other controls, each with its item.
struct Parts<'b, 'a> {
    leaves: Vec<Leaf<'b, 'a>>,
    items: Vec<Item<'a>>,
    rows: Vec<(usize, (WidgetId, Bound))>,
    others: Vec<(Option<usize>, (WidgetId, Bound))>,
}

impl Parts<'_, '_> {
    /// The controls outside the rows.
    fn controls(&self) -> Vec<(WidgetId, Bound)> {
        self.others.iter().map(|(_, own)| own.clone()).collect()
    }
}

/// Whether a press on a widget bound so does something.
fn acts(bound: &Bound) -> bool {
    let whole = matches!(
        bound,
        Bound::Sortable(_)
            | Bound::Rows
            | Bound::Own { acts: true, .. }
            | Bound::Picture { .. }
            | Bound::Stepped(..)
            | Bound::Pick
            | Bound::Choice
    );
    whole || !bound.runs().is_empty()
}

impl<'b, 'a> Panel<'b, 'a> {
    fn leaves(&self, tree: &impl Tree) -> Vec<Leaf<'b, 'a>> {
        let mut leaves = Vec::new();
        for (at, own) in self.items.iter().copied().enumerate() {
            let content = self.shown.get(at);
            if let (Some(Content::List(items)), Some(list)) = (content, self.list)
                && items.iter().any(|item| matches!(item, Content::Row { .. }))
                && let Some((list, holds)) = within(tree, list, at, items.len())
            {
                // One pass over the bindings: a list of all the rows has no upper limit.
                let mut owns = vec![Vec::new(); items.len()];
                for bound in own {
                    let item = holds.get(&bound.0).and_then(|item| owns.get_mut(*item));
                    if let Some(item) = item {
                        item.push(bound.clone());
                    }
                }
                let each = items.iter().zip(owns).enumerate();
                leaves.extend(each.map(|(at, (item, own))| Leaf {
                    content: Some(item),
                    own: Cow::Owned(own),
                    of: Some(list),
                    at,
                }));
                continue;
            }
            leaves.push(Leaf {
                content,
                own: Cow::Borrowed(own),
                of: self.list,
                at,
            });
        }
        leaves
    }

    fn parts(&self, tree: &impl Tree) -> Parts<'b, 'a> {
        let leaves = self.leaves(tree);
        let mut parts = Parts {
            leaves: Vec::new(),
            items: Vec::new(),
            rows: Vec::new(),
            others: Vec::new(),
        };
        let head = self.head.iter().filter(|(_, bound)| acts(bound));
        parts.others.extend(head.map(|own| (None, own.clone())));
        for (at, Leaf { content, own, .. }) in leaves.iter().enumerate() {
            let content = *content;
            let mut item = Item {
                content,
                row: None,
                under: false,
            };
            let row = || own.iter().find(|(_, bound)| RowKey::of(bound).is_some());
            match content {
                Some(Content::Row { .. }) if let Some(row) = row() => {
                    item.row = RowKey::of(&row.1).map(|key| (at, key));
                    parts.rows.push((at, row.clone()));
                }
                Some(Content::Under { run, .. }) => {
                    let of = |(_, (_, bound)): &&(usize, (WidgetId, Bound))| matches!(bound, Bound::Row { run: Some(own), .. } if own == run);
                    let row = parts.rows.iter().rev().find(of);
                    item.row = row.and_then(|(row, (_, bound))| Some((*row, RowKey::of(bound)?)));
                    item.under = true;
                }
                // The whole list is held and not its row: a dropped one goes where it was dropped.
                Some(Content::Sortable { .. }) => {
                    let list =
                        |(_, bound): &&(WidgetId, Bound)| matches!(bound, Bound::Sortable(_));
                    let list = own.iter().filter(list).cloned();
                    parts.others.extend(list.map(|list| (Some(at), list)));
                }
                _ => {
                    let own = own.iter().filter(|(_, bound)| acts(bound)).cloned();
                    parts.others.extend(own.map(|own| (Some(at), own)));
                }
            }
            parts.items.push(item);
        }
        parts.leaves = leaves;
        parts
    }
}

/// How the item `new` of one state of a list is the item `old` of another.
fn same(new: &[Item<'_>], at: usize, old: &[Item<'_>], was: usize) -> Same {
    let (Some(one), Some(two)) = (new.get(at), old.get(was)) else {
        return Same::default();
    };
    let equal = one.content.is_some() && one.content == two.content;
    if one.under != two.under {
        return Same::default();
    }
    match (&one.row, &two.row) {
        (Some((row, _)), Some((other, _))) if one.under => {
            let row = same(new, *row, old, *other);
            Same {
                equal: equal && row.equal,
                key: equal && row.key,
                rows: false,
            }
        }
        (Some((_, key)), Some((_, other))) => Same {
            equal,
            key: key == other,
            rows: true,
        },
        (None, None) => Same {
            equal,
            ..Same::default()
        },
        _ => Same::default(),
    }
}

fn bare(own: &[(usize, (WidgetId, Bound))]) -> Vec<(WidgetId, Bound)> {
    own.iter().map(|(_, own)| own.clone()).collect()
}

/// The box of a widget in the window.
fn place(tree: &impl Tree, id: WidgetId) -> Option<Rect> {
    tree.look(id, |widget| {
        let ctx = widget.ctx();
        ctx.window_transform().transform_rect_bbox(ctx.border_box())
    })
}

/// Whether a part of what the `panels` show is in view in the `scroll`: only their end may have gone out
/// of it. Not by the height the scroll knows, which is never less than its own box.
fn in_view(tree: &impl Tree, scroll: WidgetId, panels: &[Panel<'_, '_>]) -> bool {
    let Some(top) = place(tree, scroll).map(|scroll| scroll.y0) else {
        return true;
    };
    let mut ends = panels.iter().filter_map(|panel| {
        // Without the padding under it.
        tree.look(panel.list.or(panel.body).or(panel.whole)?, |widget| {
            let ctx = widget.ctx();
            let own = ctx.window_transform();
            own.transform_rect_bbox(ctx.content_box()).y1
        })
    });
    ends.any(|end| end > top)
}

/// The top of a list in the window, and that of each of the `leaves` and its height, from the list's.
fn stand(
    tree: &impl Tree,
    list: Option<WidgetId>,
    leaves: &[Leaf<'_, '_>],
) -> Option<(f64, Vec<(f64, f64)>)> {
    let top = place(tree, list?)?.y0;
    let mut out = Vec::with_capacity(leaves.len());
    for run in leaves.chunk_by(|a, b| a.of == b.of) {
        let list = run.first()?.of?;
        let by = place(tree, list)?.y0 - top;
        let own = tree.look(list, |list| {
            let list = list.downcast::<Listing>()?;
            let own = run.iter().map(|leaf| list.inner().stand().get(leaf.at));
            let own = own.map(|own| own.map(|(top, high)| (top + by, *high)));
            own.collect::<Option<Vec<_>>>()
        });
        out.extend(own??);
    }
    Some((top, out))
}

/// Has the lists of a panel hold their items at the `least` tops of its `leaves`, from the top of its
/// own `list`; none: hold nothing.
fn hold(tree: &mut impl Tree, list: WidgetId, leaves: &[Leaf<'_, '_>], least: Option<&[f64]>) {
    let mut lists = vec![(list, Vec::new())];
    for (at, leaf) in leaves.iter().enumerate() {
        let Some(of) = leaf.of else { continue };
        let at_least = least.and_then(|least| least.get(at)).copied();
        let index = lists.iter().position(|(list, _)| *list == of);
        let index = index.unwrap_or_else(|| {
            lists.push((of, Vec::new()));
            lists.len() - 1
        });
        if let (Some((_, own)), Some(at_least)) = (lists.get_mut(index), at_least) {
            own.resize(leaf.at, 0.0);
            own.push(at_least);
        }
    }
    // From above, for each stands under the ones before it.
    for (of, mut own) in lists {
        if of != list
            && let (Some(top), Some(inner)) = (place(tree, list), place(tree, of))
        {
            for least in &mut own {
                *least = (*least + top.y0 - inner.y0).max(0.0);
            }
        }
        tree.edit_id(of, |mut of| Listing::hold(&mut of.downcast(), own));
    }
}

/// What stands under the pointer as a refresh begins.
struct Anchor<'a> {
    /// The panel it is in, by its place among those of its scroll.
    panel: usize,
    widget: WidgetId,
    /// How it is found again: a row among the rows, any other control among the others.
    stood: Stood,
    row: bool,
    /// Whether it is a long list, which keeps its place by itself.
    long: bool,
    top: f64,
    /// How much lower it is to stand than that, by the scroll alone: no blank is made for it.
    short: f64,
    item: Option<usize>,
    /// The item of the row it is, or stands under.
    under: Option<usize>,
    items: Vec<Item<'a>>,
}

/// The row that the item `at` of a panel is, or stands under in its list: the text, the lines and the
/// buttons under a row are what it opened.
fn row_over(parts: &Parts<'_, '_>, at: usize) -> Option<usize> {
    let of = parts.leaves.get(at)?.of;
    let over = parts.leaves.iter().zip(&parts.items).take(at + 1).rev();
    let mut own = over.take_while(|(leaf, _)| leaf.of == of);
    own.find_map(|(_, item)| item.row.as_ref().map(|(row, _)| *row))
}

/// The panels of the scroll under the pointer as a refresh begins ([`before`]).
pub struct Before<'a> {
    anchor: Option<Anchor<'a>>,
    /// What is owed its place, where nothing else stands under the pointer.
    owed: Option<Anchor<'a>>,
    panels: Vec<Was<'a>>,
}

/// A panel as it stood.
struct Was<'a> {
    id: &'a str,
    folded: bool,
    list: Option<(f64, Vec<(f64, f64)>)>,
    /// The height of a section's content, and where the section begins.
    body: Option<f64>,
    top: Option<f64>,
}

/// What stands where among the `panels` of the scroll under the pointer, before they change.
pub fn before<'a>(tree: &impl Tree, pointer: &Pointer, panels: &[Panel<'_, 'a>]) -> Before<'a> {
    let was = panels.iter().map(|panel| Was {
        id: panel.id,
        folded: panel.folded,
        list: stand(tree, panel.list, &panel.leaves(tree)),
        body: (panel.body.and_then(|body| place(tree, body))).map(|body| body.height()),
        top: (panel.whole.and_then(|whole| place(tree, whole))).map(|whole| whole.y0),
    });
    let was: Vec<Was<'a>> = was.collect();
    let at = pointer.at();
    let under = at.and_then(|at| {
        let mut panels = panels.iter().zip(&was).enumerate();
        panels.find_map(|(index, (panel, was))| anchor(tree, (index, panel, was), On::At(at)))
    });
    let owed = pointer.owed.get().filter(|owed| {
        let stays = offset(tree, owed.scroll).is_some_and(|now| (now - owed.offset).abs() < 0.5);
        under.is_none() && pointer.over() == Some(owed.scroll) && stays
    });
    let owed = owed.and_then(|owed| {
        let on = On::Widget(owed.widget);
        let mut panels = panels.iter().zip(&was).enumerate();
        let own = panels.find_map(|(index, (panel, was))| anchor(tree, (index, panel, was), on));
        let short = owed.short;
        own.map(|own| Anchor { short, ..own })
    });
    Before {
        anchor: under,
        owed,
        panels: was,
    }
}

/// What a refresh would hold under the pointer in the `panels`, and whether that is their long list, whose
/// row it is not told.
pub fn under(tree: &impl Tree, pointer: &Pointer, panels: &[Panel<'_, '_>]) -> Option<bool> {
    before(tree, pointer, panels)
        .anchor
        .map(|anchor| anchor.long)
}

/// What is looked for in a panel, to be held.
#[derive(Clone, Copy)]
enum On {
    At(Point),
    Widget(WidgetId),
}

/// What of a panel is held with the pointer at a point: the row under it, whatever in the row it is on, or
/// the row over the text under it; else the innermost control that does something. Or a control by itself.
fn anchor<'a>(
    tree: &impl Tree,
    (panel, of, was): (usize, &Panel<'_, 'a>, &Was<'a>),
    on: On,
) -> Option<Anchor<'a>> {
    let parts = of.parts(tree);
    let row = match on {
        On::At(at) => {
            let item = was.list.as_ref().and_then(|(top, stand)| {
                let y = at.y - top;
                (stand.iter()).position(|(top, high)| *top <= y && y < top + high)
            });
            let row = item.and_then(|item| parts.items.get(item)?.row.as_ref());
            row.map(|(row, _)| *row)
        }
        On::Widget(own) => {
            let mut rows = parts.rows.iter();
            rows.find(|(_, (id, _))| *id == own).map(|(row, _)| *row)
        }
    };
    let (item, widget, stood, row) = if let Some(row) = row {
        let (_, (widget, _)) = parts.rows.iter().find(|(item, _)| *item == row)?;
        let stood = Stood::of(&bare(&parts.rows), *widget, false)?;
        (Some(row), *widget, stood, true)
    } else {
        let under = parts.others.iter().filter_map(|(item, (widget, _))| {
            let place = place(tree, *widget).filter(|place| match on {
                On::At(at) => place.contains(at),
                On::Widget(own) => own == *widget,
            })?;
            Some((place.area(), *item, *widget))
        });
        let (_, item, widget) = under.min_by(|a, b| a.0.total_cmp(&b.0))?;
        let others = parts.controls();
        (item, widget, Stood::of(&others, widget, false)?, false)
    };
    Some(Anchor {
        panel,
        widget,
        stood,
        row,
        long: (parts.others.iter())
            .any(|(_, (id, bound))| *id == widget && matches!(bound, Bound::Rows)),
        top: place(tree, widget)?.y0,
        short: 0.0,
        item,
        under: item.and_then(|item| row_over(&parts, item)),
        items: parts.items,
    })
}

/// Brings what was under the pointer back to where it stood, once the panels have changed to `panels`
/// and are laid out: what is over it in its list keeps its top, a section over its own its height, and
/// the scroll goes by the rest. Of a row and of what stands under one the rows close up instead: the
/// scroll goes by the lines that came, back by no more than the rule has scrolled, and what is held does
/// not go out at the top of the view. Where nothing of the panels is left in view, the scroll goes back
/// to their end. Whether a control is held that is no long list.
pub fn after(
    tree: &mut impl Tree,
    pointer: &Pointer,
    before: Before<'_>,
    panels: &[Panel<'_, '_>],
) -> bool {
    let Some(scroll) = pointer.over() else {
        return false;
    };
    pointer.owed.set(None);
    // Off before the heights are compared: a section that has grown again would be cut.
    for body in pointer.higher.take() {
        tree.edit_id(body.0, |mut body| {
            SizedBox::unset_height(&mut body.downcast())
        });
    }
    // What is owed its place, where the change brings it nearer to that.
    let owed = before.owed.map(|own| {
        let now = (before.panels.get(own.panel))
            .and_then(|was| panels.iter().find(|panel| panel.id == was.id))
            .and_then(|panel| found(&own, &panel.parts(tree)))
            .and_then(|(_, widget)| Some((widget, place(tree, widget)?.y0)));
        let nearer = now.is_some_and(|(_, now)| now > own.top + 0.5);
        (own, now.map(|(widget, _)| widget), nearer)
    });
    let (anchor, waits) = match owed {
        Some((own, _, true)) => (Some(own), None),
        Some((own, widget, false)) => (
            before.anchor,
            widget.map(|widget| (widget, own.top + own.short)),
        ),
        None => (before.anchor, None),
    };
    let long = (anchor.as_ref()).and_then(|own| own.long.then_some(own.widget));
    let held = match anchor {
        Some(anchor) => put_back(tree, scroll, pointer, (anchor, &before.panels), panels),
        None => {
            told(tree, scroll, pointer, panels, (None, 0.0));
            false
        }
    };
    if let Some((widget, top)) = waits
        && let Some(now) = place(tree, widget)
    {
        owe(tree, pointer, scroll, (widget, top - now.y0));
    }
    let under = |list| {
        pointer
            .at()
            .zip(place(tree, list))
            .is_some_and(|(at, list)| list.contains(at))
    };
    let stays = match long {
        // One still under the pointer stays, and its row with it.
        Some(list) => under(list),
        // So does whatever is held: it is under the pointer, so in view.
        None => in_view(tree, scroll, panels),
    };
    if !stays {
        tree.edit_id(scroll, |mut scroll| {
            Scroll::to_end(&mut scroll.downcast::<Scroll<Flex>>());
        });
    }
    held && long.is_none()
}

fn offset(tree: &impl Tree, scroll: WidgetId) -> Option<f64> {
    tree.look(scroll, |scroll| {
        Some(scroll.downcast::<Scroll<Flex>>()?.inner().offset())
    })?
}

/// Notes that `widget` stands higher than its place by `short`.
fn owe(tree: &impl Tree, pointer: &Pointer, scroll: WidgetId, (widget, short): (WidgetId, f64)) {
    let owed = offset(tree, scroll).filter(|_| short > 0.5);
    pointer.owed.set(owed.map(|offset| Owed {
        scroll,
        offset,
        widget,
        short,
    }));
}

/// What `anchor` is among the `parts` of its panel now, with its item.
fn found(anchor: &Anchor<'_>, parts: &Parts<'_, '_>) -> Option<(Option<usize>, WidgetId)> {
    if anchor.row {
        let row = anchor.stood.find(&bare(&parts.rows), false)?;
        let mut rows = parts.rows.iter();
        return (rows.find(|(_, (id, _))| *id == row)).map(|(item, (id, _))| (Some(*item), *id));
    }
    let others = parts.controls();
    let stays = others.iter().any(|(id, _)| *id == anchor.widget);
    let other = match stays {
        true => anchor.widget,
        false => anchor.stood.find(&others, false)?,
    };
    let mut others = parts.others.iter();
    (others.find(|(_, (id, _))| *id == other)).map(|(item, (id, _))| (*item, *id))
}

/// The part of [`after`] for `anchor`, what was under the pointer, among the panels as they stood,
/// `before`. Whether it is held.
fn put_back(
    tree: &mut impl Tree,
    scroll: WidgetId,
    pointer: &Pointer,
    (anchor, before): (Anchor<'_>, &[Was<'_>]),
    panels: &[Panel<'_, '_>],
) -> bool {
    let Some(was) = before.get(anchor.panel) else {
        return false;
    };
    let Some(index) = panels.iter().position(|panel| panel.id == was.id) else {
        return false;
    };
    let Some(panel) = panels.get(index) else {
        return false;
    };
    let parts = panel.parts(tree);
    let Some((item, widget)) = found(&anchor, &parts) else {
        told(tree, scroll, pointer, panels, (None, 0.0));
        return false;
    };
    let rows = anchor
        .under
        .zip(item.and_then(|item| row_over(&parts, item)));
    let alone = anchor.short > 0.0;
    if !alone
        && let (Some(was_at), Some(at), Some((old_top, old))) = (anchor.item, item, &was.list)
        && let Some((top, now)) = stand(tree, panel.list, &parts.leaves)
        && let Some(own) = place(tree, widget)
        && let (Some((old_item, _)), Some((new_item, _))) = (old.get(was_at), now.get(at))
        && let Some(list) = panel.list
    {
        let kept = Kept {
            item: [was_at, at],
            inside: [anchor.top - old_top - old_item, own.y0 - top - new_item],
        };
        let tops: Vec<f64> = old.iter().map(|(top, _)| *top).collect();
        let same = |new, old| same(&parts.items, new, &anchor.items, old);
        let mut least = least_tops(&tops, parts.items.len(), kept, same);
        if let (Some((was_row, row)), Some(least)) = (rows, &mut least) {
            let was = old.get(was_row).map(|(top, _)| *top);
            close_up(
                tree,
                list,
                &parts.leaves,
                least,
                (row, same(row, was_row)),
                was,
            );
        }
        hold(tree, list, &parts.leaves, least.as_deref());
        if least.is_none() {
            told(tree, scroll, pointer, panels, (None, 0.0));
            return false;
        }
    }
    let over = panels.get(..index).unwrap_or_default();
    let olds = before.get(..anchor.panel).unwrap_or_default();
    for panel in over.iter().filter(|_| !alone) {
        let as_was = |was: &&Was<'_>| was.id == panel.id && was.folded == panel.folded;
        if let Some(body) = panel.body
            && let Some(high) = olds.iter().find(as_was).and_then(|was| was.body)
            && let Some(own) = place(tree, body)
            && own.height() < high
        {
            tree.edit_id(body, |mut body| {
                SizedBox::set_height(&mut body.downcast(), high.px());
            });
            let mut higher = pointer.higher.borrow_mut();
            higher.push((body, own.height()));
        }
    }
    // One opened, closed or folded is left out: the panel moves by what that one took or gave.
    let extents = |tops: Vec<(Option<f64>, bool)>| -> f64 {
        let next = tops.iter().skip(1);
        let extents = tops.iter().zip(next).map(|((top, other), (next, _))| {
            let extent = || Some((*next)? - (*top)?);
            other.then(extent).flatten().unwrap_or_default()
        });
        extents.sum()
    };
    let new_tops = over.iter().chain([panel]).map(|panel| {
        let stays = olds
            .iter()
            .any(|was| (was.id, was.folded) == (panel.id, panel.folded));
        let top = panel.whole.and_then(|whole| place(tree, whole));
        (top.map(|top| top.y0), !stays)
    });
    let new_tops = new_tops.collect();
    let old_tops = olds.iter().chain([was]).map(|was| {
        let stays = over
            .iter()
            .any(|panel| (was.id, was.folded) == (panel.id, panel.folded));
        (was.top, !stays)
    });
    let moved = extents(new_tops) - extents(old_tops.collect());
    let Some(now) = place(tree, widget) else {
        return false;
    };
    let to = anchor.top + anchor.short;
    let by = now.y0 - to - moved;
    let by = match rows {
        Some(_) => closed_up(tree, scroll, by, (to, now.y0)),
        None => by,
    };
    told(tree, scroll, pointer, panels, (Some(widget), by));
    true
}

/// The part of `by` that the `scroll` goes by where the rows closed up, with what is held from `was` to
/// `now`. A row that went up stays there, not held where the lines were: the scroll gives back only what
/// the rule has scrolled, as for lines that came and went. It gives more where what is held would else be
/// above the top of the view, or above where it stood if that was higher.
fn closed_up(tree: &impl Tree, scroll: WidgetId, by: f64, (was, now): (f64, f64)) -> f64 {
    let scrolled = tree.look(scroll, |scroll| {
        Some(scroll.downcast::<Scroll<Flex>>()?.inner().scrolled())
    });
    let by = by.max(-scrolled.flatten().unwrap_or_default());
    match place(tree, scroll) {
        Some(view) => by.min(now - was.min(view.y0)),
        None => by,
    }
}

/// Takes from the `least` tops all that would leave a blank over the anchor's row, at the item `row` now
/// and as `stays` says of it and the one before: of a row that stays open its own items alone are held,
/// as far under it as they stood, `was` its top before the change.
fn close_up(
    tree: &mut impl Tree,
    list: WidgetId,
    leaves: &[Leaf<'_, '_>],
    least: &mut [f64],
    (row, stays): (usize, Same),
    was: Option<f64>,
) {
    // Where the row stands with nothing held.
    hold(tree, list, leaves, None);
    let up = (stays.equal || stays.key).then(|| {
        let (_, now) = stand(tree, Some(list), leaves)?;
        Some((was? - now.get(row)?.0).max(0.0))
    });
    let up = up.flatten();
    for (at, least) in least.iter_mut().enumerate() {
        *least = match up {
            Some(up) if at > row => (*least - up).max(0.0),
            _ => 0.0,
        };
    }
}

/// Has the scroll go by `by` and tells it what is blank in it now; where that is too much of what is in
/// sight all of it closes first, and the scroll goes by that too, for what is `held` to stand where it was
/// to, or with nothing held what is at the top of the view.
fn told(
    tree: &mut impl Tree,
    scroll: WidgetId,
    pointer: &Pointer,
    panels: &[Panel<'_, '_>],
    (held, mut by): (Option<WidgetId>, f64),
) {
    let Some(view) = place(tree, scroll) else {
        return;
    };
    let top = view.y0;
    let (mut blanks, mut places) = (Vec::new(), Vec::new());
    for panel in panels {
        let grid = panel.items.iter().copied().flatten();
        let mut grid = grid.filter_map(|(id, bound)| match bound {
            Bound::Own {
                blank: Some(Close(close)),
                ..
            } => Some((*id, *close)),
            _ => None,
        });
        let Some(list) = panel.list else { continue };
        let mut lists = vec![list];
        for of in panel.leaves(tree).iter().filter_map(|leaf| leaf.of) {
            if !lists.contains(&of) {
                lists.push(of);
            }
        }
        for list in lists {
            let Some(own) = place(tree, list) else {
                continue;
            };
            let blank = tree.look(list, |list| {
                Some(list.downcast::<Listing>()?.inner().blanks())
            });
            let blank = blank.flatten().unwrap_or_default();
            if blank.is_empty() {
                // Nothing would close what is held there once the pointer has left: lines that came now and
                // go then would leave a blank.
                tree.edit_id(list, |mut list| {
                    Listing::hold(&mut list.downcast(), Vec::new());
                });
            } else {
                blanks.push(Blank {
                    id: list,
                    close: |mut list| Listing::hold(&mut list.downcast(), Vec::new()),
                });
                // A grid moves with the blanks over it.
                blanks.extend(grid.next().map(|(id, close)| Blank { id, close }));
                places.extend(blank.into_iter().map(|[y, high]| [own.y0 - top + y, high]));
            }
        }
    }
    for (body, high) in &*pointer.higher.borrow() {
        if let Some(own) = place(tree, *body) {
            blanks.push(Blank {
                id: *body,
                close: |mut body| SizedBox::unset_height(&mut body.downcast()),
            });
            places.push([own.y0 - top + high, own.height() - high]);
        }
    }
    let offset = offset(tree, scroll).unwrap_or_default();
    // No further up than its top.
    let gone = by.max(-offset);
    let seen = places.iter().map(|[y, high]| {
        let (from, to) = (y - gone, y - gone + high);
        (to.min(view.height()) - from.max(0.0)).max(0.0)
    });
    if seen.sum::<f64>() > view.height() * MOST_BLANK {
        let stands = |tree: &_| held.and_then(|held| place(tree, held)).map(|own| own.y0);
        let was = stands(tree);
        for blank in std::mem::take(&mut blanks) {
            tree.edit_id(blank.id, blank.close);
        }
        pointer.higher.take();
        let over = places.iter().map(|[y, high]| (-y).clamp(0.0, *high));
        by += match stands(tree).zip(was) {
            Some((now, was)) => now - was,
            None => -over.sum::<f64>(),
        };
        places.clear();
    }
    tree.edit_id(scroll, |mut scroll| {
        let mut scroll = scroll.downcast::<Scroll<Flex>>();
        let offset = scroll.widget.offset();
        for [y, _] in &mut places {
            *y += offset;
        }
        Scroll::hold(&mut scroll, by, (blanks, places));
    });
    if let Some(held) = held {
        owe(tree, pointer, scroll, (held, -(offset + by)));
    }
}

/// A control of a panel that acted, as it is looked for once the panels have changed.
pub struct Control {
    panel: String,
    end: Option<End>,
    /// The row it is of, and in it the control itself, but for the row's own click.
    row: Option<Stood>,
    own: Option<Stood>,
}

/// What the row `item` holds but itself: its buttons and its triangle, and those of the text under it.
fn inside(parts: &Parts<'_, '_>, item: usize) -> Vec<(WidgetId, Bound)> {
    let own = parts.leaves.iter().zip(&parts.items);
    let own = own.filter(|(_, of)| of.row.as_ref().is_some_and(|(row, _)| *row == item));
    let own = own.flat_map(|(leaf, _)| leaf.own.iter());
    own.filter(|(_, bound)| !matches!(bound, Bound::Row { .. }) && acts(bound))
        .cloned()
        .collect()
}

/// The control `widget` of one of the `panels`, before they change; none of a row of a long list, which
/// is no item of its own.
pub fn control(tree: &impl Tree, panels: &[Panel<'_, '_>], widget: WidgetId) -> Option<Control> {
    panels.iter().find_map(|panel| {
        let parts = panel.parts(tree);
        let holds = |leaf: &Leaf<'_, '_>| leaf.own.iter().any(|(id, _)| *id == widget);
        let item = parts.leaves.iter().position(holds);
        let row = item.and_then(|item| parts.items.get(item)?.row.as_ref());
        let (row, own) = match row {
            Some((item, _)) => {
                let (_, (row, _)) = parts.rows.iter().find(|(of, _)| of == item)?;
                let row = Stood::of(&bare(&parts.rows), *row, false)?;
                let own = Stood::of(&inside(&parts, *item), widget, false);
                (Some(row), own)
            }
            None => (None, Some(Stood::of(&parts.controls(), widget, false)?)),
        };
        Some(Control {
            panel: panel.id.to_string(),
            end: panel.end,
            row,
            own,
        })
    })
}

impl Control {
    /// Its counterpart among the `panels` now, where the pointer is on it.
    pub fn under(
        &self,
        tree: &impl Tree,
        pointer: &Pointer,
        panels: &[Panel<'_, '_>],
    ) -> Option<WidgetId> {
        let at = pointer.at()?;
        let on = |id: &WidgetId| place(tree, *id).is_some_and(|place| place.contains(at));
        let of = |panel: &&Panel<'_, '_>| panel.id == self.panel && panel.end == self.end;
        let panel = panels.iter().find(of)?;
        let parts = panel.parts(tree);
        let Some(row) = &self.row else {
            let own = self.own.as_ref()?.find(&parts.controls(), false);
            return own.filter(on);
        };
        let row = row.find(&bare(&parts.rows), false)?;
        let (item, _) = parts.rows.iter().find(|(_, (id, _))| *id == row)?;
        if let Some(own) = &self.own {
            return own.find(&inside(&parts, *item), false).filter(on);
        }
        // The text under the row is a part of it.
        let own = parts.leaves.iter().zip(&parts.items);
        let own = own.filter(|(_, of)| of.row.as_ref().is_some_and(|(row, _)| row == item));
        let mut own = own.flat_map(|(leaf, _)| leaf.own.iter());
        own.any(|(id, bound)| matches!(bound, Bound::Row { .. }) && on(id))
            .then_some(row)
    }
}

#[cfg(test)]
mod tests {
    use super::{Kept, Same, least_tops};

    /// An item of a list of the test: a row of a key, open or not, the text under a row, a line.
    #[derive(Clone, Copy, PartialEq)]
    enum Item {
        Row(char, bool),
        /// The text, and the row it is under.
        Under(&'static str, char, bool),
        Line(&'static str),
    }
    use Item::{Line, Row, Under};

    fn same(new: Item, old: Item) -> Same {
        let (equal, key, rows) = match (new, old) {
            (Row(a, _), Row(b, _)) => (new == old, a == b, true),
            (Under(one, a, _), Under(two, b, _)) => (new == old, one == two && a == b, false),
            _ => (new == old, false, false),
        };
        Same { equal, key, rows }
    }

    /// The items 10 high, one under another: the tops after the change from `old` to `new`, `kept` in
    /// each the held one.
    fn tops(old: &[Item], new: &[Item], kept: [usize; 2]) -> Option<Vec<f64>> {
        let was: Vec<f64> = (0..old.len()).map(|at| at as f64 * 10.0).collect();
        let kept = Kept {
            item: kept,
            inside: [4.0, 4.0],
        };
        let least = least_tops(&was, new.len(), kept, |a, b| same(new[a], old[b]))?;
        let mut under = 0.0;
        let tops = least.iter().map(|least| {
            let top = f64::max(under, *least);
            under = top + 10.0;
            top
        });
        Some(tops.collect())
    }

    /// what is over the held item keeps its top, the blank standing where the lines went.
    #[test]
    fn what_is_above_keeps_its_top() {
        let [a, b, c, d] = ["a", "b", "c", "d"].map(Line);
        let next = Line("next");
        // A line gone in the middle, and two at two places.
        assert_eq!(
            tops(&[a, b, c, next, d], &[a, c, next, d], [3, 2]),
            Some(vec![0.0, 20.0, 30.0, 40.0])
        );
        assert_eq!(
            tops(&[a, b, c, d, next], &[b, d, next], [4, 2]),
            Some(vec![10.0, 30.0, 40.0])
        );
        // A line that came: what is under it goes down, and the scroll makes up for that.
        assert_eq!(
            tops(&[a, next], &[a, b, next], [1, 2]),
            Some(vec![0.0, 10.0, 20.0])
        );
        // The held item is another one now, and nothing over it is as it was: it stands alone.
        assert_eq!(
            tops(&[a, b, next], &[c, Line("changed")], [2, 1]),
            Some(vec![0.0, 20.0])
        );

        // The row over the lines that went has closed: another item, and the same row.
        let (open, closed) = (Row('A', true), Row('A', false));
        assert_eq!(
            tops(&[a, open, b, c, next], &[closed, next], [4, 1]),
            Some(vec![10.0, 40.0])
        );

        // Its lines may be equal to those of the row that opened: no other order.
        let (under, opened) = (Row('B', false), Row('B', true));
        assert_eq!(
            tops(&[open, b, under], &[closed, opened, b], [2, 1]),
            Some(vec![0.0, 20.0, 30.0])
        );
        // A row that came from under the held one, or went there, is.
        assert_eq!(tops(&[a, next, under], &[a, under, next], [1, 2]), None);
        assert_eq!(tops(&[a, under, next], &[a, next, under], [2, 1]), None);

        // Two rows of one key, a text equal to the other's under each: the nearer went, and the
        // upper one keeps its own place and its text's.
        let of = |open| [Row('K', open), Under("why", 'K', open)];
        let ([one, why], [two, why_2]) = (of(true), of(false));
        assert_eq!(
            tops(&[one, why, two, why_2, next], &[one, why, next], [4, 2]),
            Some(vec![0.0, 10.0, 40.0])
        );
    }
}
