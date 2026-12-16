//! Audited low-level macOS FFI wrappers (Mach, IOKit, CoreFoundation, CoreGraphics, libproc).
//!
//! Every kernel/framework handle is wrapped in an RAII guard (`MachPort`, `CfRef`, `IoObject`)
//! so early returns never leak Mach ports, IOKit services, or CoreFoundation objects.
//! Struct layouts and constants are verified at compile time against `libc`.

#![allow(non_camel_case_types, non_upper_case_globals)]

use std::collections::HashSet;
use std::ffi::{CStr, c_char, c_int, c_void};
use std::mem::{MaybeUninit, offset_of, size_of};
use std::sync::OnceLock;

pub type kern_return_t = c_int;
pub type mach_port_t = u32;
pub type natural_t = u32;
pub type integer_t = c_int;
pub type io_object_t = mach_port_t;
pub type CFTypeRef = *const c_void;
pub type CFIndex = isize;

pub const KERN_SUCCESS: kern_return_t = 0;
pub const PROCESSOR_CPU_LOAD_INFO: c_int = 2;
pub const HOST_VM_INFO64: c_int = 4;
pub const PROCESSOR_SET_LOAD_INFO: c_int = 4;

pub const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
pub const K_CF_NUMBER_SINT64_TYPE: CFIndex = 4;
pub const K_CF_NUMBER_FLOAT64_TYPE: CFIndex = 6;
pub const SEARCH_PARENTS: u32 = 0x1 | 0x2; // kIORegistryIterateRecursively | kIORegistryIterateParents

/// `p_flag` bit indicating a process running under Rosetta 2 translation.
pub const P_TRANSLATED: i32 = 0x0002_0000;

/// `struct vm_statistics64` up to `HOST_VM_INFO64_REV1` (`<mach/vm_statistics.h>`).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct vm_statistics64 {
    pub free_count: natural_t,
    pub active_count: natural_t,
    pub inactive_count: natural_t,
    pub wire_count: natural_t,
    pub zero_fill_count: u64,
    pub reactivations: u64,
    pub pageins: u64,
    pub pageouts: u64,
    pub faults: u64,
    pub cow_faults: u64,
    pub lookups: u64,
    pub hits: u64,
    pub purges: u64,
    pub purgeable_count: natural_t,
    pub speculative_count: natural_t,
    pub decompressions: u64,
    pub compressions: u64,
    pub swapins: u64,
    pub swapouts: u64,
    pub compressor_page_count: natural_t,
    pub throttled_count: natural_t,
    pub external_page_count: natural_t,
    pub internal_page_count: natural_t,
    pub total_uncompressed_pages_in_compressor: u64,
}

pub const HOST_VM_INFO64_REV1_COUNT: u32 =
    (size_of::<vm_statistics64>() / size_of::<integer_t>()) as u32;

/// `struct processor_set_load_info` (`<mach/processor_info.h>`).
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct processor_set_load_info {
    pub task_count: c_int,
    pub thread_count: c_int,
    pub load_average: integer_t,
    pub mach_factor: integer_t,
}

pub const PROCESSOR_SET_LOAD_INFO_COUNT: u32 =
    (size_of::<processor_set_load_info>() / size_of::<natural_t>()) as u32;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct MachTimebaseInfo {
    pub numer: u32,
    pub denom: u32,
}

