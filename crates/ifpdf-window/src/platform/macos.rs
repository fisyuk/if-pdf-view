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
//! says when the items are dimmed. Over the page of the help it has the page's text copied and
//! selected. The keys do not go that way: a menu uses up the key of a
//! dimmed item, so ⌘C in the help and a key Settings records
//! would be lost. Winit's view gets such a key first, as a key equivalent, and takes it as any
//! press, so in a window of ours the keys never reach the menu. ⇧⌘- goes the same way while the map
//! gives it to a command, for with no item of its own the menu would give it to ⌘-.
//!
//! The system's own hotkey for a menu too, Control+Return unless the person set another: from
//! macOS 15 on the system sends the view `showContextMenuForSelection:`, which winit's does not have.
//!
//! Our pointers too. Winit makes a cursor of a picture with a point for each pixel, which a
//! display of scale 2 doubles. Winit's view gives the system its cursor by a method of `NSView`'s;
//! the view gets that method of its own, which gives ours in its place, with a picture for each scale.

#![allow(unsafe_code)]

use std::cell::RefCell;
use std::collections::HashMap;
use std::ffi::{CStr, c_char};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use std::sync::{Mutex, OnceLock};
use std::time::Instant;

use ifpdf_view_commands::problem::{NoPicture, limits};
use ifpdf_view_commands::{Chord, Key, Mods, PointerShape, Shortcuts};
use masonry_winit::app::{EventLoopProxy, WindowId};
use masonry_winit::winit::platform::scancode::PhysicalKeyExtScancode as _;
use masonry_winit::winit::raw_window_handle::{HasWindowHandle, RawWindowHandle};
use masonry_winit::winit::window::Window;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyClass, AnyObject, Bool, ProtocolObject, Sel};
use objc2::{ClassType, class, ffi, msg_send, msg_send_id, sel};
use objc2_app_kit::{
    NSApplication, NSApplicationDelegate, NSApplicationTerminateReply, NSBitmapImageFileType,
    NSBitmapImageRep, NSCursor, NSDeviceRGBColorSpace, NSEventModifierFlags, NSEventType, NSImage,
    NSPasteboard, NSPasteboardItem,
};
use objc2_foundation::{
    MainThreadMarker, NSArray, NSData, NSDictionary, NSPoint, NSRect, NSSize, NSString, NSURL,
};

use crate::app::{Signal, send};
use crate::clipboard::{Asker, Holds, Takes, takes};
use crate::keys::Edit;
use crate::menu::layer::Called;
use crate::shell::OpenFrom;
use crate::shell::groups::Came;

/// Where the paths go: the event loop's proxy and the window they open in.
static TARGET: OnceLock<Mutex<(EventLoopProxy, WindowId)>> = OnceLock::new();

/// The paths that came before there was a [`TARGET`].
static CAME: Mutex<Vec<PathBuf>> = Mutex::new(Vec::new());

/// Where a click in the Edit menu and the system's key for a menu go: the focused window.
static FOCUSED: OnceLock<Box<dyn Fn(Signal) + Send + Sync>> = OnceLock::new();

/// Whether a text field has the keys in the focused window of ours ([`set_in_text`]).
static IN_TEXT: AtomicBool = AtomicBool::new(false);
/// Whether that field has something to take back, and something to bring again ([`set_in_text`]).
static UNDOES: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];
/// Whether Copy and Select All do something to the help page of that window ([`set_in_text`]).
static PAGE: [AtomicBool; 2] = [AtomicBool::new(false), AtomicBool::new(false)];

/// Whether the program's end would be asked about now ([`set_asks_at_end`]).
static ASKS_AT_END: AtomicBool = AtomicBool::new(false);

/// The code of the key that the view keeps with ⇧⌘ ([`set_keys`]); [`NO_KEY`]: of none.
static KEPT: AtomicU32 = AtomicU32::new(NO_KEY);
/// No code of a key, for each has 16 bits.
const NO_KEY: u32 = u32::MAX;

/// The type encoding of `- (void)application:(NSApplication *)app openURLs:(NSArray *)urls`.
const TYPES: &CStr = c"v@:@@";

/// The type encoding of `- (NSApplicationTerminateReply)applicationShouldTerminate:(NSApplication
/// *)sender`, the reply an `NSUInteger`.
const TERMINATE: &CStr = c"Q@:@";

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

/// Winit's delegate, which it sets as the event loop is built, and its class.
fn delegate(
    app: &NSApplication,
) -> Option<(
    Retained<ProtocolObject<dyn NSApplicationDelegate>>,
    *const AnyClass,
)> {
    // SAFETY: on the main thread, where alone there is an `NSApplication`; `delegate` only reads the
    // application's property.
    let delegate = unsafe { app.delegate() }?;
    // SAFETY: the delegate is a live object; `object_getClass` only reads its class.
    let class = unsafe { ffi::object_getClass(Retained::as_ptr(&delegate).cast()) };
    Some((delegate, class.cast::<AnyClass>()))
}

