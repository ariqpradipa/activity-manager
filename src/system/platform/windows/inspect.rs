//! Native Windows on-demand deep process inspector reading PEB `CommandLine` via
//! `NtQueryInformationProcess(ProcessBasicInformation)` + `ReadProcessMemory` and
//! active process sockets via IP Helper.

use std::ffi::c_void;
use std::mem::size_of;

use windows_sys::Wdk::System::Threading::{NtQueryInformationProcess, ProcessBasicInformation};
use windows_sys::Win32::System::Diagnostics::Debug::ReadProcessMemory;
use windows_sys::Win32::System::Threading::{
    OpenProcess, PEB, PROCESS_BASIC_INFORMATION, PROCESS_QUERY_INFORMATION, PROCESS_VM_READ,
    RTL_USER_PROCESS_PARAMETERS,
};

use super::ffi::OwnedHandle;
use super::ports::read_process_sockets;
use crate::system::inspect::{FdBreakdown, OsProcessDetails};
use crate::system::process::ProcessInfo;

pub(crate) fn collect_os_details(target: &ProcessInfo) -> OsProcessDetails {
    let args = read_process_command_line(target.pid)
        .map(|cmd| split_windows_cmdline(&cmd))
        .unwrap_or_default();

    let sockets = read_process_sockets(target.pid, &target.name, target.bundle_name.as_deref());
    let total_handles = target.open_fds.unwrap_or(0) as usize;
    let fd_breakdown = FdBreakdown {
        total: total_handles,
        sockets: sockets.len(),
        other: total_handles.saturating_sub(sockets.len()),
        ..Default::default()
    };

    let cwd = if target.pid == std::process::id() {
        std::env::current_dir()
            .ok()
            .map(|p| p.to_string_lossy().into_owned())
    } else {
        target
            .exe_path
            .as_deref()
            .and_then(|p| std::path::Path::new(p).parent())
            .map(|p| p.to_string_lossy().into_owned())
    };

    let restriction_note = if target.is_restricted {
        Some(format!(
            "Windows security boundary: Process {} (owner: {}) is an elevated service or Protected Process Light (PPL). Detailed memory inspection, command line arguments, and termination require Administrator privileges.",
            target.pid, target.user
        ))
    } else {
        None
    };

    OsProcessDetails {
        cwd,
        args,
        env: Vec::new(),
        fd_breakdown,
        open_files: Vec::new(),
        sockets,
        restriction_note,
    }
}

fn read_process_command_line(pid: u32) -> Option<String> {
    if pid <= 4 {
        return None;
    }
    let handle = OwnedHandle::new(unsafe {
        OpenProcess(PROCESS_QUERY_INFORMATION | PROCESS_VM_READ, 0, pid)
    })?;

    let mut pbi: PROCESS_BASIC_INFORMATION = unsafe { std::mem::zeroed() };
    let mut ret_len: u32 = 0;
    let status = unsafe {
        NtQueryInformationProcess(
            handle.raw(),
            ProcessBasicInformation,
            (&mut pbi as *mut PROCESS_BASIC_INFORMATION).cast::<c_void>(),
            size_of::<PROCESS_BASIC_INFORMATION>() as u32,
            &mut ret_len,
        )
    };
    if status != 0 || pbi.PebBaseAddress.is_null() {
        return None;
    }

    let mut peb: PEB = unsafe { std::mem::zeroed() };
    let mut read_bytes: usize = 0;
    if unsafe {
        ReadProcessMemory(
            handle.raw(),
            pbi.PebBaseAddress.cast::<c_void>(),
            (&mut peb as *mut PEB).cast::<c_void>(),
            size_of::<PEB>(),
            &mut read_bytes,
        )
    } == 0
        || peb.ProcessParameters.is_null()
    {
        return None;
    }

    let mut params: RTL_USER_PROCESS_PARAMETERS = unsafe { std::mem::zeroed() };
    if unsafe {
        ReadProcessMemory(
            handle.raw(),
            peb.ProcessParameters.cast::<c_void>(),
            (&mut params as *mut RTL_USER_PROCESS_PARAMETERS).cast::<c_void>(),
            size_of::<RTL_USER_PROCESS_PARAMETERS>(),
            &mut read_bytes,
        )
    } == 0
    {
        return None;
    }

    let cmd = params.CommandLine;
    if cmd.Buffer.is_null() || cmd.Length == 0 || cmd.Length > 32_768 {
        return None;
    }
    let word_len = (cmd.Length as usize) / 2;
    let mut wide = vec![0u16; word_len];
    if unsafe {
        ReadProcessMemory(
            handle.raw(),
            cmd.Buffer.cast::<c_void>(),
            wide.as_mut_ptr().cast::<c_void>(),
            word_len * 2,
            &mut read_bytes,
        )
    } == 0
    {
        return None;
    }

    let s = String::from_utf16_lossy(&wide);
    let trimmed = s.trim_end_matches('\0').trim();
    (!trimmed.is_empty()).then(|| trimmed.to_string())
}

fn split_windows_cmdline(cmd: &str) -> Vec<String> {
    let mut out = Vec::new();
    let mut cur = String::new();
    let mut in_quotes = false;
    for ch in cmd.chars() {
        match ch {
            '"' => in_quotes = !in_quotes,
            c if c.is_whitespace() && !in_quotes => {
                if !cur.is_empty() {
                    out.push(std::mem::take(&mut cur));
                }
            }
            c => cur.push(c),
        }
    }
    if !cur.is_empty() {
        out.push(cur);
    }
    out
}
