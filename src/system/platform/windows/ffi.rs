//! Audited RAII wrappers and safe helpers for Win32 / NT / PDH / IP Helper FFI.

use std::ffi::c_void;
use std::mem::size_of;
use std::ptr;

use windows_sys::Wdk::System::SystemInformation::{
    NtQuerySystemInformation, SYSTEM_INFORMATION_CLASS,
};
use windows_sys::Win32::Foundation::{
    CloseHandle, HANDLE, INVALID_HANDLE_VALUE, NTSTATUS, STATUS_INFO_LENGTH_MISMATCH,
};
use windows_sys::Win32::NetworkManagement::IpHelper::FreeMibTable;
use windows_sys::Win32::System::Performance::{
    PDH_CSTATUS_VALID_DATA, PDH_FMT_COUNTERVALUE_ITEM_W, PDH_FMT_DOUBLE, PDH_HCOUNTER, PDH_HQUERY,
    PDH_MORE_DATA, PdhAddEnglishCounterW, PdhCloseQuery, PdhCollectQueryData,
    PdhGetFormattedCounterArrayW, PdhOpenQueryW,
};
use windows_sys::Win32::System::Registry::{HKEY, RRF_RT_REG_SZ, RegCloseKey, RegGetValueW};

/// RAII wrapper around a Win32 `HANDLE` that closes it automatically on `Drop`.
pub struct OwnedHandle(HANDLE);

// SAFETY: Win32 process/token handles are kernel object handles safe to transfer across threads.
unsafe impl Send for OwnedHandle {}

impl OwnedHandle {
    pub fn new(raw: HANDLE) -> Option<Self> {
        if raw.is_null() || raw == INVALID_HANDLE_VALUE {
            None
        } else {
            Some(Self(raw))
        }
    }

    #[inline]
    pub fn raw(&self) -> HANDLE {
        self.0
    }
}

impl Drop for OwnedHandle {
    fn drop(&mut self) {
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// RAII wrapper around a Win32 registry `HKEY`.
pub struct OwnedRegKey(pub HKEY);

impl Drop for OwnedRegKey {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                RegCloseKey(self.0);
            }
        }
    }
}

/// RAII wrapper around an IP Helper MIB table allocated by `GetIfTable2` (freed via `FreeMibTable`).
pub struct OwnedMibTable<T>(*mut T);

impl<T> OwnedMibTable<T> {
    pub fn new(ptr: *mut T) -> Option<Self> {
        if ptr.is_null() { None } else { Some(Self(ptr)) }
    }

    #[inline]
    pub fn as_ptr(&self) -> *const T {
        self.0
    }
}

impl<T> Drop for OwnedMibTable<T> {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                FreeMibTable(self.0.cast());
            }
        }
    }
}

/// RAII wrapper around a Windows PDH (Performance Data Helper) query handle.
pub struct OwnedPdhQuery(PDH_HQUERY);

// SAFETY: Owned exclusively by its collector under a Mutex when polled off-thread.
unsafe impl Send for OwnedPdhQuery {}

impl OwnedPdhQuery {
    pub fn open() -> Option<Self> {
        let mut q: PDH_HQUERY = ptr::null_mut();
        let rc = unsafe { PdhOpenQueryW(ptr::null(), 0, &mut q) };
        if rc == 0 && !q.is_null() {
            Some(Self(q))
        } else {
            None
        }
    }

    pub fn add_english_counter(&self, path: &str) -> Option<PDH_HCOUNTER> {
        let wide = to_wide_null(path);
        let mut counter: PDH_HCOUNTER = ptr::null_mut();
        let rc = unsafe { PdhAddEnglishCounterW(self.0, wide.as_ptr(), 0, &mut counter) };
        if rc == 0 && !counter.is_null() {
            Some(counter)
        } else {
            None
        }
    }

    pub fn collect(&self) -> bool {
        unsafe { PdhCollectQueryData(self.0) == 0 }
    }

