//! What the extensions of modules and those from outside lack now:
//! one provider a program says which of them cannot be used and why, and what the program has
//! not at all; of View's own built-in ones it is asked about those alone that the program named
//! itself. View treats such an extension as switched off and shows the provider's own
//! words in its row of Settings, Extensions, the one place that has a trace of it.

use std::collections::{BTreeSet, HashMap};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use crate::guest::{Hosted, Origin};
use crate::{Error, Invocation, Session, Text};

/// Who owns the core's commands, as View's own extension is named.
const VIEW: &str = "view";

/// Says which of a module's extensions, and of those from outside, cannot be used now
/// ([`crate::Registrar::availability`]). Asked on the session's thread, so its answers are ready:
/// no reading of a file or a network in them. What they are taken from is read before them, in
/// [`Availability::begins`].
pub trait Availability: Send + Sync {
    /// Called once, on the session's thread, before the first question of any other kind but
    /// [`Availability::built_in`], which is taken as the provider registers. `settings_folder` is
    /// [`Session::settings_folder`]. Files may be read here, and only here: the start waits for it.
    fn begins(&self, _settings_folder: Option<&Path>) {}

    /// Why the extension cannot be used now; `None`: it can, and it is the answer to an id the
    /// provider does not know: an outside extension is asked about too. Of an id of
    /// [`crate::BUILT_IN`], whoever's guest stands there, it is asked only where
    /// [`Availability::built_in`] names it: no provider takes a part of View away but what the
    /// program named itself. What cannot be used at the start is not in the first frame.
    fn unavailable(&self, id: &str) -> Option<Unavailable>;

    /// The ids of [`crate::BUILT_IN`] that [`Availability::unavailable`] is asked about too,
    /// whoever holds each: View's own or a module's guest in its place. Taken once, as the provider
    /// registers; an id no built-in extension has is refused there (`command.settings`).
    fn built_in(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// What the program lacks now, each a row: an extension, or what one of its own holds back.
    fn absent(&self) -> Vec<AbsentRow>;

    /// The commands left out for a time, by id: to View each is one nobody registered.
    /// Taken of any extension but View's own; a tool has its
    /// gate ([`crate::Registrar::gate`]).
    fn withheld(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// What the program holds back and leaves gray at its place, asked again by `revision`: it
    /// stands in the menu, the toolbar and the palette, runs nothing, and no text there says why.
    /// Taken of a module's extensions and those from outside, and of the built-in ones that
    /// [`Availability::built_in`] names.
    fn gray(&self) -> Vec<Gray> {
        Vec::new()
    }

    /// The formats left out for a time, by id ([`ifpdf_view_extension::FormatDecl::id`]): a file of
    /// such a format's extension or leading bytes is one View does not know. Taken of any extension
    /// but View's own.
    fn withheld_formats(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// The extensions whose pages of the help give way to View's now, for what both cover: beside
    /// those switched off or unavailable, which need no naming.
    fn pages_of_view(&self) -> Vec<&'static str> {
        Vec::new()
    }

    /// Another number each time an answer above changed: View looks at it at each poll of the
    /// session and asks again only then. Where the answers come from the state of an attendant
    /// ([`crate::Attendant`]), it is another before the turn that changed them answers `changed`.
    fn revision(&self) -> u64;
}

/// What of one extension stands gray ([`Availability::gray`]).
#[derive(Clone, Debug, PartialEq)]
pub struct Gray {
    pub extension: &'static str,
    /// Its commands, tools and quality control tools, by id; `None`: all it has. The tool that the
    /// section of a gray quality control tool holds is gray with it.
    pub ids: Option<Vec<&'static str>>,
    /// Told under the extension's row of Settings, Extensions. `None`: nothing is told there.
    /// The command of a button in it must not be gray itself: the button would be dimmed.
    pub why: Option<Unavailable>,
}

/// Why something cannot be used, in the provider's words, and what the user may do about it.
#[derive(Clone, Debug, PartialEq)]
pub struct Unavailable {
    pub reason: Text,
    pub action: Option<Action>,
    /// A second way out, beside the first; without `action` it stands where the first would.
    pub more: Option<Action>,
}

/// A button: its label and the registered command it runs.
#[derive(Clone, Debug, PartialEq)]
pub struct Action {
    pub label: Text,
    pub run: Invocation,
}

/// A row of the Extensions tab for what the program does not have.
#[derive(Clone, Debug, PartialEq)]
pub struct AbsentRow {
    pub id: String,
    pub name: Text,
    pub author: String,
    pub why: Unavailable,
}

/// What a program offers now, for the help ([`Session::offer`]). The default: everything.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Offer {
    /// The commands and tools that stand in no list.
    away: BTreeSet<&'static str>,
    /// The extensions whose pages give way to View's.
    behind: BTreeSet<&'static str>,
}

impl Offer {
    /// The command or tool stands in All Commands and Keyboard Shortcuts.
    pub fn lists(&self, id: &str) -> bool {
        !self.away.contains(id)
    }

