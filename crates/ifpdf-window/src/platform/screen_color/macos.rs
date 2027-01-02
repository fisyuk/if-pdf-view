//! macOS: who converts to a display. The system itself, from the
//! space a window's surface names to the display's own.

use super::Converts;

/// What the system answered of a display.
#[derive(Clone, Copy, Debug, Default)]
pub(super) struct Answer<'a> {
    /// The display's color space has the bytes of a profile.
    pub(super) bytes: bool,
    /// The files of its device in the system's list; none where the list lacks the device.
    pub(super) files: Option<&'a Files>,
}

/// The profiles' files of a display's device.
#[derive(Clone, Debug, Default)]
pub(super) struct Files {
    /// Those it came with, or the system made for it.
    pub(super) factory: Vec<String>,
    /// Those set in their place.
    pub(super) custom: Vec<String>,
}

/// Who converts, and whether nobody chose or measured the profile: none is set, or the factory's own
/// file is, which the system does by itself.
pub(super) fn choice(answer: Answer<'_>) -> (Converts, bool) {
    let converts = match answer.bytes {
        true => Converts::System { hdr: false },
        false => Converts::Unknown,
    };
    let made = answer
        .files
        .is_some_and(|files| (files.custom.iter()).all(|file| files.factory.contains(file)));
    (converts, made)
}

#[cfg(target_os = "macos")]
pub(super) use system::watch;

/// The questions to the system.
#[cfg(target_os = "macos")]
#[allow(unsafe_code)]
mod system {
    use std::ffi::c_void;
    use std::path::Path;
    use std::ptr;

    use objc2::rc::{Retained, autoreleasepool};
    use objc2::runtime::{NSObject, NSObjectProtocol as _};
    use objc2_foundation::{NSData, NSDictionary, NSString, NSURL};

    use super::super::{Reader, ScreenColor, profile};
    use super::{Answer, Files, choice};

    // The declarations of `CFBase.h`, `CGDirectDisplay.h` and `CGColorSpace.h` in the macOS SDK.
    #[link(name = "CoreFoundation", kind = "framework")]
    unsafe extern "C" {
        fn CFRelease(object: *const c_void);
    }
    #[link(name = "CoreGraphics", kind = "framework")]
    unsafe extern "C" {
        fn CGGetActiveDisplayList(most: u32, displays: *mut u32, count: *mut u32) -> i32;
        fn CGDisplayCopyColorSpace(display: u32) -> *const c_void;
        fn CGColorSpaceCopyICCData(space: *const c_void) -> *mut NSData;
    }
    // Those of `ColorSyncDevice.h`: `CFStringRef` and `CFDictionaryRef` are `NSString` and
    // `NSDictionary`, bridged.
    #[link(name = "ColorSync", kind = "framework")]
    unsafe extern "C" {
        static kColorSyncDisplayDeviceClass: &'static NSString;
        static kColorSyncFactoryProfiles: &'static NSString;
        static kColorSyncCustomProfiles: &'static NSString;
        static kColorSyncDeviceProfileURL: &'static NSString;
        fn CGDisplayCreateUUIDFromDisplayID(display: u32) -> *const c_void;
        fn ColorSyncDeviceCopyDeviceInfo(
            class: &NSString,
            device: *const c_void,
        ) -> *mut Dictionary;
    }

    type Dictionary = NSDictionary<NSString, NSObject>;

    /// An object of Core Foundation this owns.
    struct Owned(ptr::NonNull<c_void>);

    impl Owned {
        /// `object`, which a call named by "Copy" or "Create" gave; none where it is null.
        fn new(object: *const c_void) -> Option<Owned> {
            ptr::NonNull::new(object.cast_mut()).map(Owned)
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: the object is owned here alone, and given back once.
            unsafe { CFRelease(self.0.as_ptr()) };
        }
    }

    /// Every display the desktop is on.
    fn ask(language: &str) -> Vec<ScreenColor> {
        // This thread has no pool of the system's.
        autoreleasepool(|_| {
            (displays().into_iter())
                .map(|id| read(id, language))
                .collect()
        })
    }