unsafe extern "C" {
    pub static mach_task_self_: mach_port_t;
    /// Kernel page size: 16 KiB on Apple Silicon, 4 KiB on Intel (also under Rosetta).
    pub static vm_kernel_page_size: usize;

    pub fn mach_host_self() -> mach_port_t;
    pub fn mach_port_deallocate(task: mach_port_t, name: mach_port_t) -> kern_return_t;
    pub fn mach_timebase_info(info: *mut MachTimebaseInfo) -> kern_return_t;
    pub fn host_processor_info(
        host: mach_port_t,
        flavor: c_int,
        out_count: *mut natural_t,
        out_info: *mut *mut integer_t,
        out_info_cnt: *mut u32,
    ) -> kern_return_t;
    pub fn host_statistics64(
        host: mach_port_t,
        flavor: c_int,
        info: *mut integer_t,
        count: *mut u32,
    ) -> kern_return_t;
    pub fn vm_deallocate(task: mach_port_t, address: usize, size: usize) -> kern_return_t;
    pub fn processor_set_default(host: mach_port_t, out: *mut mach_port_t) -> kern_return_t;
    pub fn processor_set_statistics(
        pset: mach_port_t,
        flavor: c_int,
        info: *mut integer_t,
        count: *mut u32,
    ) -> kern_return_t;
    pub fn getloadavg(loadavg: *mut f64, nelem: c_int) -> c_int;
}

#[link(name = "CoreFoundation", kind = "framework")]
unsafe extern "C" {
    pub fn CFRelease(cf: CFTypeRef);
    pub fn CFGetTypeID(cf: CFTypeRef) -> usize;
    pub fn CFDictionaryGetTypeID() -> usize;
    pub fn CFNumberGetTypeID() -> usize;
    pub fn CFStringGetTypeID() -> usize;
    pub fn CFBooleanGetTypeID() -> usize;
    pub fn CFDataGetTypeID() -> usize;
    pub fn CFArrayGetCount(array: CFTypeRef) -> CFIndex;
    pub fn CFArrayGetValueAtIndex(array: CFTypeRef, idx: CFIndex) -> CFTypeRef;
    pub fn CFBooleanGetValue(boolean: CFTypeRef) -> u8;
    pub fn CFDataGetLength(data: CFTypeRef) -> CFIndex;
    pub fn CFDataGetBytePtr(data: CFTypeRef) -> *const u8;
    pub fn CFStringGetCString(
        string: CFTypeRef,
        buffer: *mut c_char,
        size: CFIndex,
        encoding: u32,
    ) -> u8;
    pub fn CFDictionaryGetValue(dict: CFTypeRef, key: *const c_void) -> *const c_void;
    pub fn CFNumberGetValue(number: CFTypeRef, the_type: CFIndex, value_ptr: *mut c_void) -> u8;
    pub fn CFStringCreateWithCString(
        alloc: CFTypeRef,
        c_str: *const c_char,
        encoding: u32,
    ) -> CFTypeRef;
}

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    pub fn IOServiceMatching(name: *const c_char) -> CFTypeRef;
    pub fn IOServiceGetMatchingServices(
        main_port: mach_port_t,
        matching: CFTypeRef,
        existing: *mut io_object_t,
    ) -> kern_return_t;
    pub fn IOIteratorNext(iterator: io_object_t) -> io_object_t;
    pub fn IOObjectRelease(object: io_object_t) -> kern_return_t;
    pub fn IORegistryEntryCreateCFProperty(
        entry: io_object_t,
        key: CFTypeRef,
        allocator: CFTypeRef,
        options: u32,
    ) -> CFTypeRef;
    pub fn IORegistryEntryGetRegistryEntryID(
        entry: io_object_t,
        entry_id: *mut u64,
    ) -> kern_return_t;
    pub fn IORegistryEntryGetName(entry: io_object_t, name: *mut c_char) -> kern_return_t;
    pub fn IORegistryEntrySearchCFProperty(
        entry: io_object_t,
        plane: *const c_char,
        key: CFTypeRef,
        allocator: CFTypeRef,
        options: u32,
    ) -> CFTypeRef;
    pub fn IOPMGetThermalWarningLevel(thermal_level: *mut u32) -> kern_return_t;
}

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    fn CGWindowListCopyWindowInfo(option: u32, relative_to: u32) -> CFTypeRef;
    static kCGWindowOwnerPID: CFTypeRef;
    static kCGWindowLayer: CFTypeRef;
    static kCGWindowAlpha: CFTypeRef;
}