    /// Reads all wildcard instances of a PDH counter as `(instance_name, value)` pairs.
    pub(crate) fn read_double_array(counter: PDH_HCOUNTER) -> Vec<(String, f64)> {
        if counter.is_null() {
            return Vec::new();
        }
        let mut buf_size: u32 = 0;
        let mut count: u32 = 0;
        let rc = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut count,
                ptr::null_mut(),
            )
        };
        if rc != PDH_MORE_DATA || buf_size == 0 {
            return Vec::new();
        }

        let mut buf = vec![0u8; buf_size as usize];
        let rc2 = unsafe {
            PdhGetFormattedCounterArrayW(
                counter,
                PDH_FMT_DOUBLE,
                &mut buf_size,
                &mut count,
                buf.as_mut_ptr().cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
            )
        };
        if rc2 != 0 || count == 0 {
            return Vec::new();
        }

        let items_byte_len =
            (count as usize).saturating_mul(size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>());
        if items_byte_len > buf.len() {
            return Vec::new();
        }

        let mut out = Vec::with_capacity(count as usize);
        for idx in 0..(count as usize) {
            let item = unsafe {
                ptr::read_unaligned(
                    buf.as_ptr()
                        .add(idx * size_of::<PDH_FMT_COUNTERVALUE_ITEM_W>())
                        .cast::<PDH_FMT_COUNTERVALUE_ITEM_W>(),
                )
            };
            if item.FmtValue.CStatus != PDH_CSTATUS_VALID_DATA || item.szName.is_null() {
                continue;
            }
            let name = unsafe { wide_ptr_to_string(item.szName) };
            let val = unsafe { item.FmtValue.Anonymous.doubleValue };
            if val.is_finite() {
                out.push((name, val));
            }
        }
        out
    }
}

impl Drop for OwnedPdhQuery {
    fn drop(&mut self) {
        if !self.0.is_null() {
            unsafe {
                PdhCloseQuery(self.0);
            }
        }
    }
}

/// Encodes a Rust `&str` as a NUL-terminated UTF-16 vector for Win32 `*W` APIs.
pub fn to_wide_null(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Converts a NUL-terminated UTF-16 slice to a Rust `String`.
pub fn wide_slice_to_string(slice: &[u16]) -> String {
    let len = slice.iter().position(|&c| c == 0).unwrap_or(slice.len());
    String::from_utf16_lossy(&slice[..len])
}

/// Converts a NUL-terminated `*const u16` pointer to a Rust `String`.
///
/// # Safety
/// `ptr` must point to a valid NUL-terminated UTF-16 string or be null.
pub unsafe fn wide_ptr_to_string(ptr: *const u16) -> String {
    if ptr.is_null() {
        return String::new();
    }
    let mut len = 0usize;
    while len < 32_768 && unsafe { *ptr.add(len) } != 0 {
        len += 1;
    }
    let slice = unsafe { std::slice::from_raw_parts(ptr, len) };
    String::from_utf16_lossy(slice)
}

/// Reads a `REG_SZ` string value from `HKEY_LOCAL_MACHINE` using `RegGetValueW`.
pub(crate) fn reg_read_string(root: HKEY, subkey: &str, value_name: &str) -> Option<String> {
    let sub_w = to_wide_null(subkey);
    let val_w = to_wide_null(value_name);
    let mut size: u32 = 0;
    let rc = unsafe {
        RegGetValueW(
            root,
            sub_w.as_ptr(),
            val_w.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            ptr::null_mut(),
            &mut size,
        )
    };
    if rc != 0 || !(2..=65_536).contains(&size) {
        return None;
    }
    let mut buf = vec![0u16; (size as usize).div_ceil(2)];
    let rc2 = unsafe {
        RegGetValueW(
            root,
            sub_w.as_ptr(),
            val_w.as_ptr(),
            RRF_RT_REG_SZ,
            ptr::null_mut(),
            buf.as_mut_ptr().cast::<c_void>(),
            &mut size,
        )
    };
    if rc2 != 0 {
        return None;
    }
    let s = wide_slice_to_string(&buf).trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// Calls `NtQuerySystemInformation` with dynamic buffer growth into a reusable `Vec<u8>`.
///
/// Intended for variable-length information classes such as `SystemProcessInformation`.
/// Fixed-record-multiple classes like `SystemProcessorPerformanceInformation` require
/// buffers sized to an exact multiple of their element struct and must be queried directly.
pub fn nt_query_system_info(
    class: SYSTEM_INFORMATION_CLASS,
    buf: &mut Vec<u8>,
) -> Result<usize, NTSTATUS> {
    if buf.len() < 64 * 1024 {
        buf.resize(64 * 1024, 0);
    }
    for _ in 0..10 {
        let mut ret_len: u32 = 0;
        let status = unsafe {
            NtQuerySystemInformation(
                class,
                buf.as_mut_ptr().cast::<c_void>(),
                buf.len() as u32,
                &mut ret_len,
            )
        };
        if status == 0 {
            return Ok((ret_len as usize).min(buf.len()));
        }
        if status == STATUS_INFO_LENGTH_MISMATCH {
            let next_len = (ret_len as usize)
                .max(buf.len().saturating_mul(2))
                .saturating_add(32 * 1024)
                .min(64 * 1024 * 1024);
            buf.resize(next_len, 0);
            continue;
        }
        return Err(status);
    }
    Err(STATUS_INFO_LENGTH_MISMATCH)
}
