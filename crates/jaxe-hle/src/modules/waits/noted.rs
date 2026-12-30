//! The title's calls into Windows that wait, and those that end a wait, noted for a long frame
//! (`jaxe_gpu::titlewaits`). Only with `JAXE_FRAME_TRACE=<ms>` is the title bound to these.
//!
//! Each calls Windows' own with what it was given and gives back what that gave, the thread's last
//! error too. A lock that is free is taken with one try and nothing noted: as many are taken in a
//! frame as there are draws. (Windows' own functions begin with the same try.)
#![allow(non_snake_case)]

use std::ffi::c_void;

use jaxe_gpu::titlewaits::{Kind, releasing, waits};
use windows_sys::Win32::Foundation::{HANDLE, WAIT_TIMEOUT};
use windows_sys::Win32::System::Threading::{self as host, CONDITION_VARIABLE, CRITICAL_SECTION, SRWLOCK};

use crate::{HleExport, hle_export};

/// A wait of up to `ms` for `key`; one that only asks is no wait.
fn object(kind: Kind, key: usize, ms: u32, call: impl FnOnce() -> u32) -> u32 {
    if ms == 0 {
        return call();
    }
    let mut noted = waits(kind, key);
    let result = call();
    noted.timed_out(result == WAIT_TIMEOUT);
    result
}

extern "system" fn WaitForSingleObject(handle: HANDLE, ms: u32) -> u32 {
    object(Kind::Object, handle as usize, ms, || super::WaitForSingleObject(handle, ms))
}

extern "system" fn WaitForSingleObjectEx(handle: HANDLE, ms: u32, alertable: i32) -> u32 {
    object(Kind::Object, handle as usize, ms, || super::WaitForSingleObjectEx(handle, ms, alertable))
}

/// (Who ends a wait for one of several is told only where it is for a single one.)
fn single(count: u32, handles: *const HANDLE) -> usize {
    // SAFETY: the title's array, of so many handles.
    if count == 1 && !handles.is_null() { unsafe { handles.read() as usize } } else { 0 }
}

extern "system" fn WaitForMultipleObjects(count: u32, handles: *const HANDLE, all: i32, ms: u32) -> u32 {
    // SAFETY: as called.
    object(Kind::Objects, single(count, handles), ms, || unsafe { host::WaitForMultipleObjects(count, handles, all, ms) })
}

extern "system" fn WaitForMultipleObjectsEx(count: u32, handles: *const HANDLE, all: i32, ms: u32, alertable: i32) -> u32 {
    object(Kind::Objects, single(count, handles), ms, || {
        // SAFETY: as called.
        unsafe { host::WaitForMultipleObjectsEx(count, handles, all, ms, alertable) }
    })
}

extern "system" fn SleepEx(ms: u32, alertable: i32) -> u32 {
    // SAFETY: as called.
    object(Kind::Sleep, 0, ms, || unsafe { host::SleepEx(ms, alertable) })
}

extern "system" fn SetEvent(event: HANDLE) -> i32 {
    releasing(event as usize);
    // SAFETY: as called.
    unsafe { host::SetEvent(event) }
}

extern "system" fn ReleaseSemaphore(semaphore: HANDLE, count: i32, before: *mut i32) -> i32 {
    releasing(semaphore as usize);
    #[cfg(feature = "diagnostics")]
    return super::handoff::ReleaseSemaphore(semaphore, count, before);
    // SAFETY: as called.
    #[cfg(not(feature = "diagnostics"))]
    unsafe {
        host::ReleaseSemaphore(semaphore, count, before)
    }
}

extern "system" fn SleepConditionVariableSRW(at: *mut CONDITION_VARIABLE, lock: *mut SRWLOCK, ms: u32, flags: u32) -> i32 {
    let mut noted = waits(Kind::Condition, if ms == 0 { 0 } else { at as usize });
    // SAFETY: as called.
    let woken = unsafe { host::SleepConditionVariableSRW(at, lock, ms, flags) };
    noted.timed_out(woken == 0);
    woken
}

extern "system" fn SleepConditionVariableCS(at: *mut CONDITION_VARIABLE, section: *mut CRITICAL_SECTION, ms: u32) -> i32 {
    let mut noted = waits(Kind::Condition, if ms == 0 { 0 } else { at as usize });
    // SAFETY: as called.
    let woken = unsafe { host::SleepConditionVariableCS(at, section, ms) };
    noted.timed_out(woken == 0);
    woken
}

extern "system" fn WakeConditionVariable(at: *mut CONDITION_VARIABLE) {
    releasing(at as usize);
    // SAFETY: as called.
    unsafe { host::WakeConditionVariable(at) }
}

extern "system" fn WakeAllConditionVariable(at: *mut CONDITION_VARIABLE) {
    releasing(at as usize);
    // SAFETY: as called.
    unsafe { host::WakeAllConditionVariable(at) }
}

extern "system" fn WaitOnAddress(at: *const c_void, was: *const c_void, size: usize, ms: u32) -> i32 {
    let mut noted = waits(Kind::Address, if ms == 0 { 0 } else { at as usize });
    // SAFETY: as called.
    let woken = unsafe { host::WaitOnAddress(at, was, size, ms) };
    noted.timed_out(woken == 0);
    woken
}

extern "system" fn WakeByAddressSingle(at: *const c_void) {
    releasing(at as usize);
    // SAFETY: as called.
    unsafe { host::WakeByAddressSingle(at) }
}

extern "system" fn WakeByAddressAll(at: *const c_void) {
    releasing(at as usize);
    // SAFETY: as called.
    unsafe { host::WakeByAddressAll(at) }
}

extern "system" fn EnterCriticalSection(section: *mut CRITICAL_SECTION) {
    // SAFETY: as called.
    unsafe {
        if host::TryEnterCriticalSection(section) == 0 {
            let _noted = waits(Kind::CriticalSection, 0);
            host::EnterCriticalSection(section);
        }
    }
}

extern "system" fn AcquireSRWLockExclusive(lock: *mut SRWLOCK) {
    // SAFETY: as called.
    unsafe {
        if !host::TryAcquireSRWLockExclusive(lock) {
            let _noted = waits(Kind::Lock, 0);
            host::AcquireSRWLockExclusive(lock);
        }
    }
}

extern "system" fn AcquireSRWLockShared(lock: *mut SRWLOCK) {
    // SAFETY: as called.
    unsafe {
        if !host::TryAcquireSRWLockShared(lock) {
            let _noted = waits(Kind::Lock, 0);
            host::AcquireSRWLockShared(lock);
        }
    }
}

pub(super) fn exports() -> Vec<HleExport> {
    vec![
        hle_export!(WaitForSingleObject),
        hle_export!(WaitForSingleObjectEx),
        hle_export!(WaitForMultipleObjects),
        hle_export!(WaitForMultipleObjectsEx),
        hle_export!(SleepEx),
        hle_export!(SetEvent),
        hle_export!(ReleaseSemaphore),
        hle_export!(SleepConditionVariableSRW),
        hle_export!(SleepConditionVariableCS),
        hle_export!(WakeConditionVariable),
        hle_export!(WakeAllConditionVariable),
        hle_export!(WaitOnAddress),
        hle_export!(WakeByAddressSingle),
        hle_export!(WakeByAddressAll),
        hle_export!(EnterCriticalSection),
        hle_export!(AcquireSRWLockExclusive),
        hle_export!(AcquireSRWLockShared),
    ]
}

#[cfg(test)]
mod tests;
