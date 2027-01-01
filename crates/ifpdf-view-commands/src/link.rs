//! Linked views: how one view's page stands to another's, where
//! a view goes when another one leads, and the sets of views linked. Over any key of a view, with
//! no session and no toolkit.
//!
//! Each member of a set holds how it stands to the set's common sheet. A follower's place is made
//! from the leader's place and these two alone, never from its own last place, so that a thousand
//! moves and every limit met on the way leave the correspondence whole.

use crate::view::Orientation;

/// Where a view stands: what a link reads and gives.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Place {
    /// The page's number, from 1.
    pub page: usize,
    /// Logical pixels a point.
    pub scale: f64,
    pub orientation: Orientation,
    /// The page point in the middle of the window: from the page's top left corner, y down.
    pub center: [f64; 2],
    /// The middle of what the view shows whole (`View::stage`), in the same points.
    pub middle: [f64; 2],
    /// Whether a pan moves the page, along the page's own two axes.
    pub moves: [bool; 2],
}

/// How one view stands to another: its own, from the other's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct Stand {
    /// The own page's number less the other's.
    pub page: i64,
    /// The own point of a point of the other's page: turned and mirrored about the page's top left
    /// corner, then moved by `shift` points. Of the front alone.
    pub turn: Orientation,
    pub shift: [f64; 2],
    /// The own scale over the other's.
    pub zoom: f64,
    /// The own orientation is the other's after this.
    pub look: Orientation,
}

/// Where a follower goes.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Follow {
    /// It has no page for the leader's: the number it would be.
    NoPage(i64),
    To {
        page: usize,
        orientation: Orientation,
        scale: f64,
        /// The own point to stand in the middle of the window; where the own page fits, the pan
        /// limits center the page instead.
        center: [f64; 2],
    },
}

/// The own axes of a pair told along the other's page, turned by `turn` to them.
fn across(turn: Orientation, axes: [bool; 2]) -> [bool; 2] {
    let [x, y] = axes;
    if turn.turns() % 2 == 1 { [y, x] } else { axes }
}

/// A product of scales that stays a scale.
fn zoomed(by: f64) -> f64 {
    by.clamp(f64::MIN_POSITIVE, f64::MAX)
}

impl Stand {
    /// The two views stand alike.
    pub(crate) const SAME: Stand = Stand {
        page: 0,
        turn: Orientation::UPRIGHT,
        shift: [0.0, 0.0],
        zoom: 1.0,
        look: Orientation::UPRIGHT,
    };

    /// The own axes along which both pages move in their windows, `other` standing in `turn` to `own`:
    /// along another the window has put the page, not the person.
    pub(crate) fn moving(own: &Place, other: &Place, turn: Orientation) -> [bool; 2] {
        let [x, y] = across(turn, other.moves);
        [own.moves[0] && x, own.moves[1] && y]
    }

    /// How `own` stands to `other` now. In one document a place is the same place however each
    /// view is turned; in two they correspond as they stand on the screen. The points in the
    /// middle of the two windows correspond, and along an own axis on which either page fits, the
    /// middles of what they show: there the window has put the page, not the person.
    pub(crate) fn read(own: &Place, other: &Place, one_document: bool) -> Stand {
        let look = other.orientation.undone().after(own.orientation);
        let turn = if one_document {
            Orientation::UPRIGHT
        } else {
            look.undone().of_front()
        };
        let [cx, cy] = turn.way(other.center);
        let [mx, my] = turn.way(other.middle);
        let along = |moves: bool, centers: [f64; 2], middles: [f64; 2]| {
            let [own, other] = if moves { centers } else { middles };
            own - other
        };
        let [x, y] = Stand::moving(own, other, turn);
        Stand {
            page: number(own.page).saturating_sub(number(other.page)),
            turn,
            shift: [
                along(x, [own.center[0], cx], [own.middle[0], mx]),
                along(y, [own.center[1], cy], [own.middle[1], my]),
            ],
            zoom: zoomed(own.scale / other.scale),
            look,
        }
    }

    /// This, then `next`: with this one of B to A and `next` of C to B, that of C to A.
    pub(crate) fn then(self, next: Stand) -> Stand {
        let [x, y] = next.turn.way(self.shift);
        Stand {
            page: self.page.saturating_add(next.page),
            turn: next.turn.after(self.turn),
            shift: [x + next.shift[0], y + next.shift[1]],
            zoom: zoomed(self.zoom * next.zoom),
            look: self.look.after(next.look),
        }
    }