/// Adds `application:openURLs:` and `applicationShouldTerminate:` to winit's delegate, once; what
/// comes before [`install`] is kept ([`came`]), and nothing is asked about at an end. Call after the
/// event loop is built and before it runs.
pub(crate) fn listen() {
    static DONE: AtomicBool = AtomicBool::new(false);
    let Some(mtm) = MainThreadMarker::new() else {
        tracing::warn!("\"open with\" is not installed: not on the main thread");
        return;
    };
    if DONE.swap(true, Ordering::Relaxed) {
        return;
    }
    let app = NSApplication::sharedApplication(mtm);
    let Some((delegate, class)) = delegate(&app) else {
        tracing::warn!("\"open with\" is not installed: the application has no delegate");
        return;
    };
    let open: unsafe extern "C" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>) = open_urls;
    let ends: unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> NSApplicationTerminateReply =
        should_terminate;
    // SAFETY: `class` is winit's delegate class, registered with the runtime; each function's
    // signature is the one its encoding gives (an object, the selector, the objects, no result or an
    // `NSUInteger`); the transmutes only erase the signature into the runtime's `IMP`, as it expects.
    let added = unsafe {
        let ends = std::mem::transmute::<
            unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> NSApplicationTerminateReply,
            Imp,
        >(ends);
        if !add(class, sel!(applicationShouldTerminate:), ends, TERMINATE) {
            tracing::warn!("the delegate already answers whether to terminate");
        }
        let open = std::mem::transmute::<
            unsafe extern "C" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>),
            Imp,
        >(open);
        add(class, sel!(application:openURLs:), open, TYPES)
    };
    if added {
        // The same object winit set, which lives as long as the application (winit keeps it),
        // set again so AppKit reads its methods anew.
        app.setDelegate(Some(&delegate));
    } else {
        tracing::warn!("\"open with\" is not installed: the delegate already has the method");
    }
}

/// Sends the files the system gives to the `window` from now on ([`listen`]) and adds the Edit
/// menu's actions, sent on by `focused`, to winit's delegate; call after the event loop is built and
/// before it runs with the windows.
pub(crate) fn install(
    proxy: EventLoopProxy,
    window: WindowId,
    focused: impl Fn(Signal) + Send + Sync + 'static,
) {
    if TARGET.set(Mutex::new((proxy, window))).is_err() {
        return;
    }
    let class = MainThreadMarker::new()
        .and_then(|mtm| delegate(&NSApplication::sharedApplication(mtm)))
        .map(|(_, class)| class);
    if let Some(class) = class {
        let act: unsafe extern "C" fn(&AnyObject, Sel, *const AnyObject) = edit;
        let asks: unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> Bool = validate;
        // SAFETY: as in `listen`; the functions take an object, the selector and an object, and give
        // no result or a `BOOL`.
        let added = unsafe {
            let act = std::mem::transmute::<
                unsafe extern "C" fn(&AnyObject, Sel, *const AnyObject),
                Imp,
            >(act);
            let asks = std::mem::transmute::<
                unsafe extern "C" fn(&AnyObject, Sel, &AnyObject) -> Bool,
                Imp,
            >(asks);
            let mut added = add(class, sel!(validateMenuItem:), asks, ASKS);
            for (action, _) in actions() {
                added &= add(class, action, act, ACTION);
            }
            added
        };
        if !added {
            tracing::warn!("the delegate already has a method of the Edit menu");
        }
    }
    let _ = FOCUSED.set(Box::new(focused));
    listen();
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
    if let Some(target) = TARGET.get() {
        if let Ok(target) = target.lock() {
            let came = Came::new(paths, OpenFrom::OpenUrls);
            send(&target.0, target.1, Signal::Paths(came));
        }
    } else if let Ok(mut came) = CAME.lock() {
        came.extend(paths);
    }
}

/// The files the system gave since [`listen`], before [`install`].
pub(crate) fn came() -> Vec<PathBuf> {
    (CAME.lock()).map_or_else(|_| Vec::new(), |mut came| std::mem::take(&mut *came))
}

/// Makes the program the active one, as winit's `focus_window` does, which passes over a window not
/// shown yet. It comes to the front also where the start that gave its files was not the active
/// one.
pub(crate) fn come_forward() {
    if let Some(mtm) = MainThreadMarker::new() {
        #[allow(deprecated)]
        NSApplication::sharedApplication(mtm).activateIgnoringOtherApps(true);
    }
}

