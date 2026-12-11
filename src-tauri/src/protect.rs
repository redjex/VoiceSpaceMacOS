//! User-scoped secret storage: Keychain on macOS, DPAPI on Windows.
use anyhow::Result;
#[cfg(not(target_os = "macos"))]
use anyhow::bail;
use std::path::Path;

#[cfg(windows)]
fn crypt(data: &[u8], protect: bool) -> Result<Vec<u8>> {
    use std::ptr::{null, null_mut};
    use windows_sys::Win32::Foundation::LocalFree;
    use windows_sys::Win32::Security::Cryptography::{CryptProtectData, CryptUnprotectData, CRYPT_INTEGER_BLOB};
    const UI_FORBIDDEN: u32 = 1;
    let input = CRYPT_INTEGER_BLOB { cbData: data.len() as u32, pbData: data.as_ptr() as *mut u8 };
    let mut output = CRYPT_INTEGER_BLOB { cbData: 0, pbData: null_mut() };
    // SAFETY: input points at `data` for the duration of the call; output is allocated by the system.
    let ok = unsafe {
        if protect { CryptProtectData(&input, null(), null(), null(), null(), UI_FORBIDDEN, &mut output) }
        else { CryptUnprotectData(&input, null_mut(), null(), null(), null(), UI_FORBIDDEN, &mut output) }
    };
    if ok == 0 || output.pbData.is_null() { bail!("DPAPI failed") }
    // SAFETY: on success pbData is valid for cbData bytes until it is released with LocalFree.
    let result = unsafe { std::slice::from_raw_parts(output.pbData, output.cbData as usize).to_vec() };
    unsafe { LocalFree(output.pbData as _) };
    Ok(result)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn crypt(_: &[u8], _: bool) -> Result<Vec<u8>> { bail!("Secure storage is only implemented for Windows") }

#[cfg(not(target_os = "macos"))]
pub fn protect(data: &[u8]) -> Result<Vec<u8>> { crypt(data, true) }
#[cfg(not(target_os = "macos"))]
pub fn unprotect(data: &[u8]) -> Result<Vec<u8>> { crypt(data, false) }

pub fn load(file: &Path) -> Result<Vec<u8>> {
    #[cfg(target_os = "macos")]
    { let _ = file; Ok(security_framework::passwords::get_generic_password("com.voicespace.desktop", "session")?) }
    #[cfg(not(target_os = "macos"))]
    { unprotect(&std::fs::read(file)?) }
}

pub fn save(file: &Path, data: &[u8]) -> Result<()> {
    #[cfg(target_os = "macos")]
    { let _ = file; security_framework::passwords::set_generic_password("com.voicespace.desktop", "session", data)?; }
    #[cfg(not(target_os = "macos"))]
    {
        let tmp = file.with_extension("tmp");
        std::fs::write(&tmp, protect(data)?)?;
        std::fs::rename(tmp, file)?;
    }
    Ok(())
}

pub fn clear(file: &Path) {
    #[cfg(target_os = "macos")]
    { let _ = security_framework::passwords::delete_generic_password("com.voicespace.desktop", "session"); }
    let _ = std::fs::remove_file(file);
}
