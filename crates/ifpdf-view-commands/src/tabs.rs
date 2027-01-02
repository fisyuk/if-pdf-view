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

/// The tab Differences of a row and the two files it is about, the earlier in the row the first.
///
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Compared<K> {
    pub tab: K,
    pub first: K,
    pub second: K,
}

impl<K: Copy + Eq> Compared<K> {
    pub(crate) fn files(&self) -> [K; 2] {
        [self.first, self.second]
    }
}

/// The pane a tab came into, of a row of several.
#[derive(Clone, Copy, Debug)]
struct Took<K> {
    tab: K,
    /// Whose pane it was.
    of: K,
    /// How many panes the row had.
    panes: usize,
}

impl<K: Copy + Eq> Took<K> {
    /// Puts the tab before in the place of this one among `panes`. `false`: they are others now.
    fn undo(&self, panes: &mut [K]) -> bool {
        if self.panes < 2 || panes.len() != self.panes || panes.contains(&self.of) {
            return false;
        }
        let pane = panes.iter_mut().find(|pane| **pane == self.tab);
        pane.map(|pane| *pane = self.of).is_some()
    }
}

#[derive(Clone, Debug)]
struct Row<K> {
    id: RowId,
    /// In the order of the row; never empty.
    tabs: Vec<K>,
    shown: K,
    /// The tabs a person sees side by side, one to three in the order of the panes; the
    /// one shown, which is the active one, is among them.
    panes: Vec<K>,
    /// The tabs shown before, the last of them at the end; without the one shown and without
    /// those nobody has looked at.
    before: Vec<K>,
    /// The tab drawn though another is shown: of two that blink the one behind. What ends
    /// that takes it back before the row changes, so nothing here looks at it.
    drawn: Option<K>,
    /// The tab Differences, always the last of the row: no file, so never the other one of a file.
    differences: Option<Compared<K>>,
    /// Whose panes its tabs took, one entry for each tab at most.
    took: Vec<Took<K>>,
}

impl<K: Copy + Eq> Row<K> {
    fn place(&self, key: K) -> Option<usize> {
        self.tabs.iter().position(|tab| *tab == key)
    }

    /// Shows a tab: one in a pane becomes the active one where it stands, another takes the pane of
    /// the one shown (P.2).
    fn show(&mut self, key: K) {
        if self.shown != key {
            if !self.panes.contains(&key)
                && let Some(pane) = self.panes.iter_mut().find(|tab| **tab == self.shown)
            {
                *pane = key;
                self.took.retain(|took| took.tab != key);
                self.took.push(Took {
                    tab: key,
                    of: self.shown,
                    panes: self.panes.len(),
                });
            }
            self.before.retain(|tab| *tab != key);
            self.before.push(self.shown);
            self.shown = key;
        }
    }

    /// The other tabs in panes, as they follow `key` as the active one: the one active where it is
    /// another, those active last, those right of it, those left of it.
    fn panes_after(&self, key: K) -> Vec<K> {
        let at = self.panes.iter().position(|tab| *tab == key);
        let (left, right) = self.panes.split_at(at.unwrap_or(self.panes.len()));
        let last = std::iter::once(&self.shown).chain(self.before.iter().rev());
        let mut after: Vec<K> = Vec::new();
        for tab in last.chain(right).chain(left.iter().rev()) {
            if *tab != key && self.panes.contains(tab) && !after.contains(tab) {
                after.push(*tab);
            }
        }
        after
    }

    /// Takes the pane of a tab away, one of several; the active one gives its place to the one of
    /// the others active last. `false`: it stands in none, or in the only one.
    fn drop_pane(&mut self, key: K) -> bool {
        if self.panes.len() < 2 || !self.panes.contains(&key) {
            return false;
        }
        let next = self.panes_after(key).first().copied();
        self.panes.retain(|tab| *tab != key);
        if self.shown == key
            && let Some(next) = next
        {
            self.show(next);
        }
        true
    }

