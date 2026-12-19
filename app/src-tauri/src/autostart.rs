//! "Start with Windows": a value under HKCU\Software\Microsoft\Windows\CurrentVersion\Run.
//! Started that way, the app gets `--autostart` and stays quietly in the tray.

pub const AUTOSTART_ARG: &str = "--autostart";

/// True if this process was launched by Windows at sign-in.
pub fn launched_at_login() -> bool {
    std::env::args().any(|a| a == AUTOSTART_ARG)
}

#[cfg(windows)]
pub fn set(enabled: bool) -> anyhow::Result<()> {
    use windows::core::{HSTRING, PCWSTR};
    use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
    use windows::Win32::System::Registry::{
        RegDeleteKeyValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ,
    };

    let key = HSTRING::from(r"Software\Microsoft\Windows\CurrentVersion\Run");
    let name = HSTRING::from("FreeVoice");
    if enabled {
        let exe = std::env::current_exe()?;
        let cmd = format!("\"{}\" {AUTOSTART_ARG}", exe.display());
        let wide: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
        let err = unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
                REG_SZ.0,
                Some(wide.as_ptr().cast()),
                (wide.len() * 2) as u32,
            )
        };
        anyhow::ensure!(
            err == ERROR_SUCCESS,
            "cannot enable start with Windows ({err:?})"
        );
    } else {
        let err = unsafe {
            RegDeleteKeyValueW(
                HKEY_CURRENT_USER,
                PCWSTR(key.as_ptr()),
                PCWSTR(name.as_ptr()),
            )
        };
        anyhow::ensure!(
            err == ERROR_SUCCESS || err == ERROR_FILE_NOT_FOUND,
            "cannot disable start with Windows ({err:?})"
        );
    }
    Ok(())
}

#[cfg(not(windows))]
pub fn set(_enabled: bool) -> anyhow::Result<()> {
    Ok(())
}
