//! User-scoped protection for local data.
use windows::core::Result;
use windows::Win32::Foundation::{LocalFree, HLOCAL};
use windows::Win32::Security::Cryptography::*;

pub(crate) fn scoped_crypt(scope: &str, bytes: &[u8], protect: bool) -> Result<Vec<u8>> {
    let blob = |b: &[u8]| CRYPT_INTEGER_BLOB { cbData: b.len() as u32, pbData: b.as_ptr().cast_mut() };
    let entropy = blob(scope.as_bytes());
    let mut out = CRYPT_INTEGER_BLOB::default();
    unsafe {
        if protect {
            CryptProtectData(&blob(bytes), None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        } else {
            CryptUnprotectData(&blob(bytes), None, Some(&entropy), None, None, CRYPTPROTECT_UI_FORBIDDEN, &mut out)?;
        }
        let data = std::slice::from_raw_parts_mut(out.pbData, out.cbData as usize);
        let copy = data.to_vec();
        data.fill(0);
        let _ = LocalFree(Some(HLOCAL(out.pbData.cast())));
        Ok(copy)
    }
}