// Compile-time ABI layout checks against libc.
const _: () = {
    assert!(size_of::<libc::proc_bsdshortinfo>() == 64);
    assert!(size_of::<libc::proc_bsdinfo>() == 136);
    assert!(size_of::<libc::proc_taskinfo>() == 96);
    assert!(size_of::<libc::proc_taskallinfo>() == 232);
    assert!(size_of::<libc::rusage_info_v4>() == 296);
    assert!(size_of::<libc::proc_fdinfo>() == 8);
    assert!(size_of::<vm_statistics64>() == 152 && HOST_VM_INFO64_REV1_COUNT == 38);
    assert!(
        offset_of!(vm_statistics64, purgeable_count)
            == offset_of!(libc::vm_statistics64, purgeable_count)
    );
    assert!(
        offset_of!(vm_statistics64, compressor_page_count)
            == offset_of!(libc::vm_statistics64, compressor_page_count)
    );
    assert!(
        offset_of!(vm_statistics64, internal_page_count)
            == offset_of!(libc::vm_statistics64, internal_page_count)
    );
    assert!(size_of::<processor_set_load_info>() == size_of::<libc::processor_set_load_info>());
    assert!(PROCESSOR_CPU_LOAD_INFO == libc::PROCESSOR_CPU_LOAD_INFO);
    assert!(HOST_VM_INFO64 == libc::HOST_VM_INFO64);
    assert!(size_of::<libc::processor_cpu_load_info>() == 4 * size_of::<integer_t>());
    assert!(size_of::<libc::xsw_usage>() == 32);
    assert!(size_of::<libc::timeval>() == 16);
    assert!(size_of::<libc::if_msghdr2>() == 160);
};

#[inline]
pub fn task_self() -> mach_port_t {
    // SAFETY: initialized by libSystem before main and immutable.
    unsafe { mach_task_self_ }
}

#[inline]
pub fn kernel_page_size() -> u64 {
    // SAFETY: initialized by libSystem before main.
    let ps = unsafe { vm_kernel_page_size as u64 };
    if ps == 0 { 4096 } else { ps }
}

/// Returns `(numer, denom)` to convert Mach absolute time ticks into nanoseconds.
pub fn mach_timebase() -> (u32, u32) {
    static TB: OnceLock<(u32, u32)> = OnceLock::new();
    *TB.get_or_init(|| {
        let mut info = MachTimebaseInfo::default();
        // SAFETY: `info` is valid for writes.
        let ok = unsafe { mach_timebase_info(&mut info) } == KERN_SUCCESS
            && info.numer > 0
            && info.denom > 0;
        if ok { (info.numer, info.denom) } else { (1, 1) }
    })
}

/// Converts Mach absolute time ticks into nanoseconds using `mach_timebase_info`.
#[inline]
pub fn mach_ticks_to_ns(ticks: u64, numer: u32, denom: u32) -> u64 {
    let ns = (ticks as u128).saturating_mul(numer.max(1) as u128) / (denom.max(1) as u128);
    ns.min(u64::MAX as u128) as u64
}

/// Owned Mach port send right; deallocated on drop.
pub struct MachPort(pub mach_port_t);

impl MachPort {
    pub fn host_self() -> Self {
        // SAFETY: returns a new send right to the host port.
        Self(unsafe { mach_host_self() })
    }
}

impl Drop for MachPort {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: we own one user reference to `self.0`.
            unsafe { mach_port_deallocate(task_self(), self.0) };
        }
    }
}

/// Owned IOKit object handle; released on drop.
pub struct IoObject(pub io_object_t);

impl Drop for IoObject {
    fn drop(&mut self) {
        if self.0 != 0 {
            // SAFETY: we own one retain count on `self.0`.
            unsafe { IOObjectRelease(self.0) };
        }
    }
}

/// Owned (+1) CoreFoundation object; released on drop.
pub struct CfRef(pub CFTypeRef);

// SAFETY: only immutable CF objects (strings, copied dictionaries/values) are stored,
// and CF retain/release is thread-safe.
unsafe impl Send for CfRef {}
unsafe impl Sync for CfRef {}