    /// How the other stands to this one.
    pub(crate) fn inverse(self) -> Stand {
        let turn = self.turn.undone();
        Stand {
            page: self.page.saturating_neg(),
            turn,
            shift: turn.way(self.shift.map(|along| 0.0 - along)),
            zoom: zoomed(1.0 / self.zoom),
            look: self.look.undone(),
        }
    }
}

/// A page's number as a link counts it.
fn number(page: usize) -> i64 {
    i64::try_from(page).unwrap_or(i64::MAX)
}

/// Where the view standing at `own`, of a document of `pages`, goes when `leader` leads it by
/// `stand`. Along an own axis on which the leader's page fits it keeps its own center: there
/// the leader's middle is its window's doing. Whether the own page fits is not looked at.
pub(crate) fn follow(leader: &Place, stand: &Stand, own: &Place, pages: usize) -> Follow {
    let page = number(leader.page).saturating_add(stand.page);
    let Some(page_here) = (usize::try_from(page).ok()).filter(|page| (1..=pages).contains(page))
    else {
        return Follow::NoPage(page);
    };
    let [x, y] = stand.turn.way(leader.center);
    let [leads_x, leads_y] = across(stand.turn, leader.moves);
    let [own_x, own_y] = own.center;
    Follow::To {
        page: page_here,
        orientation: leader.orientation.after(stand.look),
        scale: zoomed(leader.scale * stand.zoom),
        center: [
            if leads_x { x + stand.shift[0] } else { own_x },
            if leads_y { y + stand.shift[1] } else { own_y },
        ],
    }
}

/// A view in a set.
#[derive(Clone, Debug)]
struct Member<K> {
    key: K,
    /// How it stands to the set's common sheet.
    stand: Stand,
    /// It neither leads nor follows for now.
    alone: bool,
    /// The page the leader's asks of it and it has not.
    missing: Option<i64>,
    /// A person has set how it stands.
    hand: bool,
}

impl<K> Member<K> {
    fn new(key: K, stand: Stand) -> Member<K> {
        Member {
            key,
            stand,
            alone: false,
            missing: None,
            hand: false,
        }
    }
}

/// Two views or more linked with each other.
#[derive(Clone, Debug)]
struct Set<K> {
    members: Vec<Member<K>>,
    /// The view that led last: linked and not alone.
    leader: Option<K>,
}

impl<K: Copy + Eq> Set<K> {
    fn member(&self, key: K) -> Option<&Member<K>> {
        self.members.iter().find(|member| member.key == key)
    }

    fn member_mut(&mut self, key: K) -> Option<&mut Member<K>> {
        self.members.iter_mut().find(|member| member.key == key)
    }

    /// Nothing is asked of any view any more.
    fn ask_nothing(&mut self) {
        for member in &mut self.members {
            member.missing = None;
        }
    }

    /// `key` is no longer the last leader; what it asked of the others goes with it.
    fn led_no_more(&mut self, key: K) {
        if self.leader == Some(key) {
            self.leader = None;
            self.ask_nothing();
        }
    }
}

/// The sets of linked views. A view is in one at most, and a set has two members at least.
#[derive(Clone, Debug)]
pub(crate) struct Links<K> {
    sets: Vec<Set<K>>,
    /// Views tied to a member, each with it: no members themselves. Such a one stands
    /// where its member stands, moves alone where that does, and the two lead each other always.
    ties: Vec<(K, K)>,
}

impl<K> Default for Links<K> {
    fn default() -> Links<K> {
        Links {
            sets: Vec::new(),
            ties: Vec::new(),
        }
    }
}

impl<K: Copy + Eq> Links<K> {
    /// The member `key` stands for: that one it is tied to, else itself.
    fn of(&self, key: K) -> K {
        let tie = self.ties.iter().find(|(tied, _)| *tied == key);
        tie.map_or(key, |(_, to)| *to)
    }

    /// The views tied to the member `key`.
    fn tied_to(&self, key: K) -> impl Iterator<Item = K> {
        let ties = self.ties.iter().filter(move |(_, to)| *to == key);
        ties.map(|(tied, _)| *tied)
    }

    /// Ties `key`, a member of no set, to the member `to`.
    pub(crate) fn tie(&mut self, key: K, to: K) {
        self.untie(key);
        self.ties.push((key, to));
    }

    pub(crate) fn untie(&mut self, key: K) {
        self.ties.retain(|(tied, _)| *tied != key);
    }

    fn set(&self, key: K) -> Option<&Set<K>> {
        let key = self.of(key);
        self.sets.iter().find(|set| set.member(key).is_some())
    }

    fn set_mut(&mut self, key: K) -> Option<&mut Set<K>> {
        let key = self.of(key);
        self.sets.iter_mut().find(|set| set.member(key).is_some())
    }