/// Says whether an end by the system would be asked about now ([`crate::ending::Ending`]): set each
/// round, for the system's question comes while the driver is out of reach.
pub(crate) fn set_asks_at_end(asks: bool) {
    ASKS_AT_END.store(asks, Ordering::Relaxed);
}

/// `applicationShouldTerminate:`: Quit of the Dock's menu, a `quit` by an Apple event and a
/// log-out come here and not by `app.quit`. With nothing to ask about the program ends, so that one
/// that no longer answers holds no log-out. Else the termination is called off, a log-out with it
/// ("To abort the termination sequence, implement this method and return `NSTerminateCancel`",
/// <https://developer.apple.com/library/archive/documentation/MacOSX/Conceptual/BPSystemStartup/Chapters/Lifecycle.html>),
/// and the driver asks.
unsafe extern "C" fn should_terminate(
    _this: &AnyObject,
    _cmd: Sel,
    _app: &AnyObject,
) -> NSApplicationTerminateReply {
    if ASKS_AT_END.load(Ordering::Relaxed)
        && let Some(target) = TARGET.get()
        && let Ok(target) = target.lock()
    {
        send(&target.0, target.1, Signal::Terminate);
        return NSApplicationTerminateReply::NSTerminateCancel;
    }
    NSApplicationTerminateReply::NSTerminateNow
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

/// The actions of the Edit menu that a text field of ours or the help page can do and that come to
/// the delegate. Undo and Redo never do: `NSWindow` answers those itself, so ours does
/// ([`undoing`]).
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

/// Says whether a text field has the keys in the focused window, whether it, or else the program, has
/// something to take back and something to bring again, and whether Copy and Select All do something to the help page
/// there (`help_window::edits`): a menu asks at once, while the window's widgets are out of its reach.
pub(crate) fn set_in_text(on: bool, undoes: [bool; 2], page: [bool; 2]) {
    IN_TEXT.store(on, Ordering::Relaxed);
    for (own, on) in UNDOES.iter().zip(undoes).chain(PAGE.iter().zip(page)) {
        own.store(on, Ordering::Relaxed);
    }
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

/// `cut:`, `copy:`, `paste:` and `selectAll:` of the delegate, `undo:` and `redo:` of a window of ours:
/// a click in the menu over that window.
unsafe extern "C" fn edit(_this: &AnyObject, selector: Sel, _sender: *const AnyObject) {
    let own = undoing().into_iter().find(|(own, _)| *own == selector);
    let edit = action(selector).or(own.map(|(_, edit)| edit));
    if let (Some(edit), Some(send)) = (edit, FOCUSED.get())
        && ours()
    {
        send(Signal::Edit(edit));
    }
}

/// Whether the system has a hotkey of its own for the menu of what has the focus, macOS 15 and later:
/// a responder then has the method that takes it.
pub(crate) fn menu_hotkey() -> bool {
    static HOTKEY: OnceLock<bool> = OnceLock::new();
    *HOTKEY.get_or_init(|| {
        class!(NSResponder)
            .instance_method(sel!(contextMenuKeyDown:))
            .is_some()
    })
}

/// `showContextMenuForSelection:` of winit's view: the system's hotkey for a menu was pressed, or a
/// screen reader asked for one.
unsafe extern "C" fn show_menu(_this: &AnyObject, _cmd: Sel, _sender: *const AnyObject) {
    tracing::debug!("the system asked for the menu of what has the focus");
    if let Some(send) = FOCUSED.get() {
        send(Signal::MenuKey);
    }
}

/// Whether an item of the Edit menu is lit: each where a text field has the keys, and the two that do
/// something to the help page, `page`.
fn lit(edit: Edit, in_text: bool, [copy, select_all]: [bool; 2]) -> bool {
    in_text
        || match edit {
            Edit::Copy => copy,
            Edit::SelectAll => select_all,
            Edit::Undo | Edit::Redo | Edit::Cut | Edit::Paste => false,
        }
}

/// `validateMenuItem:`: an item whose action nobody before the delegate took is lit where it does
/// something in a window of ours ([`lit`]).
unsafe extern "C" fn validate(_this: &AnyObject, _cmd: Sel, item: &AnyObject) -> Bool {
    // SAFETY: the item is a live `NSMenuItem`; `action` reads its property.
    let selector: Option<Sel> = unsafe { msg_send![item, action] };
    let Some(edit) = selector.and_then(action) else {
        return Bool::YES;
    };
    let page = PAGE.each_ref().map(|own| own.load(Ordering::Relaxed));
    Bool::new(lit(edit, IN_TEXT.load(Ordering::Relaxed), page) && ours())
}

thread_local! {
    /// The words of Undo and Redo in the menu as it was last built ([`ask_items`]).
    static WORDS: RefCell<[Option<Retained<NSString>>; 2]> = const { RefCell::new([None, None]) };
}

/// The actions of Undo and Redo, in the order of [`WORDS`] and [`UNDOES`].
fn undoing() -> [(Sel, Edit); 2] {
    [(sel!(undo:), Edit::Undo), (sel!(redo:), Edit::Redo)]
}

/// `validateMenuItem:` of a window of ours. `NSWindow` titles Undo and Redo in the system's
/// language, whatever the interface's, and names in them what a panel of the system would undo;
/// here they have the menu's own words, and are lit where the field with the keys, or the program
/// where none has them, has something to take back or to bring again.
unsafe extern "C" fn window_validate(this: &AnyObject, _cmd: Sel, item: &AnyObject) -> Bool {
    // SAFETY: AppKit calls this on the main thread with a live window and a live `NSMenuItem`,
    // whose action is read and whose title is set; the class above winit's window is `NSWindow`.
    unsafe {
        let selector: Option<Sel> = msg_send![item, action];
        let Some(at) = undoing().iter().position(|(own, _)| selector == Some(*own)) else {
            let lit: bool = msg_send![super(this, class!(NSWindow)), validateMenuItem: item];
            return Bool::new(lit);
        };
        WORDS.with_borrow(|words| {
            if let Some(Some(word)) = words.get(at) {
                let _: () = msg_send![item, setTitle: &**word];
            }
        });
        let has = (UNDOES.get(at)).is_some_and(|own| own.load(Ordering::Relaxed));
        Bool::new(has && ours())
    }
}

/// Winit's view, the content of each window of ours.
const VIEW: &str = "WinitView";

/// Winit's window.
const WINDOW: &str = "WinitWindow";

/// Has winit's view take the keys of the Edit menu before the menu does, hear the system's key for a
/// menu ([`show_menu`]) and show our pointers, and winit's window do Undo and Redo and answer for them; call once a window is there, for winit registers the
/// classes with the first.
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
        let act: unsafe extern "C" fn(&AnyObject, Sel, *const AnyObject) = edit;
        for (action, _) in undoing() {
            // SAFETY: as above, with the signature `ACTION` encodes.
            let added = AnyClass::get(WINDOW).is_some_and(|class| unsafe {
                let function = std::mem::transmute::<
                    unsafe extern "C" fn(&AnyObject, Sel, *const AnyObject),
                    Imp,
                >(act);
                add(class, action, function, ACTION)
            });
            if !added {
                tracing::warn!("{WINDOW} did not take a method of the Edit menu");
            }
        }
        let shows: unsafe extern "C" fn(&AnyObject, Sel, *const AnyObject) = show_menu;
        // SAFETY: as above, with the signature `ACTION` encodes.
        let added = AnyClass::get(VIEW).is_some_and(|class| unsafe {
            let function = std::mem::transmute::<
                unsafe extern "C" fn(&AnyObject, Sel, *const AnyObject),
                Imp,
            >(shows);
            add(class, sel!(showContextMenuForSelection:), function, ACTION)
        });
        if !added {
            tracing::warn!("{VIEW} did not take the method of the menu key");
        }
        let gives: unsafe extern "C" fn(&AnyObject, Sel, NSRect, &AnyObject) = cursor_rect;
        // SAFETY: as above, with the signature `RECT` encodes.
        let added = AnyClass::get(VIEW).is_some_and(|class| unsafe {
            let function = std::mem::transmute::<
                unsafe extern "C" fn(&AnyObject, Sel, NSRect, &AnyObject),
                Imp,
            >(gives);
            add(class, sel!(addCursorRect:cursor:), function, RECT)
        });
        if !added {
            tracing::warn!("{VIEW} did not take the method of our pointers");
        }
    });
}

