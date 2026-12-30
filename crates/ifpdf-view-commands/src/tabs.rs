//! Documents as tabs: which documents share one window of the
//! system, in which order they stand there and which one is shown. Over any key of a document,
//! with no session and no toolkit.
//!
//! Every document stands in exactly one row; a window with one document is a row of one. A row
//! goes with its last document.

/// The number of a row: one window of the system. Never given again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct RowId(pub(crate) u64);

impl RowId {
    /// The number itself, for the list of the next start.
    pub fn number(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Debug)]
struct Row<K> {
    id: RowId,
    /// In the order of the row; never empty.
    tabs: Vec<K>,
    shown: K,
    /// The tabs shown before, the last of them at the end; without the one shown and without
    /// those nobody has looked at.
    before: Vec<K>,
    /// The tab drawn though another is shown: of two that blink the one behind. What ends
    /// that takes it back before the row changes, so nothing here looks at it.
    drawn: Option<K>,
}

impl<K: Copy + Eq> Row<K> {
    fn place(&self, key: K) -> Option<usize> {
        self.tabs.iter().position(|tab| *tab == key)
    }

    fn show(&mut self, key: K) {
        if self.shown != key {
            self.before.retain(|tab| *tab != key);
            self.before.push(self.shown);
            self.shown = key;
        }
    }

    /// Takes the tab out. The one shown gives its place to the one shown last before, and where
    /// nobody looked at another yet, to its neighbor. `false`: it was the last one.
    fn take(&mut self, key: K) -> bool {
        let Some(at) = self.place(key) else {
            return true;
        };
        self.tabs.remove(at);
        self.before.retain(|tab| *tab != key);
        if self.shown == key {
            let neighbor = self.tabs.get(at).or(self.tabs.last()).copied();
            match self.before.pop().or(neighbor) {
                Some(shown) => self.shown = shown,
                None => return false,
            }
        }
        true
    }

    /// Puts a tab in, hidden: at the place `at`, counted without it, else right of the one shown.
    fn put(&mut self, key: K, at: Option<usize>) {
        let right = || self.place(self.shown).map_or(self.tabs.len(), |at| at + 1);
        let at = at.unwrap_or_else(right).min(self.tabs.len());
        self.tabs.insert(at, key);
    }
}

/// All rows, in the order they were made.
#[derive(Debug)]
pub(crate) struct Rows<K> {
    rows: Vec<Row<K>>,
    next: u64,
}

impl<K> Default for Rows<K> {
    fn default() -> Rows<K> {
        Rows {
            rows: Vec::new(),
            next: 1,
        }
    }
}

impl<K: Copy + Eq> Rows<K> {
    fn row(&self, id: RowId) -> Option<&Row<K>> {
        self.rows.iter().find(|row| row.id == id)
    }

    fn row_mut(&mut self, id: RowId) -> Option<&mut Row<K>> {
        self.rows.iter_mut().find(|row| row.id == id)
    }

    /// A row of one document.
    pub(crate) fn alone(&mut self, key: K) -> RowId {
        let id = RowId(self.next);
        self.next += 1;
        self.rows.push(Row {
            id,
            tabs: vec![key],
            shown: key,
            before: Vec::new(),
            drawn: None,
        });
        id
    }

    /// A new document right of `beside`, hidden. `None`: there is no `beside`.
    pub(crate) fn beside(&mut self, key: K, beside: K) -> Option<RowId> {
        let id = self.of(beside)?;
        let row = self.row_mut(id)?;
        let at = row.place(beside)? + 1;
        row.put(key, Some(at));
        Some(id)
    }

    /// The row a document stands in.
    pub(crate) fn of(&self, key: K) -> Option<RowId> {
        (self.rows.iter())
            .find(|row| row.tabs.contains(&key))
            .map(|row| row.id)
    }

    /// The rows, in the order they were made.
    pub(crate) fn ids(&self) -> impl Iterator<Item = RowId> {
        self.rows.iter().map(|row| row.id)
    }

    /// The documents of a row in its order.
    pub(crate) fn tabs(&self, id: RowId) -> &[K] {
        self.row(id).map_or(&[], |row| &row.tabs)
    }

