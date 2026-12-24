//! The window that text is about to go into: its program name, and whether Windows will let us
//! type there (T12).

/// File name of the focused window's program ("Code.exe"), or "" when it can't be read.
#[cfg(windows)]
pub fn foreground_app() -> String {
    use windows::core::PWSTR;
    use windows::Win32::System::Threading::{QueryFullProcessImageNameW, PROCESS_NAME_WIN32};

    let Some(process) = foreground_pid().and_then(|pid| Handle::process(pid).ok()) else {
        return String::new();
    };
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    let read = unsafe {
        QueryFullProcessImageNameW(
            process.0,
            PROCESS_NAME_WIN32,
            PWSTR(buf.as_mut_ptr()),
            &mut len,
        )
    };
    if read.is_err() {
        return String::new();
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]);
    path.rsplit('\\').next().unwrap_or_default().to_string()
}

#[cfg(not(windows))]
pub fn foreground_app() -> String {
    String::new()
}

/// True when the focused window belongs to a program with more rights than FreeVoice (run as
/// administrator). Windows drops simulated keys to such windows, and `SendInput` does not reliably
/// report it, so this has to be checked before typing.
#[cfg(windows)]
pub fn foreground_blocks_typing() -> bool {
    foreground_pid().is_some_and(outranks_us)
}

#[cfg(not(windows))]
pub fn foreground_blocks_typing() -> bool {
    false
}

/// Is the focused window one of FreeVoice's own?
#[cfg(windows)]
pub fn foreground_is_ours() -> bool {
    foreground_pid() == Some(std::process::id())
}

#[cfg(not(windows))]
pub fn foreground_is_ours() -> bool {
    false
}

#[cfg(windows)]
fn foreground_pid() -> Option<u32> {
    use windows::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};
    let mut pid = 0u32;
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), Some(&mut pid)) };
    (pid != 0).then_some(pid)
}

/// A process or token handle, closed on drop.
#[cfg(windows)]
struct Handle(windows::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl Handle {
    fn process(pid: u32) -> windows::core::Result<Self> {
        use windows::Win32::System::Threading::{OpenProcess, PROCESS_QUERY_LIMITED_INFORMATION};
        unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }.map(Self)
    }
}

#[cfg(windows)]
impl Drop for Handle {
    fn drop(&mut self) {
        let _ = unsafe { windows::Win32::Foundation::CloseHandle(self.0) };
    }
}

/// The integrity level of a process (0x2000 = normal, 0x3000 = administrator).
#[cfg(windows)]
fn integrity(pid: u32) -> windows::core::Result<u32> {
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
        TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    };
    use windows::Win32::System::Threading::OpenProcessToken;

    let process = Handle::process(pid)?;
    let mut raw = HANDLE::default();
    unsafe { OpenProcessToken(process.0, TOKEN_QUERY, &mut raw)? };
    let token = Handle(raw);
    // The label is followed by its SID in the same buffer; u64s keep it aligned for the pointers.
    let mut buf = [0u64; 32];
    let mut len = 0u32;
    unsafe {
        GetTokenInformation(
            token.0,
            TokenIntegrityLevel,
            Some(buf.as_mut_ptr().cast()),
            std::mem::size_of_val(&buf) as u32,
            &mut len,
        )?;
        let sid = (*buf.as_ptr().cast::<TOKEN_MANDATORY_LABEL>()).Label.Sid;
        let last = u32::from(*GetSidSubAuthorityCount(sid)).saturating_sub(1);
        Ok(*GetSidSubAuthority(sid, last))
    }
}

/// A process whose rights we may not even read counts as having more than we do: that is what
/// Windows answers a normal program that asks about an administrator one.
#[cfg(windows)]
fn outranks_us(pid: u32) -> bool {
    use windows::Win32::Foundation::E_ACCESSDENIED;
    match (integrity(pid), integrity(std::process::id())) {
        (Ok(theirs), Ok(ours)) => theirs > ours,
        (Err(e), Ok(_)) => e.code() == E_ACCESSDENIED,
        _ => false,
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn own_process_never_outranks_us() {
        assert!(integrity(std::process::id()).unwrap() >= 0x1000);
        assert!(!outranks_us(std::process::id()));
        // no such process
        assert!(!outranks_us(u32::MAX - 3));
    }

    /// FV_PIDS=1,2 cargo test --lib outranks_by_pid -- --ignored --nocapture
    #[test]
    #[ignore = "needs FV_PIDS"]
    fn outranks_by_pid() {
        for pid in std::env::var("FV_PIDS").unwrap().split(',') {
            let pid: u32 = pid.trim().parse().unwrap();
            println!("{pid}: {:?} blocked {}", integrity(pid), outranks_us(pid));
        }
    }
}