/// The type encoding of `- (void)addCursorRect:(NSRect)rect cursor:(NSCursor *)object`.
const RECT: &CStr = c"v@:{CGRect={CGPoint=dd}{CGSize=dd}}@";

thread_local! {
    /// The shape of ours each of winit's views shows, by the view's address ([`show_pointer`]).
    static SHOWN: RefCell<HashMap<usize, PointerShape>> = RefCell::default();
    /// Our cursors, made once a shape.
    static CURSORS: RefCell<HashMap<PointerShape, Option<Retained<NSCursor>>>> =
        RefCell::default();
}

/// Tells which shape of ours `window` shows, or none, before winit is given its cursor: the system
/// asks the view for its cursors later. None as the window closes too, for the next window's view
/// may come to the same address.
pub(crate) fn show_pointer(window: &Window, shape: Option<PointerShape>) {
    let Ok(RawWindowHandle::AppKit(handle)) = window.window_handle().map(|handle| handle.as_raw())
    else {
        return;
    };
    let view = handle.ns_view.as_ptr() as usize;
    SHOWN.with_borrow_mut(|shown| match shape {
        Some(shape) => shown.insert(view, shape),
        None => shown.remove(&view),
    });
}

/// `addCursorRect:cursor:`: the cursor winit's view shows, ours where it shows a shape of ours.
unsafe extern "C" fn cursor_rect(this: &AnyObject, _cmd: Sel, rect: NSRect, cursor: &AnyObject) {
    let view = std::ptr::from_ref(this) as usize;
    let shape = SHOWN.with_borrow(|shown| shown.get(&view).copied());
    let ours = shape.and_then(|shape| {
        CURSORS.with_borrow_mut(|made| {
            made.entry(shape)
                .or_insert_with(|| cursor_of(shape))
                .clone()
        })
    });
    let cursor = ours.as_deref().map_or(cursor, |ours| ours);
    // SAFETY: AppKit has the view add its cursors on the main thread, with a live view and cursor;
    // the class above winit's view is `NSView`, whose method takes these two.
    unsafe {
        let _: () = msg_send![super(this, class!(NSView)), addCursorRect: rect, cursor: cursor];
    }
}

