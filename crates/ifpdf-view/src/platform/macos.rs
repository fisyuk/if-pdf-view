//! "Open with" on macOS: winit 0.30.13 has no event for
//! `application:openURLs:`, so the method is added to winit's application
//! delegate class and the delegate is set again with the same object, since whether AppKit looks
//! again for a method added after the delegate was set is not documented. Measured: AppKit calls
//! it, at launch and in a running process. The paths go to the event loop by
//! its proxy.

#![allow(unsafe_code)]

use std::ffi::{CStr, c_char};
use std::path::PathBuf;
use std::sync::{Mutex, OnceLock};

use masonry_winit::app::{EventLoopProxy, WindowId};
use objc2::rc::Retained;
use objc2::runtime::{AnyObject, Bool, ProtocolObject, Sel};
use objc2::{ffi, sel};
use objc2_app_kit::{NSApplication, NSApplicationDelegate};
use objc2_foundation::{MainThreadMarker, NSArray, NSURL};

use crate::app::{Signal, send};
use crate::shell::OpenFrom;
use crate::shell::groups::Came;

/// Where the paths go: the event loop's proxy and the window they open in.
static TARGET: OnceLock<Mutex<(EventLoopProxy, WindowId)>> = OnceLock::new();

/// The type encoding of `- (void)application:(NSApplication *)app openURLs:(NSArray *)urls`.
const TYPES: &CStr = c"v@:@@";

/// Adds `application:openURLs:` to winit's delegate; call after the event loop is built (winit
/// sets its delegate then) and before it runs.
pub(crate) fn install(proxy: EventLoopProxy, window: WindowId) {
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
    let imp: unsafe extern "C" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>) = open_urls;
    // SAFETY: `class` is winit's delegate class, registered with the runtime; the function's
    // signature is the one `TYPES` encodes (an object, the selector, two objects, no result);
    // the transmute only erases the signature into the runtime's `IMP`, as the runtime expects.
    let added = unsafe {
        ffi::class_addMethod(
            class.cast_mut(),
            sel!(application:openURLs:).as_ptr(),
            Some(std::mem::transmute::<
                unsafe extern "C" fn(&AnyObject, Sel, &AnyObject, &NSArray<NSURL>),
                unsafe extern "C" fn(),
            >(imp)),
            TYPES.as_ptr().cast::<c_char>(),
        )
    };
    if Bool::from_raw(added).as_bool() {
        let delegate: Retained<ProtocolObject<dyn NSApplicationDelegate>> = delegate;
        // The same object winit set, which lives as long as the application (winit keeps it),
        // set again so AppKit reads its methods anew.
        app.setDelegate(Some(&delegate));
    } else {
        tracing::warn!("\"open with\" is not installed: the delegate already has the method");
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