    /// The document a row shows.
    pub(crate) fn shown(&self, id: RowId) -> Option<K> {
        self.row(id).map(|row| row.shown)
    }

    /// The document a row draws beside the one it shows.
    pub(crate) fn drawn(&self, id: RowId) -> Option<K> {
        self.row(id)?.drawn
    }

    /// Whether a document stands in a row that neither shows nor draws it.
    pub(crate) fn is_hidden(&self, key: K) -> bool {
        let seen = |row: &Row<K>| row.shown == key || row.drawn == Some(key);
        (self.rows.iter()).any(|row| !seen(row) && row.tabs.contains(&key))
    }

    /// Whether a person sees the document: its row shows it.
    pub(crate) fn is_shown(&self, key: K) -> bool {
        self.rows.iter().any(|row| row.shown == key)
    }

    /// Shows a document in its row. `true`: another one was shown there.
    pub(crate) fn show(&mut self, key: K) -> bool {
        let Some(row) = self.of(key).and_then(|id| self.row_mut(id)) else {
            return false;
        };
        let another = row.shown != key;
        row.show(key);
        another
    }

    /// Draws a document behind the one its row shows.
    pub(crate) fn draw(&mut self, key: K) {
        if let Some(row) = self.of(key).and_then(|id| self.row_mut(id))
            && row.shown != key
        {
            row.drawn = Some(key);
        }
    }

    /// The row draws nothing behind the one it shows any more.
    pub(crate) fn undraw(&mut self, id: RowId) {
        if let Some(row) = self.row_mut(id) {
            row.drawn = None;
        }
    }

    /// Shows the document drawn and draws the one shown until now, in one step: neither is hidden
    /// at any moment.
    pub(crate) fn exchange(&mut self, id: RowId) {
        if let Some(row) = self.row_mut(id)
            && let Some(drawn) = row.drawn.replace(row.shown)
        {
            row.show(drawn);
        }
    }

    /// The document after or before this one in its row, from the last to the first. `None`: it
    /// stands alone.
    pub(crate) fn next(&self, key: K, back: bool) -> Option<K> {
        let row = self.row(self.of(key)?)?;
        let many = row.tabs.len();
        let step = if back { many - 1 } else { 1 };
        let next = row.tabs.get((row.place(key)? + step) % many).copied()?;
        (next != key).then_some(next)
    }

    /// The other one of two in the row of `key`, the tab shown, among those `may` allows:
    /// the one shown last before it, else the next after it, from the last to the first.
    pub(crate) fn other(&self, key: K, may: impl Fn(K) -> bool) -> Option<K> {
        let row = self.row(self.of(key)?)?;
        let at = row.place(key)?;
        let after = row.tabs.iter().skip(at + 1).chain(row.tabs.iter().take(at));
        (row.before.iter().rev().chain(after).copied()).find(|tab| *tab != key && may(*tab))
    }

    /// Takes a document out of its row: the one its row shows now, `None` with the last one, whose
    /// row is gone.
    pub(crate) fn close(&mut self, key: K) -> Option<K> {
        let id = self.of(key)?;
        if self.row_mut(id)?.take(key) {
            return self.shown(id);
        }
        self.rows.retain(|row| row.id != id);
        None
    }

    /// The document the row of `key` shows once those that go are taken from it. `None`: it goes
    /// whole.
    pub(crate) fn shown_after(&self, key: K, goes: impl Fn(K) -> bool) -> Option<K> {
        let mut row = self.row(self.of(key)?)?.clone();
        let going: Vec<K> = row.tabs.iter().copied().filter(|tab| goes(*tab)).collect();
        (going.into_iter().all(|tab| row.take(tab))).then_some(row.shown)
    }

    /// Gives a document a row of its own. `None`: it has one.
    pub(crate) fn move_out(&mut self, key: K) -> Option<RowId> {
        if self.tabs(self.of(key)?).len() < 2 {
            return None;
        }
        self.close(key);
        Some(self.alone(key))
    }