/// Our cursor of `shape`: 32 points, a picture for a display of scale 1 and one for scale 2.
fn cursor_of(shape: PointerShape) -> Option<Retained<NSCursor>> {
    let points = f64::from(crate::pointer::side(1.0));
    let size = NSSize::new(points, points);
    // SAFETY: on the main thread, where AppKit asks for cursors; a new image of this size.
    let image = unsafe { NSImage::initWithSize(NSImage::alloc(), size) };
    for scale in [2.0, 1.0] {
        let picture = crate::pointer::picture(shape, scale)?;
        let side = isize::try_from(picture.side).ok()?;
        // SAFETY: with no planes given the representation has memory of its own, of the rows and
        // the bits asked for: `side` rows of `side` pixels of four bytes, the picture's length.
        unsafe {
            let bitmap = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                side,
                side,
                8,
                4,
                true,
                false,
                NSDeviceRGBColorSpace,
                side * 4,
                32,
            )?;
            let data = bitmap.bitmapData();
            if data.is_null() {
                return None;
            }
            let data = std::slice::from_raw_parts_mut(data, picture.rgba.len());
            // The representation's colors are times their alpha, the picture's are not.
            let (to, from) = (data.as_chunks_mut::<4>().0, picture.rgba.as_chunks::<4>().0);
            for (to, from) in to.iter_mut().zip(from) {
                let alpha = u16::from(from[3]);
                *to = from.map(|v| ((u16::from(v) * alpha + 127) / 255) as u8);
                to[3] = from[3];
            }
            bitmap.setSize(size);
            image.addRepresentation(&bitmap);
        }
    }
    let (x, y) = crate::pointer::picture(shape, 1.0)?.hot;
    let hot = NSPoint::new(x.into(), y.into());
    Some(NSCursor::initWithImage_hotSpot(
        NSCursor::alloc(),
        &image,
        hot,
    ))
}