    /// Gives the pane of a tab whose file did not open back to the tab it was taken from, which is the
    /// active one where that one was. What was done to the panes since wins: with another number of
    /// them, or with either tab where it was not left, nothing changes. `kept`: the panes the row gets
    /// back once two of its files blink no more, which count in place of those of a beat. The tab given
    /// back.
    fn untake(&mut self, key: K, kept: Option<&mut Vec<K>>) -> Option<K> {
        let at = self.took.iter().position(|took| took.tab == key)?;
        let gone = self.took.remove(at);
        let of = gone.of;
        // Another that took the pane from this one has it from the tab before.
        for took in &mut self.took {
            if took.of == key {
                took.of = of;
            }
        }
        self.place(of)?;
        if let Some(kept) = kept {
            if !gone.undo(kept) {
                return None;
            }
            // Of the two that blink one alone has a pane.
            if self.drawn != Some(of) {
                gone.undo(&mut self.panes);
            }
            return Some(of);
        }
        if !gone.undo(&mut self.panes) {
            return None;
        }
        if self.shown == key {
            self.before.retain(|tab| *tab != of);
            self.shown = of;
        }
        Some(of)
    }

    /// The tab Differences goes with either of its files, and first: the row turns to a file.
    fn end_differences(&mut self, of: K) {
        if let Some(of) = self.differences.take_if(|now| now.files().contains(&of)) {
            self.take(of.tab);
        }
    }

    /// Of the two files of the tab Differences the one shown last; the first where neither was.
    fn last_file(&self, of: &Compared<K>) -> K {
        let last = std::iter::once(&self.shown).chain(self.before.iter().rev());
        let mut last = last.filter(|tab| of.files().contains(tab));
        last.next().copied().unwrap_or(of.first)
    }

    /// The last place a file may have, of `many` tabs beside it.
    fn last_place(&self, many: usize) -> usize {
        many - usize::from(self.differences.is_some())
    }

    /// Takes the tab out, and its pane where there are several. The only pane goes to the tab shown
    /// last before, and where nobody looked at another yet, to its neighbor. `false`: it was the last
    /// one.
    fn take(&mut self, key: K) -> bool {
        self.end_differences(key);
        self.differences.take_if(|of| of.tab == key);
        self.drop_pane(key);
        let Some(at) = self.place(key) else {
            return true;
        };
        self.tabs.remove(at);
        self.before.retain(|tab| *tab != key);
        self.took.retain(|took| took.tab != key);
        if self.shown == key {
            let neighbor = self.tabs.get(at).or(self.tabs.last()).copied();
            match self.before.pop().or(neighbor) {
                Some(shown) => {
                    self.shown = shown;
                    self.panes = vec![shown];
                }
                None => return false,
            }
        }
        true
    }

