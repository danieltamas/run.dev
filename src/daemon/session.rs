//! Drops remembered Cloak unlocks (D12) when the Mac sleeps or the screen locks. Sleep shows as the wall
//! clock jumping ahead of the monotonic clock between two ticks; the lock is the login session's
//! `CGSSessionScreenIsLocked` flag. Both are polled: no Cocoa run loop in the daemon.

use crate::core::process::forget_cloak_unlocks;
use std::time::{Duration, Instant, SystemTime};

const TICK: Duration = Duration::from_secs(2);
/// A tick that took this much longer on the wall clock than on the monotonic one means the Mac slept.
const SLEEP_GAP: Duration = Duration::from_secs(5);

/// Read the lock state once, before the socket opens, so the first start already knows it.
pub fn prime() {
    crate::core::process::SCREEN_LOCKED.store(screen_locked(), std::sync::atomic::Ordering::SeqCst);
}

pub async fn watch() {
    let mut last = (Instant::now(), SystemTime::now());
    let mut was_locked = crate::core::process::SCREEN_LOCKED.load(std::sync::atomic::Ordering::SeqCst);
    loop {
        tokio::time::sleep(TICK).await;
        let now = (Instant::now(), SystemTime::now());
        let monotonic = now.0.duration_since(last.0);
        let wall = now.1.duration_since(last.1).unwrap_or_default();
        if wall > monotonic + SLEEP_GAP {
            forget_cloak_unlocks();
        }
        last = now;
        // The session query goes to WindowServer and can stall; it must never hold an async worker thread.
        let locked = tokio::task::spawn_blocking(screen_locked).await.unwrap_or(true);
        crate::core::process::SCREEN_LOCKED.store(locked, std::sync::atomic::Ordering::SeqCst);
        if locked && !was_locked {
            forget_cloak_unlocks();
        }
        was_locked = locked;
    }
}

#[cfg(target_os = "macos")]
fn screen_locked() -> bool {
    use std::ffi::{c_char, c_void};
    type CFTypeRef = *const c_void;
    const UTF8: u32 = 0x0800_0100;
    #[link(name = "CoreGraphics", kind = "framework")]
    extern "C" {
        fn CGSessionCopyCurrentDictionary() -> CFTypeRef;
    }
    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        fn CFDictionaryGetValue(dict: CFTypeRef, key: CFTypeRef) -> CFTypeRef;
        fn CFStringCreateWithCString(alloc: CFTypeRef, text: *const c_char, encoding: u32) -> CFTypeRef;
        fn CFGetTypeID(value: CFTypeRef) -> usize;
        fn CFBooleanGetTypeID() -> usize;
        fn CFBooleanGetValue(value: CFTypeRef) -> u8;
        fn CFRelease(value: CFTypeRef);
    }
    // SAFETY: Core Foundation calls on objects this function creates and releases; the dictionary value
    // is borrowed (Get rule) and read only while the dictionary is alive.
    unsafe {
        let session = CGSessionCopyCurrentDictionary();
        if session.is_null() {
            // No session to ask: unknown counts as locked (fail closed, S11).
            return true;
        }
        let key = CFStringCreateWithCString(std::ptr::null(), c"CGSSessionScreenIsLocked".as_ptr(), UTF8);
        let value = CFDictionaryGetValue(session, key);
        let locked = !value.is_null() && CFGetTypeID(value) == CFBooleanGetTypeID() && CFBooleanGetValue(value) != 0;
        CFRelease(key);
        CFRelease(session);
        locked
    }
}

/// No portable lock signal: Cloak unlocks are not remembered off macOS (S11, fail closed).
#[cfg(not(target_os = "macos"))]
fn screen_locked() -> bool {
    true
}
