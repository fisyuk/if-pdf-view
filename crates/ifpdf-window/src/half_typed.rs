//! A text half typed in a field and a command of the person's: the command reads what the person
//! sees in the field. So the text is taken first, as its leaving by Tab takes it, its own command runs, then
//! the command. The focus stays in the field. Every road of a command comes here, by a key, the menu, the
//! menu bar in the window and a control.
//!
//! A text is read in the window the command came from and in the others of its document, a document's window
//! and the own ones of its panels: what each of them holds is an [`Input`] of [`crate::frame::half_typed`],
//! [`crate::panel_window::half_typed`] or [`crate::settings_window::half_typed`].

use ifpdf_view_commands::{Chord, Error, Invocation, Mods, WindowId};
use masonry::core::TextEvent;
use masonry::core::keyboard::Code;

use crate::keys::Edit;
use crate::shell::{Input, Shell};

/// Whether what is half typed is taken before `run`: not before an item of the Edit menu, which acts on the
/// text itself, nor before the program's own Undo and Redo, which would undo the text in place of the person's
/// last act.
pub(crate) fn come_before(shell: &Shell, run: &Invocation) -> bool {
    let undoes = |edit| {
        let own = shell.undo_command(edit);
        own.is_some_and(|spec| spec.id.as_str() == run.id)
    };
    Edit::of(run).is_none() && !undoes(Edit::Undo) && !undoes(Edit::Redo)
}

/// The same of what a control gives: a command of the person's, by itself or a row of its menu.
pub(crate) fn come_before_input(shell: &Shell, input: &Input) -> bool {
    let run = match input {
        Input::Run(run) | Input::Half(run, _) | Input::Menu(run) => run,
        Input::MenuClosed { run: Some(run), .. } => run,
        _ => return false,
    };
    come_before(shell, run)
}

/// The same of a key, `repeat` of a held one, in `window`.
pub(crate) fn come_before_key(shell: &Shell, window: WindowId, chord: Chord, repeat: bool) -> bool {
    let run = shell.key_runs(window, chord);
    run.is_some_and(|run| (!repeat || shell.steps(&run.id)) && come_before(shell, run))
}

/// The same of a key no widget of a document window took, by [`crate::view::text_event`].
pub(crate) fn come_before_event(shell: &Shell, window: WindowId, event: &TextEvent) -> bool {
    let TextEvent::Keyboard(key) = event else {
        return false;
    };
    // Space alone is the hand over a page.
    let hand = key.code == Code::Space && shell.session().middle().is_none();
    let chord = crate::keys::of(key).map(|(chord, _)| chord);
    let chord = chord.filter(|chord| !hand || chord.mods != Mods::NONE);
    chord.is_some_and(|chord| come_before_key(shell, window, chord, key.repeat))
}

/// `command` of the person's in `window`, and before it the commands of `texts`, in their order, the one of
/// the window it came from first. Why a field does not take its text is told after the command, where no
/// command was itself refused; of two such texts the first has the word. `shell`: that of `host`.
pub(crate) fn around<H>(
    host: &mut H,
    shell: impl Fn(&mut H) -> &mut Shell,
    window: WindowId,
    texts: Vec<Input>,
    command: impl FnOnce(&mut H),
) {
    // A click whose press has left the field told its word by then, and keeps it ([`Shell::pressing`]).
    if texts.is_empty() {
        return command(host);
    }
    let own = shell(host);
    own.keying(true);
    let before = own.refusals();
    let mut refused: Option<Error> = None;
    for text in texts {
        let told = match text {
            Input::Refused(error) => Some(error),
            Input::Half(run, error) => {
                own.input(window, Input::Run(run));
                Some(error)
            }
            input => {
                own.input(window, input);
                None
            }
        };
        refused = refused.or(told);
    }
    command(host);
    let own = shell(host);
    if let Some(error) = refused {
        own.refuse_text(window, error, before);
    }
    own.keying(false);
}
