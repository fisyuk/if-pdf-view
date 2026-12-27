//! "Open with" on macOS: winit 0.30.13 has no event for
//! `application:openURLs:`, so the method is added to winit's application
//! delegate class and the delegate is set again with the same object, since whether AppKit looks
//! again for a method added after the delegate was set is not documented. Measured: AppKit calls
//! it, at launch and in a running process. The paths go to the event loop by
//! its proxy.
//!
//! The Edit menu too. Its items send `cut:`, `copy:`, `paste:` and `selectAll:` to
//! whatever has the keys, so the system's file windows act on them by themselves; winit's view
//! answers none of them. A click in the menu over a window of ours therefore ends at the
//! application's delegate, the last one asked, which passes it to the event loop, and the delegate
//! says when the items are dimmed. The keys do not go that way: a menu uses up the key of a
//! dimmed item, so ⌘C in the help and a key Settings records
//! would be lost. Winit's view gets such a key first, as a key equivalent, and takes it as any
//! press, so in a window of ours the keys never reach the menu.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::ffi::{CStr, c_char};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use masonry_winit::app::{EventLoopProxy, WindowId};
use objc2::rc::Retained;
use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject, Sel};
use objc2::{class, ffi, msg_send, msg_send_id, sel};
use objc2_app_kit::{NSApplication, NSApplicationDelegate, NSEventModifierFlags, NSEventType};
use objc2_foundation::{MainThreadMarker, NSArray, NSString, NSURL};

use crate::app::{Signal, send};
use crate::keys::Edit;
use crate::menu::layer::Called;
use crate::shell::OpenFrom;
use crate::shell::groups::Came;

/// Where the paths go: the event loop's proxy and the window they open in.
static TARGET: OnceLock<Mutex<(EventLoopProxy, WindowId)>> = OnceLock::new();

/// Where a click in the Edit menu goes.
static EDITS: OnceLock<Box<dyn Fn(Edit) + Send + Sync>> = OnceLock::new();

/// Whether a text field has the keys in the focused window of ours ([`set_in_text`]).
static IN_TEXT: AtomicBool = AtomicBool::new(false);

/// The type encoding of `- (void)application:(NSApplication *)app openURLs:(NSArray *)urls`.
const TYPES: &CStr = c"v@:@@";

/// The runtime's function of a method, its signature erased.
type Imp = unsafe extern "C" fn();

/// Adds a method to a class of winit's; `false`: the class has one of its own.
///
/// # Safety
///
/// `class` is registered with the runtime, and `imp` is a function of the signature `types`
/// encodes for `name`.
unsafe fn add(class: *const AnyClass, name: Sel, imp: Imp, types: &CStr) -> bool {
    // SAFETY: the caller's promise; the runtime copies the encoding.
    let added = unsafe {
        ffi::class_addMethod(
            class.cast::<ffi::objc_class>().cast_mut(),
            name.as_ptr(),
            Some(imp),
            types.as_ptr().cast::<c_char>(),
        )
    };
    Bool::from_raw(added).as_bool()
}

/// Adds `application:openURLs:` and the Edit menu's actions, sent on by `edits`, to winit's
/// delegate; call after the event loop is built (winit sets its delegate then) and before it runs.
pub(crate) fn install(
    proxy: EventLoopProxy,
    window: WindowId,
    edits: impl Fn(Edit) + Send + Sync + 'static,
) {
    let Some(mtm) = MainThreadMarker::new() else {
        tracing::warn!("\"open with\" is not installed: not on the main thread");
        return;
    };
    if TARGET.set(Mutex::new((proxy, window))).is_err() {
        return;
    }
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: on the main thread (`mtm`); `delegate` only reads the application's property.
    let Some(delegate) = (unsafe { app.delegate() }) else {
        tracing::warn!("\"open with\" is not installed: the application has no delegate");
        return;
    };
    // SAFETY: the delegate is a live object; `object_getClass` only reads its class.
    let class = unsafe { ffi::object_getClass(Retained::as_ptr(&delegate).cast()) };
    let class = class.cast::<AnyClass>();
    let open: unsafe extern "C" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>) = open_urls;
    let act: unsafe extern "C" fn(&AnyObject, Sel, *const AnyObject) = edit;
    let asks: unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> Bool = validate;
    // SAFETY: `class` is winit's delegate class, registered with the runtime; each function's
    // signature is the one its encoding gives (an object, the selector, the objects, no result or
    // a `BOOL`); the transmutes only erase the signature into the runtime's `IMP`, as it expects.
    let added = unsafe {
        let act = std::mem::transmute::<unsafe extern "C" fn(&AnyObject, Sel, *const AnyObject), Imp>(
            act,
        );
        let asks = std::mem::transmute::<
            unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> Bool,
            Imp,
        >(asks);
        let mut edits = add(class, sel!(validateMenuItem:), asks, ASKS);
        for (action, _) in actions() {
            edits &= add(class, action, act, ACTION);
        }
        if !edits {
            tracing::warn!("the delegate already has a method of the Edit menu");
        }
        let open = std::mem::transmute::<
            unsafe extern "C" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>),
            Imp,
        >(open);
        add(class, sel!(application:openURLs:), open, TYPES)
    };
    let _ = EDITS.set(Box::new(edits));
    if added {
        let delegate: Retained<ProtocolObject<dyn NSApplicationDelegate>> = delegate;
        // The same object winit set, which lives as long as the application (winit keeps it),
        // set again so AppKit reads its methods anew.
        app.setDelegate(Some(&delegate));
    } else {
        tracing::warn!("\"open with\" is not installed: the delegate already has the method");
    }
}