    /// The extension's pages stand before View's for what both cover.
    pub fn pages(&self, extension: &str) -> bool {
        !self.behind.contains(extension)
    }
}

/// Who answers, with the built-in extensions the program named, as it registered.
#[derive(Clone)]
pub(crate) struct Provider {
    by: Arc<dyn Availability>,
    built_in: Vec<&'static str>,
    /// [`Availability::begins`] was called. One mark for every clone of the registration: by it a
    /// provider given to a session again ([`crate::Registrar::give_points`]) is known.
    begun: Arc<AtomicBool>,
}

impl Provider {
    /// Refuses a name no built-in extension has: misspelled, it would leave a tool open in silence.
    pub(crate) fn new(by: Arc<dyn Availability>) -> Result<Provider, Error> {
        let built_in = by.built_in();
        crate::builtin::known(&built_in, "to ask the availability of")?;
        Ok(Provider {
            by,
            built_in,
            begun: Arc::default(),
        })
    }

    /// Lets the provider read what it answers by, the first time alone.
    fn begin(&self, settings_folder: Option<&Path>) {
        if !self.begun.swap(true, Ordering::Relaxed) {
            self.by.begins(settings_folder);
        }
    }

    /// The extensions it is asked about: a module's and those from outside, but of the ids of
    /// View's own those alone that the program named, whoever holds them.
    fn asked_of(&self, guests: &[Arc<Hosted>]) -> impl Iterator<Item = &'static str> {
        let own = |id: &str| crate::BUILT_IN.iter().any(|own| own.id == id);
        (guests.iter())
            .map(|guest| guest.id())
            .filter(move |id| !own(id) || self.built_in.contains(id))
    }

    fn answers(&self, guests: &[Arc<Hosted>]) -> Answers {
        let by = &self.by;
        Answers {
            unavailable: (self.asked_of(guests))
                .map(|id| (id, by.unavailable(id)))
                .collect(),
            absent: by.absent(),
            withheld: by.withheld(),
            withheld_formats: by.withheld_formats(),
            gray: by.gray(),
            pages_of_view: by.pages_of_view(),
        }
    }
}

/// The provider and its answers as of `revision`.
#[derive(Clone, Default)]
pub(crate) struct Lacking {
    by: Option<Provider>,
    revision: u64,
    unavailable: HashMap<&'static str, Unavailable>,
    pub(crate) absent: Vec<AbsentRow>,
    left_out: LeftOut,
    grays: Grays,
}

/// What a provider holds back gray, its names looked at where they are taken.
#[derive(Clone, Default)]
struct Grays {
    ids: BTreeSet<&'static str>,
    /// The groups with a reason, in the order given, of the names taken alone.
    told: Vec<Gray>,
}

/// What a provider leaves out for a time, its names looked at where they are taken.
#[derive(Clone, Default)]
struct LeftOut {
    withheld: BTreeSet<&'static str>,
    withheld_formats: BTreeSet<&'static str>,
    pages_of_view: BTreeSet<&'static str>,
}

