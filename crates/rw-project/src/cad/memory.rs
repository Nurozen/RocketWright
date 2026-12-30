//! How much memory another process holds.

/// Bytes `pid` holds, counting what the system has compressed or swapped out:
/// on a busy machine a runaway worker's resident pages alone can stay small.
/// `None` when the process is gone or the platform cannot say.
#[cfg(target_os = "macos")]
pub fn held_by(pid: u32) -> Option<u64> {
    let mut info = std::mem::MaybeUninit::<libc::rusage_info_v2>::zeroed();
    // SAFETY: the buffer is a `rusage_info_v2`, the struct this flavor fills.
    let r = unsafe {
        libc::proc_pid_rusage(
            pid as libc::c_int,
            libc::RUSAGE_INFO_V2,
            info.as_mut_ptr().cast(),
        )
    };
    // SAFETY: zeroed, and every field is an integer.
    (r == 0).then(|| unsafe { info.assume_init() }.ri_phys_footprint)
}

#[cfg(target_os = "linux")]
pub fn held_by(pid: u32) -> Option<u64> {
    status_bytes(&std::fs::read_to_string(format!("/proc/{pid}/status")).ok()?)
}

#[cfg(not(any(target_os = "macos", target_os = "linux")))]
pub fn held_by(_pid: u32) -> Option<u64> {
    None
}

/// `VmRSS` plus `VmSwap` of a `/proc/<pid>/status`.
#[cfg(any(target_os = "linux", test))]
fn status_bytes(status: &str) -> Option<u64> {
    let kib = |key: &str| -> Option<u64> {
        let line = status.lines().find_map(|l| l.strip_prefix(key))?;
        line.split_whitespace().next()?.parse().ok()
    };
    Some((kib("VmRSS:")? + kib("VmSwap:").unwrap_or(0)) * 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn linux_status_counts_resident_and_swapped() {
        let status = "Name:\tw\nVmPeak:\t  900 kB\nVmRSS:\t  100 kB\nVmSwap:\t   20 kB\n";
        assert_eq!(status_bytes(status), Some(120 * 1024));
        // A zombie has no memory lines.
        assert_eq!(status_bytes("Name:\tw\nState:\tZ (zombie)\n"), None);
    }

    #[cfg(any(target_os = "macos", target_os = "linux"))]
    #[test]
    fn this_process_holds_some_memory() {
        let n = held_by(std::process::id()).unwrap();
        assert!(n > 100 << 10, "{n}");
    }
}