/// What calls the native menu's item whose action runs now, by the event the system handles: a key
/// press with Command is the item's key equivalent, any other a choice, Enter on a row among them.
pub(crate) fn called() -> Called {
    let event = MainThreadMarker::new()
        .and_then(|mtm| NSApplication::sharedApplication(mtm).currentEvent());
    let Some(event) = event else {
        return Called::Choice;
    };
    // SAFETY: on the main thread, where the application's event is; both only read its properties.
    let (kind, held) = unsafe { (event.r#type(), event.modifierFlags()) };
    if kind != NSEventType::KeyDown
        || !held.contains(NSEventModifierFlags::NSEventModifierFlagCommand)
    {
        return Called::Choice;
    }
    // SAFETY: as above; `isARepeat` is a key event's, which this one is.
    if unsafe { event.isARepeat() } {
        Called::Held
    } else {
        Called::Chord
    }
}

/// `application:openURLs:`: the files' paths, together, to the window.
unsafe extern "C" fn open_urls(
    _this: &AnyObject,
    _cmd: Sel,
    _app: &AnyObject,
    urls: &NSArray<NSURL>,
) {
    let mut paths = Vec::new();
    for url in urls.iter() {
        // SAFETY: `path` reads the URL's property; a URL that is not a file gives `None`.
        if let Some(path) = unsafe { url.path() } {
            paths.push(PathBuf::from(path.to_string()));
        }
    }
    if let Some(target) = TARGET.get()
        && let Ok(target) = target.lock()
    {
        let came = Came::new(paths, OpenFrom::OpenUrls);
        send(&target.0, target.1, Signal::Paths(came));
    }
}

/// The type encoding of an action, `- (void)copy:(id)sender`.
const ACTION: &CStr = c"v@:@";

/// The type encoding of `- (BOOL)validateMenuItem:(NSMenuItem *)item` and of
/// `- (BOOL)performKeyEquivalent:(NSEvent *)event`.
const ASKS: &CStr = if cfg!(target_arch = "aarch64") {
    c"B@:@"
} else {
    c"c@:@"
};

/// The actions of the Edit menu that a text field of ours can do. Undo and Redo are not among
/// them, the toolkit having none: every window answers those itself, and ours says they are dimmed
/// ([`window_validate`]).
fn actions() -> [(Sel, Edit); 4] {
    [
        (sel!(cut:), Edit::Cut),
        (sel!(copy:), Edit::Copy),
        (sel!(paste:), Edit::Paste),
        (sel!(selectAll:), Edit::SelectAll),
    ]
}

fn action(selector: Sel) -> Option<Edit> {
    let found = actions().into_iter().find(|(own, _)| *own == selector);
    found.map(|(_, edit)| edit)
}

/// Says whether a text field has the keys in the focused window: a menu asks at once, while the
/// window's widgets are out of its reach.
pub(crate) fn set_in_text(on: bool) {
    IN_TEXT.store(on, Ordering::Relaxed);
}

/// Whether the keys go to a window of ours, not to a window of the system.
fn ours() -> bool {
    let (Some(mtm), Some(view)) = (MainThreadMarker::new(), AnyClass::get(VIEW)) else {
        return false;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: on the main thread (`mtm`); three reads of live objects, of the types AppKit
    // documents; each may be nil.
    unsafe {
        let window: Option<Retained<AnyObject>> = msg_send_id![&app, keyWindow];
        let content: Option<Retained<AnyObject>> =
            window.and_then(|window| msg_send_id![&window, contentView]);
        content.is_some_and(|content| msg_send![&content, isKindOfClass: view])
    }
}

/// `cut:`, `copy:`, `paste:` and `selectAll:`: a click in the menu over a window of ours.
unsafe extern "C" fn edit(_this: &AnyObject, selector: Sel, _sender: *const AnyObject) {
    if let (Some(edit), Some(send)) = (action(selector), EDITS.get())
        && ours()
    {
        send(edit);
    }
}

/// `validateMenuItem:`: an item whose action nobody before the delegate took is lit where a text
/// field of ours has the keys.
unsafe extern "C" fn validate(_this: &AnyObject, _cmd: Sel, item: &AnyObject) -> Bool {
    // SAFETY: the item is a live `NSMenuItem`; `action` reads its property.
    let selector: Option<Sel> = unsafe { msg_send![item, action] };
    let another = selector.and_then(action).is_none();
    Bool::new(another || (IN_TEXT.load(Ordering::Relaxed) && ours()))
}

thread_local! {
    /// The words of Undo and Redo in the menu as it was last built ([`ask_items`]).
    static WORDS: RefCell<[Option<Retained<NSString>>; 2]> = const { RefCell::new([None, None]) };
}

/// The actions of Undo and Redo, in the order of [`WORDS`].
fn undoing() -> [Sel; 2] {
    [sel!(undo:), sel!(redo:)]
}

/// `validateMenuItem:` of a window of ours. `NSWindow` titles Undo and Redo in the system's
/// language, whatever the interface's, and names in them what a panel of the system would undo;
/// here they are dimmed and have the menu's own words.
unsafe extern "C" fn window_validate(this: &AnyObject, _cmd: Sel, item: &AnyObject) -> Bool {
    // SAFETY: AppKit calls this on the main thread with a live window and a live `NSMenuItem`,
    // whose action is read and whose title is set; the class above winit's window is `NSWindow`.
    unsafe {
        let selector: Option<Sel> = msg_send![item, action];
        let Some(at) = undoing().iter().position(|own| selector == Some(*own)) else {
            let lit: bool = msg_send![super(this, class!(NSWindow)), validateMenuItem: item];
            return Bool::new(lit);
        };
        WORDS.with_borrow(|words| {
            if let Some(Some(word)) = words.get(at) {
                let _: () = msg_send![item, setTitle: &**word];
            }
        });
        Bool::NO
    }
}

/// Winit's view, the content of each window of ours.
const VIEW: &str = "WinitView";

/// Winit's window.
const WINDOW: &str = "WinitWindow";

/// Has winit's view take the keys of the Edit menu before the menu does, and winit's window answer
/// for Undo and Redo; call once a window is there, for winit registers the classes with the first.
pub(crate) fn keep_keys() {
    static ONCE: OnceLock<()> = OnceLock::new();
    ONCE.get_or_init(|| {
        let takes: unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> Bool = key_equivalent;
        let asks: unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> Bool = window_validate;
        for (class, name, function) in [
            (VIEW, sel!(performKeyEquivalent:), takes),
            (WINDOW, sel!(validateMenuItem:), asks),
        ] {
            // SAFETY: a registered class; each function's signature is the one `ASKS` encodes,
            // and the transmute only erases it.
            let added = AnyClass::get(class).is_some_and(|class| unsafe {
                let function = std::mem::transmute::<
                    unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> Bool,
                    Imp,
                >(function);
                add(class, name, function, ASKS)
            });
            if !added {
                tracing::warn!("{class} did not take a method of the Edit menu");
            }
        }
    });
}

/// `performKeyEquivalent:`: a key of the Edit menu is a press for the view itself; any other goes
/// the way it went.
unsafe extern "C" fn key_equivalent(this: &AnyObject, _cmd: Sel, event: &AnyObject) -> Bool {
    // SAFETY: AppKit calls this on the main thread with a live view and a live key event, whose
    // properties are read; `keyDown:` is the method AppKit itself calls for a press; the class
    // above winit's view is `NSView`.
    unsafe {
        let window: Option<Retained<AnyObject>> = msg_send_id![this, window];
        let focused: bool = window.is_some_and(|window| msg_send![&window, isKeyWindow]);
        let kind: usize = msg_send![event, type];
        if focused && kind == KEY_DOWN {
            let characters: Option<Retained<NSString>> = msg_send_id![event, characters];
            let characters = characters.map(|text| text.to_string()).unwrap_or_default();
            if edits(
                &characters,
                msg_send![event, keyCode],
                msg_send![event, modifierFlags],
            ) {
                let _: () = msg_send![this, keyDown: event];
                return Bool::YES;
            }
        }
        let taken: bool = msg_send![super(this, class!(NSView)), performKeyEquivalent: event];
        Bool::new(taken)
    }
}

/// `NSEventTypeKeyDown`
/// (<https://developer.apple.com/documentation/appkit/nsevent/eventtype/keydown>).
const KEY_DOWN: usize = 10;

/// Bits of `NSEventModifierFlags`
/// (<https://developer.apple.com/documentation/appkit/nsevent/modifierflags>).
const SHIFT: usize = 1 << 17;
const CONTROL: usize = 1 << 18;
const OPTION: usize = 1 << 19;
const COMMAND: usize = 1 << 20;

/// Whether a press is a key of the Edit menu: ⌘Z, ⇧⌘Z, ⌘X, ⌘C, ⌘V or ⌘A, by the character it
/// gives and, where that is of another alphabet, by the key's place (`kVK_ANSI_A` and the others
/// of `HIToolbox/Events.h`), as `keys::letter` reads it.
fn edits(characters: &str, code: u16, flags: usize) -> bool {
    let letter = if characters.is_ascii() {
        characters.to_ascii_lowercase()
    } else {
        let place = match code {
            0 => "a",
            6 => "z",
            7 => "x",
            8 => "c",
            9 => "v",
            _ => return false,
        };
        place.to_string()
    };
    match flags & (SHIFT | CONTROL | OPTION | COMMAND) {
        COMMAND => matches!(letter.as_str(), "a" | "c" | "v" | "x" | "z"),
        held if held == COMMAND | SHIFT => letter == "z",
        _ => false,
    }
}

/// The text on the clipboard, a copied file's path for a file, as the toolkit's own paste reads it.
pub(crate) fn clipboard() -> Option<String> {
    // SAFETY: on the main thread, where the event loop runs; the methods and the types' names
    // are those AppKit documents, and each result may be nil.
    unsafe {
        let board: Option<Retained<AnyObject>> =
            msg_send_id![class!(NSPasteboard), generalPasteboard];
        let board = board?;
        let string = |of: &str| -> Option<Retained<NSString>> {
            msg_send_id![&board, stringForType: &*NSString::from_str(of)]
        };
        let text = string("public.utf8-plain-text")?;
        match string("public.file-url") {
            Some(url) => Some(NSURL::URLWithString(&url)?.path()?.to_string()),
            None => Some(text.to_string()),
        }
    }
}

/// Has the system ask whether each item of the bar's menu at `index` is lit
/// (`validateMenuItem:`); the menu library sets every item itself and turns the asking off. Keeps
/// the menu's words for Undo and Redo ([`window_validate`]).
pub(crate) fn ask_items(index: usize) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: on the main thread (`mtm`); reads of the application's own menus, each of which
    // may be nil, and `index` is one of the bar's items, made just now.
    unsafe {
        let bar: Option<Retained<AnyObject>> = msg_send_id![&app, mainMenu];
        let item: Option<Retained<AnyObject>> =
            bar.and_then(|bar| msg_send_id![&bar, itemAtIndex: index as isize]);
        let menu: Option<Retained<AnyObject>> = item.and_then(|item| msg_send_id![&item, submenu]);
        if let Some(menu) = menu {
            let _: () = msg_send![&menu, setAutoenablesItems: true];
            let words = undoing().map(|action| -> Option<Retained<NSString>> {
                let none: *const AnyObject = std::ptr::null();
                let at: isize = msg_send![&menu, indexOfItemWithTarget: none, andAction: action];
                let item: Option<Retained<AnyObject>> = match at {
                    0.. => msg_send_id![&menu, itemAtIndex: at],
                    _ => None,
                };
                item.and_then(|item| msg_send_id![&item, title])
            });
            WORDS.set(words);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::{COMMAND, CONTROL, OPTION, SHIFT, edits};

    /// Which presses winit's view keeps from the menu. Defects: a key of the menu left to it under
    /// the Russian layout or with Caps Lock; a chord that is another command's taken from its item.
    #[test]
    fn the_keys_of_the_edit_menu() {
        // The place of each key of the US layout: `HIToolbox/Events.h`.
        let (a, z, x, c, v, j) = (0, 6, 7, 8, 9, 38);
        for (characters, code) in [
            ("a", a),
            ("z", z),
            ("x", x),
            ("c", c),
            ("v", v),
            ("ф", a),
            ("я", z),
            ("ч", x),
            ("с", c),
            ("м", v),
            ("V", v),
            // The C of a layout that has it elsewhere.
            ("c", j),
        ] {
            assert!(edits(characters, code, COMMAND), "{characters}");
            assert!(!edits(characters, code, 0), "{characters} alone");
            for more in [CONTROL, OPTION] {
                assert!(
                    !edits(characters, code, COMMAND | more),
                    "{characters}, more held"
                );
            }
            let redo = code == z;
            assert_eq!(
                edits(characters, code, COMMAND | SHIFT),
                redo,
                "⇧⌘{characters}"
            );
        }
        // The key C of a layout that has another Latin letter on it.
        for (characters, code) in [("j", c), ("о", j), ("", v)] {
            assert!(!edits(characters, code, COMMAND), "{characters:?}");
        }
    }
}