/// The answers of a provider at one revision, as it gave them.
struct Answers {
    unavailable: Vec<(&'static str, Option<Unavailable>)>,
    absent: Vec<AbsentRow>,
    withheld: Vec<&'static str>,
    withheld_formats: Vec<&'static str>,
    gray: Vec<Gray>,
    pages_of_view: Vec<&'static str>,
}

impl Session {
    /// Why the extension `id` cannot be used now; `None`: it can.
    pub(crate) fn unavailable(&self, id: &str) -> Option<&Unavailable> {
        self.listing.lacking.unavailable.get(id)
    }

    /// Takes the provider and its answers at the start, before anything runs.
    pub(crate) fn set_availability(&mut self, by: Option<Provider>) {
        let Some(by) = by else {
            self.listing.lacking = Lacking::default();
            return;
        };
        by.begin(self.settings_folder());
        // Read before the answers: one that changes between is asked again at the next poll.
        let revision = by.by.revision();
        let answers = by.answers(&self.listing.guests);
        let left_out = self.left_out_of(&answers);
        let grays = self.grays_of(answers.gray, &by.built_in);
        self.listing.lacking = Lacking {
            by: Some(by),
            revision,
            unavailable: (answers.unavailable.into_iter())
                .filter_map(|(id, why)| Some((id, why?)))
                .collect(),
            absent: answers.absent,
            left_out,
            grays,
        };
    }

    /// What the answers hold back gray, but for what is passed by with a warning: an extension that
    /// is View's own, a built-in one not `named` by the program, one nobody registered, and an id
    /// that is not of the extension named.
    fn grays_of(&self, groups: Vec<Gray>, named: &[&'static str]) -> Grays {
        const PASSED: &str = "the availability names what it cannot leave gray";
        let mut grays = Grays::default();
        for mut group in groups {
            let of = group.extension;
            let built_in = crate::BUILT_IN.iter().any(|own| own.id == of);
            if of == VIEW || built_in && !named.contains(&of) || !self.registered.contains(&of) {
                tracing::warn!(point = "gray", name = of, "{PASSED}");
                continue;
            }
            match &mut group.ids {
                Some(ids) => {
                    ids.retain(|id| {
                        let known = self.owner(id) == Some(of);
                        if !known {
                            tracing::warn!(point = "gray", name = *id, "{PASSED}");
                        }
                        known
                    });
                    if ids.is_empty() {
                        continue;
                    }
                    grays.ids.extend(ids.iter().copied());
                }
                None => grays.ids.extend(self.ids_of(of)),
            }
            if group.why.is_some() {
                match self.switchable(of) {
                    true => grays.told.push(group),
                    // It has no row in the tab Extensions to tell it under.
                    false => tracing::warn!(point = "gray.why", name = of, "{PASSED}"),
                }
            }
        }
        let held: Vec<_> = (self.checks_known())
            .filter(|check| grays.ids.contains(check.spec().id))
            .filter_map(|check| check.tool())
            .collect();
        grays.ids.extend(held);
        for why in grays.told.iter().filter_map(|group| group.why.as_ref()) {
            for action in why.action.iter().chain(&why.more) {
                if grays.ids.contains(&*action.run.id) {
                    tracing::warn!(point = "gray.why", name = %action.run.id, "{PASSED}");
                }
            }
        }
        grays
    }

    /// The ids of the commands, tools and quality control tools of `extension`.
    pub(crate) fn ids_of(&self, extension: &str) -> BTreeSet<&'static str> {
        (self.owners.iter())
            .filter(|(_, owner)| **owner == extension)
            .map(|(id, _)| *id)
            .collect()
    }

    /// The program holds the command, tool or quality control tool `id` back and leaves it gray
    /// ([`Availability::gray`]), whatever else takes it from sight: what is offered of these is
    /// [`Session::offers`].
    pub fn gray(&self, id: &str) -> bool {
        self.listing.lacking.grays.ids.contains(id)
    }