impl CfRef {
    pub fn string(s: &CStr) -> Self {
        // SAFETY: `s` is NUL-terminated.
        Self(unsafe {
            CFStringCreateWithCString(std::ptr::null(), s.as_ptr(), K_CF_STRING_ENCODING_UTF8)
        })
    }

    pub fn as_i64(&self) -> Option<i64> {
        if self.0.is_null() {
            return None;
        }
        unsafe {
            if CFGetTypeID(self.0) != CFNumberGetTypeID() {
                return None;
            }
            let mut out = 0i64;
            CFNumberGetValue(
                self.0,
                K_CF_NUMBER_SINT64_TYPE,
                (&mut out as *mut i64).cast(),
            );
            Some(out)
        }
    }

    pub fn as_f64(&self) -> Option<f64> {
        if self.0.is_null() {
            return None;
        }
        unsafe {
            if CFGetTypeID(self.0) != CFNumberGetTypeID() {
                return None;
            }
            let mut out = 0f64;
            CFNumberGetValue(
                self.0,
                K_CF_NUMBER_FLOAT64_TYPE,
                (&mut out as *mut f64).cast(),
            );
            out.is_finite().then_some(out)
        }
    }

    pub fn as_bool(&self) -> Option<bool> {
        if self.0.is_null() {
            return None;
        }
        unsafe {
            if CFGetTypeID(self.0) == CFBooleanGetTypeID() {
                Some(CFBooleanGetValue(self.0) != 0)
            } else if CFGetTypeID(self.0) == CFNumberGetTypeID() {
                self.as_i64().map(|v| v != 0)
            } else {
                None
            }
        }
    }

    pub fn as_string(&self) -> Option<String> {
        if self.0.is_null() {
            return None;
        }
        unsafe {
            let tid = CFGetTypeID(self.0);
            if tid == CFStringGetTypeID() {
                let mut buf = [0 as c_char; 512];
                if CFStringGetCString(
                    self.0,
                    buf.as_mut_ptr(),
                    buf.len() as CFIndex,
                    K_CF_STRING_ENCODING_UTF8,
                ) == 0
                {
                    return None;
                }
                return Some(CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned());
            }
            if tid == CFDataGetTypeID() {
                let len = CFDataGetLength(self.0);
                if len <= 0 {
                    return None;
                }
                let ptr = CFDataGetBytePtr(self.0);
                if ptr.is_null() {
                    return None;
                }
                let bytes = std::slice::from_raw_parts(ptr, len as usize);
                let trimmed = bytes.split(|&b| b == 0).next().unwrap_or(bytes);
                return Some(String::from_utf8_lossy(trimmed).into_owned());
            }
            None
        }
    }

    pub fn dict_i64(&self, key: &CfRef) -> Option<i64> {
        if self.0.is_null() || key.0.is_null() {
            return None;
        }
        unsafe {
            if CFGetTypeID(self.0) != CFDictionaryGetTypeID() {
                return None;
            }
            let v = CFDictionaryGetValue(self.0, key.0);
            if v.is_null() || CFGetTypeID(v) != CFNumberGetTypeID() {
                return None;
            }
            let mut out = 0i64;
            CFNumberGetValue(v, K_CF_NUMBER_SINT64_TYPE, (&mut out as *mut i64).cast());
            Some(out)
        }
    }

    pub fn dict_f64(&self, key: &CfRef) -> Option<f64> {
        if self.0.is_null() || key.0.is_null() {
            return None;
        }
        unsafe {
            if CFGetTypeID(self.0) != CFDictionaryGetTypeID() {
                return None;
            }
            let v = CFDictionaryGetValue(self.0, key.0);
            if v.is_null() || CFGetTypeID(v) != CFNumberGetTypeID() {
                return None;
            }
            let mut out = 0f64;
            CFNumberGetValue(v, K_CF_NUMBER_FLOAT64_TYPE, (&mut out as *mut f64).cast());
            out.is_finite().then_some(out)
        }
    }