    /// Puts a tab in, hidden: at the place `at`, counted without it, else right of the one shown.
    fn put(&mut self, key: K, at: Option<usize>) {
        let right = || self.place(self.shown).map_or(self.tabs.len(), |at| at + 1);
        let at = at.unwrap_or_else(right);
        self.tabs
            .insert(at.min(self.last_place(self.tabs.len())), key);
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
            panes: vec![key],
            before: Vec::new(),
            drawn: None,
            differences: None,
            took: Vec::new(),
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

    /// The documents a row has in its panes, in their order.
    pub(crate) fn panes(&self, id: RowId) -> &[K] {
        self.row(id).map_or(&[], |row| &row.panes)
    }

    /// The other documents in the panes of the row of `key`, the one nearest to be the active one
    /// first (P.2, P.4).
    pub(crate) fn panes_after(&self, key: K) -> Vec<K> {
        let row = self.of(key).and_then(|id| self.row(id));
        row.map_or_else(Vec::new, |row| row.panes_after(key))
    }

    /// The tab Differences of a row.
    pub(crate) fn differences(&self, id: RowId) -> Option<Compared<K>> {
        self.row(id)?.differences
    }

    /// What `tab` compares; `None`: it is a file's.
    pub(crate) fn compared(&self, tab: K) -> Option<Compared<K>> {
        let mut all = self.rows.iter().filter_map(|row| row.differences);
        all.find(|of| of.tab == tab)
    }

    /// Whether `key` is a tab Differences.
    pub(crate) fn is_differences(&self, key: K) -> bool {
        self.compared(key).is_some()
    }

    /// The tab Differences of the row of `one` and `other`, two files of it, is about these from now
    /// on: the one there is, else `tab`, which comes hidden.
    pub(crate) fn compare(&mut self, one: K, other: K, tab: K) -> Option<Compared<K>> {
        let row = self.of(one).and_then(|id| self.row_mut(id))?;
        let (at, to) = (row.place(one)?, row.place(other)?);
        let (first, second) = if at < to { (one, other) } else { (other, one) };
        let tab = match row.differences {
            Some(of) => of.tab,
            None => {
                row.tabs.push(tab);
                tab
            }
        };
        row.differences = Some(Compared { tab, first, second });
        row.differences
    }

    /// The file the tab Differences `tab` stands for: that one of its two in a pane,
    /// where both or neither are the one shown last.
    pub(crate) fn file_of(&self, tab: K) -> Option<K> {
        let of = self.compared(tab)?;
        let row = self.row(self.of(tab)?)?;
        Some(match of.files().map(|file| row.panes.contains(&file)) {
            [true, false] => of.first,
            [false, true] => of.second,
            _ => row.last_file(&of),
        })
    }

    /// The file that takes the pane of the tab Differences `tab` as it goes: of its two the one in no
    /// pane, of two such the one shown last.
    pub(crate) fn file_hidden(&self, tab: K) -> Option<K> {
        let of = self.compared(tab)?;
        let row = self.row(self.of(tab)?)?;
        match of.files().map(|file| row.panes.contains(&file)) {
            [true, true] => None,
            [true, false] => Some(of.second),
            [false, true] => Some(of.first),
            [false, false] => Some(row.last_file(&of)),
        }
    }

    /// Puts `to`, a tab of the row in no pane, in the pane of `key`; the active one stays so by its
    /// pane.
    pub(crate) fn pane_to(&mut self, key: K, to: K) {
        let Some(row) = self.of(key).and_then(|id| self.row_mut(id)) else {
            return;
        };
        if row.shown == key {
            row.show(to);
        } else if let Some(pane) = row.panes.iter_mut().find(|tab| **tab == key) {
            *pane = to;
        }
    }

    /// Whether a document stands in a row that has it in no pane and does not draw it.
    pub(crate) fn is_hidden(&self, key: K) -> bool {
        let seen = |row: &Row<K>| row.panes.contains(&key) || row.drawn == Some(key);
        (self.rows.iter()).any(|row| !seen(row) && row.tabs.contains(&key))
    }

    /// Whether a person sees the document: it stands in a pane.
    pub(crate) fn is_seen(&self, key: K) -> bool {
        self.rows.iter().any(|row| row.panes.contains(&key))
    }

    /// Whether the document is the active one of its row.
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
            && !row.panes.contains(&key)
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

    /// Gives a row `count` panes in the order of its tabs (P.3). For more the tabs in no pane come,
    /// those `linked` with the active one first, of these the one shown last; for fewer the active
    /// one stays and those active last.
    pub(crate) fn set_panes(&mut self, id: RowId, count: usize, linked: impl Fn(K) -> bool) {
        let Some(shown) = self.shown(id) else {
            return;
        };
        let differences = self.differences(id);
        // Two panes asked for on the tab Differences are its two files.
        if let Some(of) = differences.filter(|of| of.tab == shown && count == 2)
            && let Some(row) = self.row_mut(id)
        {
            let last = row.last_file(&of);
            row.panes = vec![shown];
            row.show(last);
            row.panes = of.files().to_vec();
            return;
        }
        while self.panes(id).len() < count {
            let free = |tab| !self.panes(id).contains(&tab);
            // Files come first.
            let come = (self.other(shown, |tab| free(tab) && linked(tab)))
                .or_else(|| self.other(shown, free))
                .or(differences.map(|of| of.tab).filter(|tab| free(*tab)));
            let Some((come, row)) = come.zip(self.row_mut(id)) else {
                break;
            };
            row.panes.push(come);
        }
        if let Some(row) = self.row_mut(id) {
            let mut stay = row.panes_after(shown);
            stay.truncate(count.saturating_sub(1));
            let panes = row.tabs.iter().copied();
            row.panes = panes
                .filter(|tab| *tab == shown || stay.contains(tab))
                .collect();
        }
    }

    /// Takes the pane of a document away, whose tab stays. `false`: it stands in none, or in the only
    /// one of its row.
    pub(crate) fn close_pane(&mut self, key: K) -> bool {
        let row = self.of(key).and_then(|id| self.row_mut(id));
        row.is_some_and(|row| row.drop_pane(key))
    }

    /// Gives a row the panes it had, in their order, without the documents that left it since. The
    /// one shown stays the active one: where it had no pane, it takes that of the one it stands for.
    pub(crate) fn give_back(&mut self, id: RowId, mut panes: Vec<K>) {
        let Some(row) = self.row_mut(id) else {
            return;
        };
        panes.retain(|tab| row.tabs.contains(tab));
        if !panes.contains(&row.shown) {
            let gone = panes.iter_mut().find(|tab| !row.panes.contains(tab));
            let Some(pane) = gone else {
                return;
            };
            *pane = row.shown;
        }
        row.panes = panes;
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
    /// the one shown last before it, else the next after it, from the last to the first. Never the
    /// tab Differences, which is no file.
    pub(crate) fn other(&self, key: K, may: impl Fn(K) -> bool) -> Option<K> {
        let row = self.row(self.of(key)?)?;
        let at = row.place(key)?;
        let after = row.tabs.iter().skip(at + 1).chain(row.tabs.iter().take(at));
        let file = |tab: &K| row.differences.is_none_or(|of| of.tab != *tab);
        (row.before.iter().rev().chain(after).copied())
            .find(|tab| *tab != key && file(tab) && may(*tab))
    }

    /// The pane a tab took goes back to the tab it was taken from, before the tab closes, its file not
    /// opened: [`Row::untake`].
    pub(crate) fn untake(&mut self, key: K, kept: Option<&mut Vec<K>>) -> Option<K> {
        let row = self.of(key).and_then(|id| self.row_mut(id))?;
        row.untake(key, kept)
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

    /// The document the row of `key` shows once those that go are taken from it, the `unopened` of
    /// them by [`Rows::untake`] first. `None`: it goes whole.
    pub(crate) fn shown_after(
        &self,
        key: K,
        goes: impl Fn(K) -> bool,
        unopened: impl Fn(K) -> bool,
    ) -> Option<K> {
        let mut row = self.row(self.of(key)?)?.clone();
        let going: Vec<K> = row.tabs.iter().copied().filter(|tab| goes(*tab)).collect();
        let mut take = |tab| {
            if unopened(tab) {
                row.untake(tab, None);
            }
            row.take(tab)
        };
        (going.into_iter().all(&mut take)).then_some(row.shown)
    }

    /// Gives a document a row of its own. `None`: it has one, or is the tab Differences.
    pub(crate) fn move_out(&mut self, key: K) -> Option<RowId> {
        if self.is_differences(key) || self.tabs(self.of(key)?).len() < 2 {
            return None;
        }
        self.close(key);
        Some(self.alone(key))
    }

    /// Moves a document into the row `to`, its own or another, to the place `at` counted without
    /// it, else right of the one shown. In its own row it stays shown or hidden; in another it
    /// comes hidden. `false`: nothing moved.
    pub(crate) fn move_to(&mut self, key: K, to: RowId, at: Option<usize>) -> bool {
        let Some(from) = self.of(key).filter(|_| !self.is_differences(key)) else {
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
        let at = at.unwrap_or(place).min(row.last_place(row.tabs.len() - 1));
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

    /// the panes of a row of A, B, C, D, and the active one in capitals after each step.
    #[test]
    fn the_panes_of_a_row() {
        let (mut rows, id) = row_of(&['a', 'b', 'c', 'd']);
        let panes = |rows: &Rows<char>, id| -> String {
            let shown = rows.shown(id).expect("a row");
            let panes = rows.panes(id).iter();
            let text = panes.map(|tab| match *tab == shown {
                true => tab.to_ascii_uppercase(),
                false => *tab,
            });
            text.collect()
        };
        rows.show('b');
        rows.show('a');
        // The tab linked with the active one comes first, then the one shown last.
        rows.set_panes(id, 2, |tab| tab == 'c');
        assert_eq!(panes(&rows, id), "Ac");
        rows.set_panes(id, 3, |tab| tab == 'c');
        assert_eq!(panes(&rows, id), "Abc");
        assert_eq!((rows.is_seen('c'), rows.is_hidden('d')), (true, true));
        // One in a pane becomes the active one there; fewer: it stays with the one active last.
        rows.show('c');
        assert_eq!(panes(&rows, id), "abC");
        rows.set_panes(id, 2, |_| false);
        assert_eq!(panes(&rows, id), "aC");
        // Another one takes the place of the active one.
        rows.show('d');
        assert_eq!(panes(&rows, id), "aD");
        // The other pane is shown, and no hidden tab comes, though it was shown last before.
        rows.show('c');
        assert_eq!(rows.close('c'), Some('a'));
        assert_eq!(panes(&rows, id), "A");
        // One pane: the tab shown last before comes again.
        rows.close('a');
        assert_eq!(panes(&rows, id), "D");

        let (mut rows, id) = row_of(&['a', 'b', 'c', 'd']);
        rows.set_panes(id, 3, |_| false);
        assert_eq!(panes(&rows, id), "Abc", "none linked");
        let had = rows.panes(id).to_vec();
        let own = rows.move_out('b').expect("a row of its own");
        assert_eq!([panes(&rows, id), panes(&rows, own)], ["Ac", "B"]);
        // Of the panes had, the closed one is left out; one shown for another has its place.
        rows.give_back(id, had);
        assert_eq!(panes(&rows, id), "Ac");
        rows.show('c');
        rows.show('d');
        rows.give_back(id, vec!['a', 'c']);
        assert_eq!(panes(&rows, id), "aD");
        assert!(rows.close_pane('d') && !rows.close_pane('a'));
        assert_eq!(panes(&rows, id), "A");
        assert_eq!(rows.tabs(id), ['a', 'c', 'd']);
    }

    /// the tab Differences `d` of a and b in the row a, b, c.
    #[test]
    fn the_tab_differences_in_its_row() {
        let made = || {
            let (mut rows, id) = row_of(&['a', 'b', 'c']);
            rows.show('b');
            rows.show('a');
            let of = rows.compare('a', 'b', 'd').expect("two files of a row");
            assert_eq!((of.tab, of.files()), ('d', ['a', 'b']));
            rows.show('d');
            (rows, id)
        };
        // The last of the row, whatever comes or moves to the end; itself it does not move.
        let (mut rows, id) = made();
        rows.beside('n', 'd');
        shows(&rows, id, "abcnd", 'd');
        assert!(rows.move_to('a', id, Some(usize::MAX)));
        let other = rows.alone('o');
        assert!(rows.move_to('o', id, Some(usize::MAX)) && rows.tabs(other).is_empty());
        shows(&rows, id, "bcnaod", 'd');
        assert!(!rows.move_to('d', id, Some(0)) && rows.move_out('d').is_none());

        // The other file is a file, though the tab was shown last.
        let (mut rows, _) = made();
        rows.show('a');
        assert_eq!(rows.other('a', |_| true), Some('b'));

        // It goes with a file, closed or moved out, and the row shows the file shown last.
        for out in [false, true] {
            let (mut rows, id) = made();
            assert_eq!(
                rows.shown_after('a', |tab| tab == 'b', |_| false),
                Some('a')
            );
            if out {
                rows.move_out('b').expect("a row of its own");
            } else {
                rows.close('b');
            }
            shows(&rows, id, "ac", 'a');
            assert_eq!((rows.of('d'), rows.differences(id)), (None, None));
        }
        let (mut rows, _) = made();
        assert_eq!(rows.close('d'), Some('a'), "closed itself");
        assert!(!rows.is_differences('d'));

        // Made again from c, with a shown before: the same tab.
        rows = made().0;
        rows.show('a');
        rows.show('c');
        let of = rows.compare('c', 'a', 'x').expect("two files of a row");
        assert_eq!((of.tab, of.files()), ('d', ['a', 'c']));
        assert_eq!(rows.of('x'), None);

        // Three panes of two files and the tab; two asked for on it are the files.
        let (mut rows, id) = row_of(&['a', 'b']);
        rows.compare('a', 'b', 'd');
        rows.show('b');
        rows.set_panes(id, 3, |_| true);
        assert_eq!(rows.panes(id), ['a', 'b', 'd']);
        rows.show('d');
        rows.set_panes(id, 2, |_| true);
        assert_eq!(
            (rows.panes(id), rows.shown(id)),
            (&['a', 'b'][..], Some('b'))
        );
        shows(&rows, id, "abd", 'b');
    }
}