    /// The groups told under the row of `extension` in Settings, Extensions.
    pub(crate) fn grays_told(&self, extension: &str) -> impl Iterator<Item = &Gray> {
        (self.listing.lacking.grays.told.iter()).filter(move |group| group.extension == extension)
    }

    /// The refusal of a gray command by its id, which names no reason.
    pub(crate) fn gray_command(&self, id: &str) -> Result<(), Error> {
        match self.gray(id) {
            true => Err(Error::new("command.unavailable").arg("id", id)),
            false => Ok(()),
        }
    }

    /// The refusal of a gray tool or quality control tool: the one of a tool closed by its gate.
    pub(crate) fn gray_tool(&self, id: &str) -> Result<(), Error> {
        match self.gray(id) {
            true => Err(Error::new("tool.unavailable").arg("id", id)),
            false => Ok(()),
        }
    }

    /// What the answers leave out, but for the names passed by with a warning: a command or a
    /// format that is View's own, or of nobody, and an extension nobody registered. Whose a command
    /// is goes by its owner, for a module's plain [`crate::Extension`] has no guest.
    fn left_out_of(&self, answers: &Answers) -> LeftOut {
        let taken = |point: &str, names: &[&'static str], known: &dyn Fn(&str) -> bool| {
            let names: BTreeSet<&'static str> = names.iter().copied().collect();
            let (known, passed): (BTreeSet<_>, BTreeSet<_>) =
                names.into_iter().partition(|name| known(name));
            for name in passed {
                tracing::warn!(
                    point,
                    name,
                    "the availability names what it cannot leave out"
                );
            }
            known
        };
        LeftOut {
            withheld: taken("withheld", &answers.withheld, &|id| self.withholdable(id)),
            withheld_formats: taken("withheld_formats", &answers.withheld_formats, &|id| {
                self.format_withholdable(id)
            }),
            pages_of_view: taken("pages_of_view", &answers.pages_of_view, &|id| {
                self.registered.contains(&id)
            }),
        }
    }

    /// Whether `id` is a command a program may leave out: one of an extension, not of View's own,
    /// which are the core and the guests of [`Origin::BuiltIn`].
    fn withholdable(&self, id: &str) -> bool {
        self.commands.contains(id) && self.of_another(id)
    }

    /// Whether `id`, of a command, a tool or a panel, is of an extension not of View's own.
    pub(crate) fn of_another(&self, id: &str) -> bool {
        self.owner(id).is_some_and(|owner| !self.owns(owner))
    }

    /// Whether the extension `owner` is View's own: the core, or a guest of [`Origin::BuiltIn`].
    pub(crate) fn owns(&self, owner: &str) -> bool {
        owner == VIEW || (self.guest(owner)).is_some_and(|guest| guest.origin() == Origin::BuiltIn)
    }

    /// Whether `id` is a format a program may leave out: a registered one, but not of View's own,
    /// which are the guests of [`Origin::BuiltIn`].
    fn format_withholdable(&self, id: &str) -> bool {
        (self.formats.iter())
            .find(|format| format.decl().id == id)
            .and_then(|format| self.guest(format.extension()))
            .is_some_and(|guest| guest.origin() != Origin::BuiltIn)
    }

    /// The program leaves the format `id` out now ([`Availability::withheld_formats`]).
    pub(crate) fn withheld_format(&self, id: &str) -> bool {
        self.listing.lacking.left_out.withheld_formats.contains(id)
    }

    /// The program leaves the command `id` out: now ([`Availability::withheld`]), or for want
    /// of what it opens ([`Session::set_site`], [`Session::set_licenses`]).
    pub(crate) fn withheld(&self, id: &str) -> bool {
        self.listing.lacking.left_out.withheld.contains(id) || self.without.contains(id)
    }

    /// Whether the program has a site of its own, told at its start; without one, `help.site` is
    /// a command the program leaves out. A session offers it until told otherwise.
    pub fn set_site(&mut self, present: bool) {
        self.set_offered(crate::HELP_SITE, present);
    }

    /// The same of the list of licenses and `help.licenses`.
    pub fn set_licenses(&mut self, present: bool) {
        self.set_offered(crate::HELP_LICENSES, present);
    }