    pub fn dict_string(&self, key: &CfRef) -> Option<String> {
        if self.0.is_null() || key.0.is_null() {
            return None;
        }
        unsafe {
            if CFGetTypeID(self.0) != CFDictionaryGetTypeID() {
                return None;
            }
            let v = CFDictionaryGetValue(self.0, key.0);
            if v.is_null() || CFGetTypeID(v) != CFStringGetTypeID() {
                return None;
            }
            let mut buf = [0 as c_char; 256];
            if CFStringGetCString(
                v,
                buf.as_mut_ptr(),
                buf.len() as CFIndex,
                K_CF_STRING_ENCODING_UTF8,
            ) == 0
            {
                return None;
            }
            Some(CStr::from_ptr(buf.as_ptr()).to_string_lossy().into_owned())
        }
    }
}

impl Drop for CfRef {
    fn drop(&mut self) {
        if !self.0.is_null() {
            // SAFETY: we own one retain count.
            unsafe { CFRelease(self.0) };
        }
    }
}

/// Iterates over every IOKit service matching `class`, safely releasing each entry and the iterator.
pub fn each_io_service(class: &CStr, mut f: impl FnMut(io_object_t)) -> bool {
    unsafe {
        let matching = IOServiceMatching(class.as_ptr());
        if matching.is_null() {
            return false;
        }
        let mut iter_raw: io_object_t = 0;
        // IOServiceGetMatchingServices consumes one reference to `matching`.
        if IOServiceGetMatchingServices(0, matching, &mut iter_raw) != KERN_SUCCESS {
            return false;
        }
        let iter = IoObject(iter_raw);
        loop {
            let raw = IOIteratorNext(iter.0);
            if raw == 0 {
                break;
            }
            let svc = IoObject(raw);
            f(svc.0);
        }
    }
    true
}

pub fn io_property(svc: io_object_t, key: &CfRef) -> Option<CfRef> {
    if key.0.is_null() {
        return None;
    }
    let v = unsafe { IORegistryEntryCreateCFProperty(svc, key.0, std::ptr::null(), 0) };
    (!v.is_null()).then_some(CfRef(v))
}

pub fn io_parent_property(svc: io_object_t, key: &CfRef) -> Option<CfRef> {
    if key.0.is_null() {
        return None;
    }
    let v = unsafe {
        IORegistryEntrySearchCFProperty(
            svc,
            c"IOService".as_ptr(),
            key.0,
            std::ptr::null(),
            SEARCH_PARENTS,
        )
    };
    (!v.is_null()).then_some(CfRef(v))
}

/// Safely converts a kernel-filled fixed `c_char` buffer into a Rust `String` without
/// assuming the kernel wrote a trailing NUL byte within the buffer.
pub(crate) fn c_buf_to_string(buf: &[c_char]) -> String {
    let bytes: &[u8] = unsafe { std::slice::from_raw_parts(buf.as_ptr().cast::<u8>(), buf.len()) };
    let end = bytes.iter().position(|&b| b == 0).unwrap_or(bytes.len());
    String::from_utf8_lossy(&bytes[..end]).into_owned()
}

pub fn io_entry_name(svc: io_object_t) -> Option<String> {
    let mut buf = [0 as c_char; 128];
    let rc = unsafe { IORegistryEntryGetName(svc, buf.as_mut_ptr()) };
    (rc == KERN_SUCCESS).then(|| c_buf_to_string(&buf))
}

fn sysctl_into(name: &CStr, buf: *mut c_void, len: usize) -> Option<usize> {
    let mut n = len;
    let r = unsafe { libc::sysctlbyname(name.as_ptr(), buf, &mut n, std::ptr::null_mut(), 0) };
    (r == 0).then_some(n)
}

pub fn sysctl_bytes(name: &CStr) -> Option<Vec<u8>> {
    let len = sysctl_into(name, std::ptr::null_mut(), 0)?;
    if len == 0 {
        return Some(Vec::new());
    }
    let mut buf = vec![0u8; len];
    let n = sysctl_into(name, buf.as_mut_ptr().cast(), len)?;
    buf.truncate(n);
    Some(buf)
}

