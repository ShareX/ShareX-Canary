//! The name of a process (`%pn`) from libproc, which is part of libSystem, so there is nothing to link.

use std::os::raw::{c_int, c_void};

unsafe extern "C" {
    fn proc_pidpath(pid: c_int, buffer: *mut c_void, size: u32) -> c_int;
    fn proc_name(pid: c_int, buffer: *mut c_void, size: u32) -> c_int;
}

/// The executable's file name without its folder (`Safari`, `Google Chrome`), as .NET's `Process.ProcessName` gives
/// it; the (32 character) short name when the path can't be read. Empty when the process is gone.
pub fn process_name(pid: u32) -> String {
    let Ok(pid) = c_int::try_from(pid) else {
        return String::new();
    };
    if pid <= 0 {
        return String::new();
    }
    let mut buf = [0u8; 4096];
    // SAFETY: `buf` is valid for `size` bytes; the calls write at most that and return the length written.
    let n = unsafe { proc_pidpath(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n > 0 {
        let path = String::from_utf8_lossy(&buf[..n as usize]).into_owned();
        if let Some(name) = path.rsplit('/').next().filter(|n| !n.is_empty()) {
            return name.to_string();
        }
    }
    let n = unsafe { proc_name(pid, buf.as_mut_ptr().cast(), buf.len() as u32) };
    if n > 0 {
        String::from_utf8_lossy(&buf[..n as usize]).into_owned()
    } else {
        String::new()
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn names_this_process() {
        let exe = std::env::current_exe().unwrap();
        assert_eq!(
            super::process_name(std::process::id()),
            exe.file_name().unwrap().to_string_lossy()
        );
    }

    #[test]
    fn unknown_pid_is_empty() {
        assert_eq!(super::process_name(0), "");
        assert_eq!(super::process_name(u32::MAX), "");
    }
}