    /// Moves a document into the row `to`, its own or another, to the place `at` counted without
    /// it, else right of the one shown. In its own row it stays shown or hidden; in another it
    /// comes hidden. `false`: nothing moved.
    pub(crate) fn move_to(&mut self, key: K, to: RowId, at: Option<usize>) -> bool {
        let Some(from) = self.of(key) else {
            return false;
        };
        if from != to {
            if self.row(to).is_none() {
                return false;
            }
            self.close(key);
            if let Some(row) = self.row_mut(to) {
                row.put(key, at);
            }
            return true;
        }
        let Some(row) = self.row_mut(to) else {
            return false;
        };
        let Some(place) = row.place(key) else {
            return false;
        };
        let at = at.unwrap_or(place).min(row.tabs.len() - 1);
        row.tabs.remove(place);
        row.tabs.insert(at, key);
        at != place
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// One row of these tabs, the first shown.
    fn row_of(tabs: &[char]) -> (Rows<char>, RowId) {
        let mut rows = Rows::default();
        let id = rows.alone(tabs[0]);
        for pair in tabs.windows(2) {
            assert_eq!(rows.beside(pair[1], pair[0]), Some(id));
        }
        (rows, id)
    }

    fn shows(rows: &Rows<char>, id: RowId, tabs: &str, shown: char) {
        let text: String = rows.tabs(id).iter().collect();
        assert_eq!((text.as_str(), rows.shown(id)), (tabs, Some(shown)));
    }

    /// from the last to the first, and the tab shown last before after a closing.
    #[test]
    fn a_closed_tab_gives_its_place_to_the_one_shown_last_before() {
        let (mut rows, id) = row_of(&['a', 'b', 'c', 'd']);
        assert_eq!(rows.next('d', false), Some('a'));
        assert_eq!(rows.next('a', true), Some('d'));
        for tab in ['d', 'b'] {
            assert!(rows.show(tab));
        }
        assert!(!rows.show('b'), "it is shown already");
        // One not shown changes nothing of the one shown.
        assert_eq!(rows.close('c'), Some('b'));
        shows(&rows, id, "abd", 'b');
        // Not the neighbor: `d` was shown before `b`, `a` before `d`.
        assert_eq!(rows.close('b'), Some('d'));
        assert_eq!(rows.close('d'), Some('a'));
        assert_eq!(rows.next('a', false), None, "it stands alone");
        assert_eq!(rows.close('a'), None);
        assert_eq!((rows.of('a'), rows.ids().count()), (None, 0));

        // Nobody looked at another one yet: the neighbor.
        let (mut rows, id) = row_of(&['a', 'b', 'c']);
        assert_eq!(rows.close('a'), Some('b'));
        shows(&rows, id, "bc", 'b');
    }

    /// every way a tab moves. A place is counted without the tab that moves.
    #[test]
    fn a_tab_moves_inside_its_row_and_to_another() {
        let (mut rows, id) = row_of(&['a', 'b', 'c', 'd']);
        assert!(rows.move_to('a', id, Some(2)));
        shows(&rows, id, "bcad", 'a');
        assert!(rows.move_to('d', id, Some(0)));
        shows(&rows, id, "dbca", 'a');
        assert!(!rows.move_to('b', id, Some(1)), "it stands there");
        assert!(rows.move_to('b', id, Some(9)));
        shows(&rows, id, "dcab", 'a');

        rows.show('c');
        let own = rows.move_out('c').expect("a row of its own");
        shows(&rows, own, "c", 'c');
        shows(&rows, id, "dab", 'a');
        assert_eq!(rows.move_out('c'), None, "it has one");

        // Into another row it comes hidden, right of the one shown or at the place given.
        rows.move_to('b', own, None);
        rows.move_to('d', own, Some(0));
        shows(&rows, own, "dcb", 'c');
        // The only tab of a row takes the row along.
        assert!(rows.move_to('a', own, Some(1)));
        shows(&rows, own, "dacb", 'c');
        assert_eq!(rows.ids().collect::<Vec<_>>(), [own]);
        assert!(!rows.move_to('a', id, None), "that row is gone");
    }

    #[test]
    fn a_new_tab_stands_right_of_the_one_it_was_opened_beside() {
        let (mut rows, id) = row_of(&['a', 'b', 'c']);
        assert_eq!(rows.beside('n', 'a'), Some(id));
        shows(&rows, id, "anbc", 'a');
        assert!(rows.is_hidden('n') && !rows.is_hidden('a'));
        assert_eq!(rows.beside('m', 'x'), None);
    }
}