pub fn sysctl_string(name: &CStr) -> Option<String> {
    let bytes = sysctl_bytes(name)?;
    let trimmed = bytes.split(|&b| b == 0).next().unwrap_or(&bytes);
    let s = String::from_utf8_lossy(trimmed).trim().to_string();
    (!s.is_empty()).then_some(s)
}

pub fn sysctl_val<T: Copy>(name: &CStr) -> Option<T> {
    let mut v = MaybeUninit::<T>::zeroed();
    let n = sysctl_into(name, v.as_mut_ptr().cast(), size_of::<T>())?;
    (n == size_of::<T>()).then(|| unsafe { v.assume_init() })
}

pub fn sysctl_int(name: &CStr) -> Option<i64> {
    let bytes = sysctl_bytes(name)?;
    match bytes.len() {
        4 => Some(i32::from_ne_bytes(bytes.try_into().ok()?) as i64),
        8 => Some(i64::from_ne_bytes(bytes.try_into().ok()?)),
        _ => None,
    }
}

pub fn sysctl_uint(name: &CStr) -> Option<u64> {
    let bytes = sysctl_bytes(name)?;
    match bytes.len() {
        4 => Some(u32::from_ne_bytes(bytes.try_into().ok()?) as u64),
        8 => Some(u64::from_ne_bytes(bytes.try_into().ok()?)),
        _ => None,
    }
}

/// Returns the set of PIDs that currently own at least one visible Layer-0 desktop window.
pub fn cg_window_owners() -> HashSet<u32> {
    const LIST_ALL: u32 = 0;
    const EXCLUDE_DESKTOP_ELEMENTS: u32 = 1 << 4;

    let mut out = HashSet::new();
    unsafe {
        let list_raw = CGWindowListCopyWindowInfo(LIST_ALL | EXCLUDE_DESKTOP_ELEMENTS, 0);
        if list_raw.is_null() {
            return out;
        }
        let list = CfRef(list_raw);
        let count = CFArrayGetCount(list.0);
        for i in 0..count {
            let dict = CFArrayGetValueAtIndex(list.0, i);
            if dict.is_null() || CFGetTypeID(dict) != CFDictionaryGetTypeID() {
                continue;
            }
            let layer_ref = CFDictionaryGetValue(dict, kCGWindowLayer);
            if layer_ref.is_null() || CFGetTypeID(layer_ref) != CFNumberGetTypeID() {
                continue;
            }
            let mut layer = -1i64;
            CFNumberGetValue(
                layer_ref,
                K_CF_NUMBER_SINT64_TYPE,
                (&mut layer as *mut i64).cast(),
            );
            if layer != 0 {
                continue;
            }
            let alpha_ref = CFDictionaryGetValue(dict, kCGWindowAlpha);
            let mut alpha = 1.0f64;
            if !alpha_ref.is_null() && CFGetTypeID(alpha_ref) == CFNumberGetTypeID() {
                CFNumberGetValue(
                    alpha_ref,
                    K_CF_NUMBER_FLOAT64_TYPE,
                    (&mut alpha as *mut f64).cast(),
                );
            }
            if alpha <= 0.0 {
                continue;
            }
            let pid_ref = CFDictionaryGetValue(dict, kCGWindowOwnerPID);
            if pid_ref.is_null() || CFGetTypeID(pid_ref) != CFNumberGetTypeID() {
                continue;
            }
            let mut pid = 0i64;
            CFNumberGetValue(
                pid_ref,
                K_CF_NUMBER_SINT64_TYPE,
                (&mut pid as *mut i64).cast(),
            );
            if pid > 0 {
                out.insert(pid as u32);
            }
        }
    }
    out
}

/// Queries macOS thermal warning level via IOKit `IOPMGetThermalWarningLevel`.
/// Returns `Some(level)` where 0 = normal, 5 = danger, 10 = crisis; `None` if unsupported.
pub fn thermal_warning_level() -> Option<u32> {
    let mut level: u32 = 0;
    let kr = unsafe { IOPMGetThermalWarningLevel(&mut level) };
    (kr == KERN_SUCCESS).then_some(level)
}