    /// Asks `reader` for a look when a display gets another color space, and when one comes, goes or
    /// changes. Both are told on the interface's thread; the look is only asked for there. What answers a
    /// look is returned.
    pub(crate) fn watch(reader: &Reader) -> impl FnMut(&str) -> Vec<ScreenColor> + Send + use<> {
        use objc2_app_kit::{
            NSApplicationDidChangeScreenParametersNotification,
            NSScreenColorSpaceDidChangeNotification,
        };
        use objc2_foundation::{NSNotification, NSNotificationCenter};
        // SAFETY: two constants of AppKit.
        let names = unsafe {
            [
                NSScreenColorSpaceDidChangeNotification,
                NSApplicationDidChangeScreenParametersNotification,
            ]
        };
        for name in names {
            let reader = reader.clone();
            let look = block2::RcBlock::new(move |_: ptr::NonNull<NSNotification>| reader.look());
            // SAFETY: the center copies the block, which may be called on any thread, and keeps the
            // observer it returns until it is taken out: never, as the reader lives with the program.
            unsafe {
                NSNotificationCenter::defaultCenter().addObserverForName_object_queue_usingBlock(
                    Some(name),
                    None,
                    None,
                    &look,
                );
            }
        }
        ask
    }

    fn displays() -> Vec<u32> {
        let mut count = 0;
        // SAFETY: no list, only the number of displays is written.
        if unsafe { CGGetActiveDisplayList(0, ptr::null_mut(), &raw mut count) } != 0 {
            return Vec::new();
        }
        let mut displays = vec![0; count as usize];
        // SAFETY: the list has room for `count` numbers, and no more are written.
        let read =
            unsafe { CGGetActiveDisplayList(count, displays.as_mut_ptr(), &raw mut count) } == 0;
        displays.truncate(if read { count as usize } else { 0 });
        displays
    }

    fn read(display: u32, language: &str) -> ScreenColor {
        let bytes = bytes(display);
        let files = files(display);
        let (converts, made) = choice(Answer {
            bytes: bytes.is_some(),
            files: files.as_ref(),
        });
        let file = files.as_ref().and_then(name);
        let profile = bytes.map(|bytes| profile(bytes, language, file.as_deref(), made));
        ScreenColor::new(display.to_string(), converts, profile)
    }

    /// The profile of the display's color space.
    fn bytes(display: u32) -> Option<Vec<u8>> {
        // SAFETY: any number of a display is taken, null given for none.
        let space = Owned::new(unsafe { CGDisplayCopyColorSpace(display) })?;
        // SAFETY: a color space owned above; the data is this call's to give back, null for none.
        let data = unsafe { Retained::from_raw(CGColorSpaceCopyICCData(space.0.as_ptr())) }?;
        Some(data.bytes().to_vec())
    }

    /// The files of the display's device in the system's list.
    fn files(display: u32) -> Option<Files> {
        // SAFETY: any number of a display is taken, null given for none.
        let device = Owned::new(unsafe { CGDisplayCreateUUIDFromDisplayID(display) })?;
        // SAFETY: a constant of ColorSync and an identifier owned above; the dictionary is this call's
        // to give back, null where the list lacks the device.
        let told = unsafe {
            let class = kColorSyncDisplayDeviceClass;
            Retained::from_raw(ColorSyncDeviceCopyDeviceInfo(class, device.0.as_ptr()))
        }?;
        let list = |key: &NSString| -> Vec<String> {
            let list = told.get(key).and_then(dictionary);
            list.map_or_else(Vec::new, |list| {
                list.values_vec().into_iter().filter_map(file).collect()
            })
        };
        // SAFETY: two constants of ColorSync.
        let (factory, custom) = unsafe { (kColorSyncFactoryProfiles, kColorSyncCustomProfiles) };
        Some(Files {
            factory: list(factory),
            custom: list(custom),
        })
    }

    fn dictionary(object: &NSObject) -> Option<&Dictionary> {
        // SAFETY: the class is asked first; the keys of ColorSync's dictionaries are strings.
        (object.is_kind_of::<NSDictionary>())
            .then(|| unsafe { &*ptr::from_ref(object).cast::<Dictionary>() })
    }

    /// The path of the profile an entry of the lists names: a custom one is its address, a factory one
    /// a dictionary with it. None for a profile unset and for the other entries of the lists.
    fn file(entry: &NSObject) -> Option<String> {
        // SAFETY: a constant of ColorSync.
        let key = unsafe { kColorSyncDeviceProfileURL };
        let entry = match dictionary(entry) {
            Some(entry) => entry.get(key)?,
            None => entry,
        };
        // SAFETY: the class is asked first; `path` is a property read on any thread.
        let path = (entry.is_kind_of::<NSURL>())
            .then(|| unsafe { (*ptr::from_ref(entry).cast::<NSURL>()).path() })??;
        Some(path.to_string())
    }

    /// The name of the file of the display's profile, where there is one file alone it can be.
    fn name(files: &Files) -> Option<String> {
        let (([file], _) | ([], [file])) = (files.custom.as_slice(), files.factory.as_slice())
        else {
            return None;
        };
        let stem = Path::new(file).file_stem()?;
        Some(stem.to_string_lossy().into_owned())
    }
}