    fn member(&self, key: K) -> Option<&Member<K>> {
        self.set(key)?.member(self.of(key))
    }

    fn member_mut(&mut self, key: K) -> Option<&mut Member<K>> {
        let of = self.of(key);
        self.set_mut(key)?.member_mut(of)
    }

    pub(crate) fn linked(&self, key: K) -> bool {
        self.set(key).is_some()
    }

    /// Whether the view is linked and moves alone for now.
    pub(crate) fn alone(&self, key: K) -> bool {
        self.member(key).is_some_and(|member| member.alone)
    }

    /// The page the last lead asked of the view and it has not.
    pub(crate) fn missing(&self, key: K) -> Option<i64> {
        self.member(key)?.missing
    }

    /// Notes whether the view has the page the last lead asked of it; whether that is news.
    pub(crate) fn set_missing(&mut self, key: K, page: Option<i64>) -> bool {
        (self.member_mut(key))
            .is_some_and(|member| std::mem::replace(&mut member.missing, page) != page)
    }

    /// The views linked with this one, in the order they were linked in; of one tied, those of its
    /// member. No tied one is among them.
    pub(crate) fn others(&self, key: K) -> Vec<K> {
        let key = self.of(key);
        let members = self.set(key).map_or(&[][..], |set| &set.members);
        let keys = members.iter().map(|member| member.key);
        keys.filter(|other| *other != key).collect()
    }

    /// How `own` stands to `other`, both of one set.
    pub(crate) fn between(&self, own: K, other: K) -> Option<Stand> {
        let (own, other) = (self.of(own), self.of(other));
        if own == other {
            return Some(Stand::SAME);
        }
        let set = self.set(own)?;
        let (own, other) = (set.member(own)?, set.member(other)?);
        Some(other.stand.inverse().then(own.stand))
    }

    /// Whom the view leads, each with how it stands to it: nobody of the set where it moves alone, a
    /// view tied to it, or that it is tied to, always.
    pub(crate) fn led_by(&self, key: K) -> Vec<(K, Stand)> {
        let own = self.of(key);
        let mut led = vec![(own, Stand::SAME)];
        if let Some((set, leader)) = (self.set(own))
            .and_then(|set| Some((set, set.member(own)?)))
            .filter(|(_, leader)| !leader.alone)
        {
            let back = leader.stand.inverse();
            let others = (set.members.iter()).filter(|member| member.key != own && !member.alone);
            led.extend(others.map(|member| (member.key, back.then(member.stand))));
        }
        let whole = led.iter().flat_map(|(member, stand)| {
            let tied = self.tied_to(*member).map(|tied| (tied, *stand));
            std::iter::once((*member, *stand)).chain(tied)
        });
        whole.filter(|(led, _)| *led != key).collect()
    }

    /// The view that led this one's set last. Of one that moves alone and a view tied to it, that
    /// member.
    pub(crate) fn leader(&self, key: K) -> Option<K> {
        let own = self.of(key);
        if self.alone(own) {
            return (self.tied_to(own).next()).map(|_| own);
        }
        self.set(own)?.leader
    }

    /// The view leads its set now; not one that moves alone.
    pub(crate) fn lead(&mut self, key: K) {
        let key = self.of(key);
        if let Some(set) = self.set_mut(key)
            && let Some(member) = set.member_mut(key)
            && !member.alone
        {
            member.missing = None;
            set.leader = Some(key);
        }
    }

    /// Links `this` with `other`, `stand` being how this one stands to it: the other joins
    /// this one's set, leaving its own; where this one has none, it joins the other's; where
    /// neither has one, they make one. In one set already, this one stands by `stand` from now on.
    pub(crate) fn link(&mut self, this: K, other: K, stand: Stand) {
        if this == other {
            return;
        }
        let together = (self.set(this)).is_some_and(|set| set.member(other).is_some());
        if together || !self.linked(this) {
            let Some(sheet) = self.member(other).map(|member| member.stand) else {
                self.sets.push(Set {
                    members: vec![Member::new(other, Stand::SAME), Member::new(this, stand)],
                    leader: None,
                });
                return;
            };
            let joined = Member::new(this, sheet.then(stand));
            if let Some(set) = self.set_mut(this) {
                if let Some(member) = set.member_mut(this) {
                    *member = joined;
                }
                // The last leader stands to the others in another way than it asked by.
                if set.leader == Some(this) {
                    set.ask_nothing();
                }
            } else if let Some(set) = self.set_mut(other) {
                set.members.push(joined);
            }
        } else {
            self.leave(other);
            if let Some(set) = self.set_mut(this)
                && let Some(sheet) = set.member(this).map(|member| member.stand)
            {
                let joined = Member::new(other, sheet.then(stand.inverse()));
                set.members.push(joined);
            }
        }
    }