    /// Whether the program has what the command `id` opens.
    fn set_offered(&mut self, id: crate::CommandId, present: bool) {
        match present {
            true => self.without.remove(id.as_str()),
            false => self.without.insert(id.as_str()),
        };
    }

    /// What the help is to know of what the program offers now: what [`Availability`] leaves out,
    /// the extensions that are away and the commands this system cannot carry out.
    pub fn offer(&self) -> Offer {
        let left_out = &self.listing.lacking.left_out;
        let mut away = left_out.withheld.clone();
        away.extend(
            (self.owners.iter())
                .filter(|(id, owner)| self.unavailable(owner).is_some() && !self.offers(id))
                .map(|(id, _)| *id),
        );
        away.extend(&self.without);
        away.extend(self.not_here().iter().map(|id| id.as_str()));
        // An extension that is away but for what of it stands gray has its pages for that.
        let gray: BTreeSet<_> = (self.listing.lacking.grays.ids.iter())
            .filter(|id| self.offers(id))
            .filter_map(|id| self.owner(id))
            .collect();
        let behind = (self.registered.iter().copied()).filter(|id| {
            !self.extension_on(id) && !gray.contains(id) || left_out.pages_of_view.contains(id)
        });
        Offer {
            away,
            behind: behind.collect(),
        }
    }

    /// Asks the provider again once its revision changed; whether it did. An extension that goes
    /// or comes back takes the path of its switch ([`Session::turned`]), the user's choice as it
    /// was; one he switched off has nothing to end or to begin. What went gray gives way alone:
    /// nothing else of its extension ends. A provider that panics, as one may
    /// whose state a panic left half changed, is asked no more: its last answers stand.
    pub(crate) fn poll_availability(&mut self) -> bool {
        let lacking = &self.listing.lacking;
        let Some(by) = lacking.by.clone() else {
            return false;
        };
        let asked = catch_unwind(AssertUnwindSafe(|| {
            let revision = by.by.revision();
            (revision != lacking.revision).then(|| (revision, by.answers(&self.listing.guests)))
        }));
        let (revision, answers) = match asked {
            Ok(Some(answers)) => answers,
            Ok(None) => return false,
            Err(payload) => {
                let reason = crate::jobs::panic_message(payload.as_ref());
                tracing::warn!(%reason, "the availability is asked no more");
                self.listing.lacking.by = None;
                return false;
            }
        };
        self.listing.lacking.left_out = self.left_out_of(&answers);
        let grays = self.grays_of(answers.gray, &by.built_in);
        let before = std::mem::replace(&mut self.listing.lacking.grays, grays);
        self.listing.lacking.revision = revision;
        for (id, now) in answers.unavailable {
            let on = now.is_none();
            let same = on == self.unavailable(id).is_none();
            let set = |session: &mut Session| {
                let unavailable = &mut session.listing.lacking.unavailable;
                match now {
                    Some(why) => unavailable.insert(id, why),
                    None => unavailable.remove(id),
                };
            };
            if same || !self.chosen(id) {
                set(self);
            } else {
                let asked = self.turned(id, on, set);
                self.ask_window(asked);
            }
        }
        self.listing.lacking.absent = answers.absent;
        let now = &self.listing.lacking.grays.ids;
        let went: BTreeSet<_> = now.difference(&before.ids).copied().collect();
        if !went.is_empty() {
            self.give_way(|id| went.contains(id));
        }
        // Another reason of one unavailable still is what its guest refuses by.
        self.tell_switches();
        self.remake_shortcuts();
        true
    }

    /// The refusal of what the extension `id`, off, would do: it names it, or gives the reason why
    /// it cannot be used.
    pub(crate) fn off_error(&self, id: &str) -> Error {
        match self.unavailable(id) {
            Some(why) => Error::new("extension.unavailable")
                .arg("id", id)
                .arg("reason", crate::guest::kept_text(why.reason.clone())),
            None => Error::new("extension.off").arg("id", id),
        }
    }
}