/// `performKeyEquivalent:`: a key of the Edit menu, and ⇧⌘- while a command has it, is a press for the
/// view itself; any other goes the way it went.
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
            let code: u16 = msg_send![event, keyCode];
            let flags: usize = msg_send![event, modifierFlags];
            let kept = u16::try_from(KEPT.load(Ordering::Relaxed)).ok();
            if edits(&characters, code, flags) || keeps(kept, code, flags) {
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

/// Tells the view the map in effect, for the key it is to keep ([`kept`]).
pub(crate) fn set_keys(keys: &Shortcuts) {
    KEPT.store(kept(keys).map_or(NO_KEY, u32::from), Ordering::Relaxed);
}

/// The code of the key whose press with ⇧⌘ the view keeps from the menu: that of the minus in the map's
/// layout, while ⇧⌘- runs something; with no item of ⇧⌘- the system gives the press to ⌘-.
///
fn kept(keys: &Shortcuts) -> Option<u16> {
    let chord = Chord::new(Mods::PRIMARY.with(Mods::SHIFT), Key::Minus);
    keys.run_of(chord)?;
    let place = keys.layout().place(chord).key;
    let (_, code, _) = crate::keys::PLACES
        .iter()
        .find(|(key, _, _)| *key == place)?;
    u16::try_from(code.to_scancode()?).ok()
}

/// Whether a press is ⇧⌘ alone with the key `kept`.
fn keeps(kept: Option<u16>, code: u16, flags: usize) -> bool {
    kept == Some(code) && flags & (SHIFT | CONTROL | OPTION | COMMAND) == SHIFT | COMMAND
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

/// Whether the clipboard holds what [`clipboard`] reads, asked by its types alone: a reading of what
/// another program copied may have the system ask the person.
pub(crate) fn holds_text() -> bool {
    // SAFETY: as in `clipboard`; the answer is one of the types asked for, or nil.
    unsafe {
        let board: Option<Retained<AnyObject>> =
            msg_send_id![class!(NSPasteboard), generalPasteboard];
        let types = NSArray::from_vec(vec![NSString::from_str("public.utf8-plain-text")]);
        board.is_some_and(|board| {
            let found: Option<Retained<NSString>> =
                msg_send_id![&board, availableTypeFromArray: &*types];
            found.is_some()
        })
    }
}

/// The types of the clipboard a paste in the Report window looks for.
///
const TEXT: &str = "public.utf8-plain-text";
const FILE: &str = "public.file-url";
const TIFF: &str = "public.tiff";
/// A picture's, the best first: the first two go into the report as they are.
const PICTURES: [&str; 3] = ["public.png", "public.jpeg", TIFF];

/// The clipboard; none where the system gives none. On the main thread alone: one object serves
/// the whole process and does not stand two threads.
fn general() -> Option<Retained<NSPasteboard>> {
    // SAFETY: on the main thread, where the event loop runs; the result may be nil.
    unsafe { msg_send_id![class!(NSPasteboard), generalPasteboard] }
}

/// What the clipboard holds, by its types alone.
pub(crate) fn holds() -> Holds {
    general().map_or_else(Holds::default, |board| held(&board))
}

fn held(board: &NSPasteboard) -> Holds {
    // SAFETY: the methods are those AppKit documents, on the thread `board` is used on alone.
    let text =
        unsafe { board.availableTypeFromArray(&NSArray::from_vec(vec![NSString::from_str(TEXT)])) };
    Holds {
        text: text.is_some(),
        picture: held_picture(board).is_some(),
        file: items(board).iter().any(|item| has(item, FILE)),
    }
}

fn items(board: &NSPasteboard) -> Vec<Retained<NSPasteboardItem>> {
    // SAFETY: as in `held`; the result may be nil.
    let items = unsafe { board.pasteboardItems() };
    items.map_or_else(Vec::new, |items| items.to_vec_retained())
}

fn has(item: &NSPasteboardItem, kind: &str) -> bool {
    // SAFETY: as in `held`; the list may be empty.
    let types = unsafe { item.types() };
    types.iter().any(|held| held.to_string() == kind)
}

/// The first item with a picture, and the picture's best type. One beside a file's address does
/// not count: it may be the file's icon.
fn held_picture(board: &NSPasteboard) -> Option<(Retained<NSPasteboardItem>, &'static str)> {
    items(board).into_iter().find_map(|item| {
        let kind = PICTURES.into_iter().find(|kind| has(&item, kind))?;
        (!has(&item, FILE)).then_some((item, kind))
    })
}

/// A picture as the clipboard gave it.
enum Given {
    /// A PNG or a JPEG.
    Whole(Vec<u8>),
    /// A TIFF, to be made a PNG.
    Tiff(Retained<NSData>),
}

/// The picture on the clipboard for the report, told to `came`. The clipboard is read at once, on
/// the main thread, for it does not stand a second one: the window waits for a program that only
/// promised the picture, as it does for a text. A TIFF is made a PNG on a thread of its own.
pub(crate) fn picture(came: impl FnOnce(Result<Vec<u8>, NoPicture>) + Send + 'static) {
    let reading = Instant::now();
    let given = general()
        .ok_or(NoPicture::None)
        .and_then(|board| read(&board));
    let bytes = match &given {
        Ok(Given::Whole(bytes)) => bytes.len(),
        Ok(Given::Tiff(tiff)) => tiff.len(),
        Err(_) => 0,
    };
    tracing::info!(
        read_ms = reading.elapsed().as_secs_f64() * 1000.0,
        bytes,
        none = ?given.as_ref().err(),
        "a picture asked of the clipboard"
    );
    match given {
        Ok(Given::Whole(bytes)) => came(Ok(bytes)),
        Ok(Given::Tiff(tiff)) => {
            std::thread::spawn(move || came(png_of(&tiff)));
        }
        Err(none) => came(Err(none)),
    }
}

/// What the button Paste Picture takes from `board`. A picture's type there with no data is a
/// picture that cannot be read: the system may have asked the person and been refused.
fn read(board: &NSPasteboard) -> Result<Given, NoPicture> {
    match takes(held(board), Asker::Button) {
        Takes::File => Err(NoPicture::File),
        Takes::Text | Takes::Nothing => Err(NoPicture::None),
        Takes::Picture => {
            let (item, kind) = held_picture(board).ok_or(NoPicture::None)?;
            // SAFETY: as in `held`; the result may be nil.
            let data = unsafe { item.dataForType(&NSString::from_str(kind)) };
            let data = data.ok_or(NoPicture::Unread)?;
            Ok(match kind {
                TIFF => Given::Tiff(data),
                _ => Given::Whole(data.bytes().to_vec()),
            })
        }
    }
}

/// The PNG of a TIFF, its first picture; its pixels are counted before any are made.
fn png_of(tiff: &NSData) -> Result<Vec<u8>, NoPicture> {
    autoreleasepool(|_| {
        // SAFETY: the representation is made, used and dropped here, on one thread; each result
        // may be nil.
        unsafe {
            let made = NSBitmapImageRep::imageRepWithData(tiff).ok_or(NoPicture::Unread)?;
            let sides = [made.pixelsWide(), made.pixelsHigh()].map(usize::try_from);
            let [Ok(wide), Ok(high)] = sides else {
                return Err(NoPicture::Unread);
            };
            if wide.saturating_mul(high) > limits::PIXELS {
                return Err(NoPicture::Pixels);
            }
            let kind = NSBitmapImageFileType::PNG;
            let png = made.representationUsingType_properties(kind, &NSDictionary::new());
            Ok(png.ok_or(NoPicture::Unread)?.bytes().to_vec())
        }
    })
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
            let words = undoing().map(|(action, _)| -> Option<Retained<NSString>> {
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

/// Has the system leave the key equivalents of View's items as they are: it
/// puts others in their place under some layouts (macOS 12 and later, `NSMenuItem.h`), and View
/// gives each the character its key types. The system's own items stay the system's.
pub(crate) fn keep_equivalents() {
    /// Of View's items and their submenus: the menu library calls View by its own action.
    fn walk(menu: &AnyObject) {
        // SAFETY: called on the main thread (below) with a live menu; its items are read, each of
        // them live while the menu is, and the setter is sent only to an item that has it.
        unsafe {
            let count: isize = msg_send![menu, numberOfItems];
            for index in 0..count {
                let item: Option<Retained<AnyObject>> = msg_send_id![menu, itemAtIndex: index];
                let Some(item) = item else { continue };
                let submenu: Option<Retained<AnyObject>> = msg_send_id![&item, submenu];
                if let Some(submenu) = submenu {
                    walk(&submenu);
                    continue;
                }
                let action: Option<Sel> = msg_send![&item, action];
                let setter = sel!(setAllowsAutomaticKeyEquivalentLocalization:);
                let has: bool = msg_send![&item, respondsToSelector: setter];
                if has && action == Some(sel!(customAction:)) {
                    let _: () =
                        msg_send![&item, setAllowsAutomaticKeyEquivalentLocalization: false];
                }
            }
        }
    }
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let app = NSApplication::sharedApplication(mtm);
    // SAFETY: on the main thread (`mtm`); a read of the application's own menu, which may be nil.
    let bar: Option<Retained<AnyObject>> = unsafe { msg_send_id![&app, mainMenu] };
    if let Some(bar) = bar {
        walk(&bar);
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;

    use ifpdf_view_commands::problem::NoPicture;
    use ifpdf_view_commands::{Invocation, KEYS_SET, Layout, Registrar, ViewExtension};
    use objc2::{ClassType, msg_send};
    use objc2_app_kit::{NSBitmapImageRep, NSDeviceRGBColorSpace, NSPasteboard, NSPasteboardItem};
    use objc2_foundation::{NSArray, NSString};
    use serde_json::json;

    use super::{
        COMMAND, CONTROL, FILE, Given, OPTION, SHIFT, TIFF, actions, edits, held, keeps, kept, lit,
        png_of, read,
    };
    use crate::clipboard::{Asker, Takes, takes};
    use crate::keys::Edit;
    use crate::shell::Shell;
    use crate::testing::{GERMAN, layout_of};
    use crate::view::tests::Stub;

    /// the view keeps ⇧⌘- from the menu while a command has it, by the key that the layout has
    /// the minus on. Defects: ⇧⌘- left to Zoom Out; ⌘- taken from it; the wrong key kept where the minus
    /// lies elsewhere; no real press kept, for each has more bits than these four.
    #[test]
    fn the_key_kept_from_the_menu() {
        // `kVK_ANSI_Minus` and `kVK_ANSI_Slash` of `HIToolbox/Events.h`, and the bit of Caps Lock.
        let (minus, slash, caps) = (27, 44, 1 << 16);
        let mut registrar = Registrar::new();
        registrar
            .add(&ViewExtension)
            .expect("View's extension registers");
        let mut shell = Shell::new("ifPDF View", registrar, Arc::new(Stub), None, None)
            .expect("the shell starts");
        let window = shell.open_window();
        assert_eq!(kept(shell.session().shortcuts()), None, "the Standard set");
        let run = Invocation {
            id: KEYS_SET.as_str().to_string(),
            settings: json!({ "id": "prepress-editor" }),
        };
        shell.run(window, run);
        for (layout, code) in [
            (Layout::default(), minus),
            (layout_of(GERMAN, GERMAN), slash),
        ] {
            shell.set_layout(layout);
            assert_eq!(kept(shell.session().shortcuts()), Some(code));
        }
        let held = SHIFT | COMMAND;
        for (own, code, flags, keep) in [
            (Some(slash), slash, held, true),
            (Some(slash), slash, held | caps, true),
            (Some(slash), slash, COMMAND, false),
            (Some(slash), slash, held | OPTION, false),
            (Some(slash), slash, held | CONTROL, false),
            (Some(slash), minus, held, false),
            (None, slash, held, false),
        ] {
            let of = format!("{code} with {flags:#x}, {own:?} kept");
            assert_eq!(keeps(own, code, flags), keep, "{of}");
        }
    }

    /// over the help page, no text field in use, Copy and Select All are lit each by its own.
    /// Defects: the two swapped; Cut or Paste lit over a page nobody can change.
    #[test]
    fn the_items_lit_over_the_page() {
        for (page, only) in [
            ([true, false], Edit::Copy),
            ([false, true], Edit::SelectAll),
        ] {
            for (_, edit) in actions() {
                assert_eq!(lit(edit, false, page), edit == only, "{edit:?} of {page:?}");
            }
        }
    }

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

    /// A TIFF on a clipboard of the test's own becomes a PNG of the same pixels; the same TIFF beside
    /// a file's address, where it may be the file's icon, is a file.
    #[test]
    fn a_tiff_becomes_a_png_unless_beside_a_file() {
        let colors: [[u8; 3]; 6] = [
            [255, 0, 0],
            [0, 255, 0],
            [0, 0, 255],
            [255, 255, 0],
            [10, 20, 30],
            [200, 100, 50],
        ];
        // SAFETY: a clipboard of a name of its own, used in this thread alone and given up at the
        // end; the representation has memory of its own of 2 rows of 3 pixels of 3 bytes.
        unsafe {
            let bitmap = NSBitmapImageRep::initWithBitmapDataPlanes_pixelsWide_pixelsHigh_bitsPerSample_samplesPerPixel_hasAlpha_isPlanar_colorSpaceName_bytesPerRow_bitsPerPixel(
                NSBitmapImageRep::alloc(),
                std::ptr::null_mut(),
                3,
                2,
                8,
                3,
                false,
                false,
                NSDeviceRGBColorSpace,
                9,
                24,
            )
            .expect("a bitmap");
            std::slice::from_raw_parts_mut(bitmap.bitmapData(), 18)
                .copy_from_slice(colors.as_flattened());
            let tiff = bitmap.TIFFRepresentation().expect("a TIFF");
            let board = NSPasteboard::pasteboardWithUniqueName();
            for beside in [false, true] {
                let item = NSPasteboardItem::new();
                assert!(item.setData_forType(&tiff, &NSString::from_str(TIFF)));
                if beside {
                    let address = NSString::from_str("file:///tmp/a.png");
                    assert!(item.setString_forType(&address, &NSString::from_str(FILE)));
                }
                board.clearContents();
                let given: bool = msg_send![&board, writeObjects: &*NSArray::from_vec(vec![item])];
                assert!(given, "written");
                if beside {
                    assert_eq!(takes(held(&board), Asker::Key), Takes::File);
                    assert!(matches!(read(&board), Err(NoPicture::File)));
                    continue;
                }
                assert_eq!(takes(held(&board), Asker::Key), Takes::Picture);
                let Ok(Given::Tiff(read)) = read(&board) else {
                    panic!("the TIFF is not read");
                };
                let png = png_of(&read).expect("a PNG");
                let decoder = png::Decoder::new(std::io::Cursor::new(png));
                let mut reader = decoder.read_info().expect("its header");
                let mut made = vec![0; reader.output_buffer_size().expect("its size")];
                let frame = reader.next_frame(&mut made).expect("its pixels");
                assert_eq!((frame.width, frame.height), (3, 2));
                assert_eq!(frame.color_type, png::ColorType::Rgb);
                assert_eq!(made, colors.as_flattened());
            }
            let _: () = msg_send![&board, releaseGlobally];
        }
    }
}
