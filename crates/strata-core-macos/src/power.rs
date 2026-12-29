//! What macOS says and does about sleep: power assertions (`pmset -g
//! assertions` lists them), and whether the screen is locked.

/// What an assertion holds off.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Kind {
    /// The screens going off for want of input, and so the Mac's sleep too.
    Display,
    /// The Mac's sleep, for want of input. The screens may go off.
    Sleep,
}

/// The user's login session.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Session {
    /// Another one after every login. `None`: there is no such session.
    pub id: Option<String>,
    pub locked: bool,
}

/// macOS, or a stand-in for it.
pub trait Power: Send + Sync {
    /// Takes an assertion, which lasts until it is released or the daemon
    /// ends.
    fn take(&self, kind: Kind, why: &str) -> Result<u32, String>;
    fn release(&self, assertion: u32);
    fn session(&self) -> Session;
}

pub struct System;

#[cfg(target_os = "macos")]
mod system {
    use std::ffi::{c_char, c_void, CStr, CString};

    use super::{Kind, Power, Session, System};

    type Ref = *const c_void;

    const UTF8: u32 = 0x0800_0100;
    /// `kIOPMAssertionLevelOn`.
    const ON: u32 = 255;

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFStringCreateWithCString(allocator: Ref, text: *const c_char, encoding: u32) -> Ref;
        fn CFStringGetCString(string: Ref, to: *mut c_char, size: isize, encoding: u32) -> u8;
        fn CFStringGetTypeID() -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFBooleanGetValue(boolean: Ref) -> u8;
        fn CFGetTypeID(value: Ref) -> usize;
        fn CFDictionaryGetValue(dictionary: Ref, key: Ref) -> Ref;
        fn CFRelease(value: Ref);
    }

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        fn IOPMAssertionCreateWithName(kind: Ref, level: u32, name: Ref, id: *mut u32) -> i32;
        fn IOPMAssertionRelease(id: u32) -> i32;
    }

    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSessionCopyCurrentDictionary() -> Ref;
    }

    /// A value to release.
    struct Owned(Ref);

    impl Owned {
        fn string(text: &str) -> Option<Self> {
            let text = CString::new(text).ok()?;
            // SAFETY: `text` ends in a NUL and outlives the call, which
            // copies it.
            let made = unsafe { CFStringCreateWithCString(std::ptr::null(), text.as_ptr(), UTF8) };
            (!made.is_null()).then_some(Self(made))
        }

        /// A dictionary's value, which lives as long as the dictionary.
        fn get(&self, key: &str) -> Option<Ref> {
            let key = Self::string(key)?;
            // SAFETY: only called on a dictionary, whose keys are strings.
            let value = unsafe { CFDictionaryGetValue(self.0, key.0) };
            (!value.is_null()).then_some(value)
        }
    }

    impl Drop for Owned {
        fn drop(&mut self) {
            // SAFETY: owned, and not null.
            unsafe { CFRelease(self.0) }
        }
    }

    fn text(value: Ref) -> Option<String> {
        let mut buffer: [c_char; 128] = [0; 128];
        // SAFETY: `value` is alive, and checked to be a string. The call
        // writes no more than the buffer's size, ending in a NUL.
        unsafe {
            (CFGetTypeID(value) == CFStringGetTypeID()
                && CFStringGetCString(value, buffer.as_mut_ptr(), buffer.len() as isize, UTF8) != 0)
                .then(|| {
                    CStr::from_ptr(buffer.as_ptr())
                        .to_string_lossy()
                        .into_owned()
                })
        }
    }

    impl Power for System {
        fn take(&self, kind: Kind, why: &str) -> Result<u32, String> {
            let kind = Owned::string(match kind {
                Kind::Display => "PreventUserIdleDisplaySleep",
                Kind::Sleep => "PreventUserIdleSystemSleep",
            });
            let (Some(kind), Some(why)) = (kind, Owned::string(why)) else {
                return Err("out of memory".into());
            };
            let mut id = 0;
            // SAFETY: both strings are alive, and `id` is written to.
            match unsafe { IOPMAssertionCreateWithName(kind.0, ON, why.0, &mut id) } {
                0 => Ok(id),
                code => Err(format!("IOKit error {code:#x}")),
            }
        }

        fn release(&self, assertion: u32) {
            // SAFETY: takes a number, and refuses one it does not know.
            let code = unsafe { IOPMAssertionRelease(assertion) };
            if code != 0 {
                tracing::warn!("cannot release a power assertion: IOKit error {code:#x}");
            }
        }

        fn session(&self) -> Session {
            // SAFETY: takes nothing, and gives a dictionary to release or
            // null.
            let session = unsafe { CGSessionCopyCurrentDictionary() };
            if session.is_null() {
                return Session::default();
            }
            let session = Owned(session);
            Session {
                id: session.get("CGSSessionUniqueSessionUUID").and_then(text),
                // Only there while it is.
                locked: session
                    .get("CGSSessionScreenIsLocked")
                    // SAFETY: alive as long as `session`, and checked to be
                    // a boolean.
                    .is_some_and(|value| unsafe {
                        CFGetTypeID(value) != CFBooleanGetTypeID() || CFBooleanGetValue(value) != 0
                    }),
            }
        }
    }
}

/// For the tests, which run on Linux too.
#[cfg(not(target_os = "macos"))]
impl Power for System {
    fn take(&self, _: Kind, _: &str) -> Result<u32, String> {
        Err("not macOS".into())
    }
    fn release(&self, _: u32) {}
    fn session(&self) -> Session {
        Session::default()
    }
}