    /// The view leaves its set; the last one left is no longer linked either.
    pub(crate) fn leave(&mut self, key: K) {
        if let Some(set) = self.set_mut(key) {
            set.members.retain(|member| member.key != key);
            set.led_no_more(key);
        }
        self.sets.retain(|set| set.members.len() > 1);
    }

    /// The view neither leads nor follows until it is linked again.
    pub(crate) fn set_alone(&mut self, key: K) {
        if let Some(set) = self.set_mut(key)
            && let Some(member) = set.member_mut(key)
        {
            member.alone = true;
            member.missing = None;
            set.led_no_more(key);
        }
    }

    /// A person has set how the member `key` stands.
    pub(crate) fn set_by_hand(&mut self, key: K) {
        if let Some(member) = self.member_mut(key) {
            member.hand = true;
        }
    }

    /// How `own` stands to `other` where a person has set the place of either.
    pub(crate) fn by_hand(&self, own: K, other: K) -> Option<Stand> {
        let set = |key| self.member(key).is_some_and(|member| member.hand);
        (self.between(own, other)).filter(|_| set(own) || set(other))
    }

    /// A view that moved alone is linked again as `read` says it stands now to the view it is given:
    /// the last leader, else the first member that is not alone. With every other member
    /// alone it keeps the correspondence it had.
    pub(crate) fn again(&mut self, key: K, read: impl FnOnce(K) -> Option<Stand>) {
        let Some(set) = self.set_mut(key) else {
            return;
        };
        let near = (set.members.iter()).filter(|member| member.key != key && !member.alone);
        let near = (near.clone())
            .find(|member| set.leader == Some(member.key))
            .or(near.clone().next())
            .map(|member| (member.key, member.stand));
        let stand = near.and_then(|(near, sheet)| Some(sheet.then(read(near)?)));
        if let Some(member) = set.member_mut(key) {
            member.alone = false;
            member.stand = stand.unwrap_or(member.stand);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{Follow, Links, Place, Stand, follow};
    use crate::view::Orientation;

    /// A page of 600 by 400 at `scale`, its point `center` in the middle where it moves.
    fn place(orientation: Orientation, scale: f64, center: [f64; 2], moves: [bool; 2]) -> Place {
        let middle = [300.0, 200.0];
        let stood = |axis: usize| if moves[axis] { center } else { middle }[axis];
        Place {
            page: 3,
            scale,
            orientation,
            center: [stood(0), stood(1)],
            middle,
            moves,
        }
    }

    fn went(leader: &Place, stand: &Stand, own: &Place) -> Place {
        match follow(leader, stand, own, 9) {
            Follow::To {
                page,
                orientation,
                scale,
                center,
            } => Place {
                page,
                orientation,
                scale,
                center,
                ..*own
            },
            Follow::NoPage(page) => panic!("no page {page}"),
        }
    }

    fn near(a: [f64; 2], b: [f64; 2]) -> bool {
        a.into_iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-9)
    }

    /// at the linking nothing moves, and where either page fits the two middles stand on each
    /// other; in one document, and in two whose axes swap.
    #[test]
    fn linked_where_they_stand() {
        let upright = Orientation::default();
        let turned = upright.turned(1).mirror();
        let fits = [
            ("neither fits", [true, true], [true, true]),
            ("the own one fits across", [false, true], [true, true]),
            ("the other fits across", [true, true], [false, true]),
            ("both fit across", [false, true], [false, true]),
        ];
        for (which, own_moves, other_moves) in fits {
            for (one_document, looks) in [(true, upright), (false, turned)] {
                let at = format!("{which}, one document: {one_document}");
                let own = place(upright, 1.5, [120.0, 90.0], own_moves);
                let mut other = place(looks, 0.5, [410.0, 260.0], other_moves);
                other.page = 5;
                let stand = Stand::read(&own, &other, one_document);
                let to = went(&other, &stand, &own);
                assert_eq!(
                    (to.page, to.orientation, to.scale),
                    (own.page, own.orientation, own.scale),
                    "{at}"
                );
                // The other's axes along the own page.
                let leads = |axis: usize| other_moves[if one_document { axis } else { 1 - axis }];
                let middle = stand.turn.way(other.middle);
                for axis in 0..2 {
                    if own_moves[axis] || !leads(axis) {
                        let off = (to.center[axis] - own.center[axis]).abs();
                        assert!(off < 1e-9, "{at}, axis {axis}: {off}");
                    }
                    if !(own_moves[axis] && leads(axis)) {
                        let off = (middle[axis] + stand.shift[axis] - own.middle[axis]).abs();
                        assert!(off < 1e-9, "{at}, axis {axis}: the middles {off} apart");
                    }
                }
            }
        }
    }

    /// where a follower goes, and the sets.
    #[test]
    fn followers_and_sets() {
        let upright = Orientation::default();
        let both = [true, true];
        let own = place(upright, 2.0, [120.0, 90.0], both);

        // The leader fits along one axis: the follower keeps its own center there, by a turn along
        // its other axis.
        let leader = place(upright, 1.0, [410.0, 260.0], [false, true]);
        for (turn, kept) in [(upright, 0), (upright.turned(1), 1)] {
            let stand = Stand {
                turn,
                ..Stand::SAME
            };
            let center = went(&leader, &stand, &own).center;
            assert_eq!(center[kept], own.center[kept], "{turn:?}");
            assert_ne!(center[1 - kept], own.center[1 - kept], "{turn:?}");
        }

        // A page past the last, and before the first.
        for page in [7, -3, i64::MAX, i64::MIN] {
            let stand = Stand {
                page,
                ..Stand::SAME
            };
            let want = Follow::NoPage(page.saturating_add(3));
            assert_eq!(follow(&leader, &stand, &own, 9), want);
        }

        // A stand and its inverse come to nothing.
        let other = place(upright.turned(1).mirror(), 0.7, [200.0, 310.0], both);
        let stand = Stand::read(&own, &other, false);
        for none in [stand.then(stand.inverse()), stand.inverse().then(stand)] {
            assert_eq!((none.page, none.turn), (0, upright));
            assert_eq!(none.look, upright);
            assert!(near(none.shift, [0.0, 0.0]) && (none.zoom - 1.0).abs() < 1e-12);
        }

        // Three; the third goes alone, the first leads, the third is linked again where it stands:
        // the first two stand to each other as at the first.
        let third = place(upright, 1.0, [50.0, 60.0], both);
        let mut links = Links::default();
        links.link(1, 2, Stand::read(&own, &other, false));
        links.link(1, 3, Stand::read(&own, &third, false));
        assert_eq!(links.others(1), [2, 3], "the third joins the first's set");
        let first = links.between(2, 1);
        links.lead(3);
        links.set_alone(3);
        assert_eq!(links.leader(1), None, "a leader set alone leads no more");
        assert_eq!(links.led_by(3), []);
        links.lead(1);
        let moved = Place {
            center: [222.0, 111.0],
            ..own
        };
        let led = links.led_by(1);
        assert_eq!(led.iter().map(|led| led.0).collect::<Vec<_>>(), [2]);
        links.again(3, |near| {
            assert_eq!(near, 1, "against the last leader");
            Some(Stand::read(&third, &moved, false))
        });
        assert_eq!(links.between(2, 1), first);
        let (key, stand) = links.led_by(1)[1];
        assert_eq!(key, 3);
        assert!(near(went(&moved, &stand, &third).center, third.center));

        // Leaving: of three two are left, of two none.
        links.leave(1);
        assert_eq!((links.others(2), links.leader(2)), (vec![3], None));
        links.leave(2);
        assert!(!links.linked(3));

        // A page asked for and not there: no longer asked for once the leader goes alone, leaves,
        // or stands to the others in another way; still, when another one goes alone.
        type Act = fn(&mut Links<i32>);
        let acts: [(&str, Act, Option<i64>); 4] = [
            ("the leader alone", |links| links.set_alone(1), None),
            ("the leader leaves", |links| links.leave(1), None),
            (
                "the leader linked anew",
                |links| links.link(1, 2, Stand::SAME),
                None,
            ),
            ("another alone", |links| links.set_alone(3), Some(8)),
        ];
        for (what, act, asked) in acts {
            let mut links = Links::default();
            links.link(1, 2, Stand::SAME);
            links.link(1, 3, Stand::SAME);
            links.lead(1);
            links.set_missing(2, Some(8));
            act(&mut links);
            assert_eq!(links.missing(2), asked, "{what}");
        }

        // Linking by the sets there are: this one's set takes the other, which leaves its own.
        let mut links = Links::default();
        links.link(1, 2, Stand::SAME);
        links.link(3, 1, Stand::SAME);
        assert_eq!(links.others(3), [2, 1], "this one joins the other's set");
        links.link(4, 5, Stand::SAME);
        links.link(3, 4, Stand::SAME);
        assert_eq!(links.others(3), [2, 1, 4]);
        assert!(!links.linked(5), "left by the other: one is no set");
    }
}
