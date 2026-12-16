//! Files only the hub's own user may open: the database, the hub's keys and
//! a staged restore.
//!
//! On Unix that's mode 0600. On Windows it's a protected access list with a
//! single entry, the current user's full control: nothing inherited from
//! the folder, so not the Users group, and not Administrators or SYSTEM
//! either (root still reads a 0600 file; an administrator has to take
//! ownership first).

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::Path;

/// Opens (or truncates) `path` for writing with owner-only permissions from
/// creation on Unix (`0600`) and restricts existing files on every platform.
pub fn create(path: &Path) -> io::Result<File> {
    let mut opts = OpenOptions::new();
    opts.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        opts.mode(0o600);
    }
    let file = opts.open(path)?;
    restrict(path)?;
    Ok(file)
}

/// Writes `bytes` to `path` with owner-only permissions from creation.
pub fn write(path: &Path, bytes: &[u8]) -> io::Result<()> {
    let mut file = create(path)?;
    file.write_all(bytes)?;
    file.sync_all()
}

/// Makes `path` readable and writable by the current user only.
pub fn restrict(path: &Path) -> io::Result<()> {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))
    }
    #[cfg(windows)]
    {
        windows::owner_only(path)
    }
    #[cfg(not(any(unix, windows)))]
    {
        let _ = path;
        Ok(())
    }
}

#[cfg(all(test, unix))]
mod unix_tests {
    use super::*;
    use std::os::unix::fs::PermissionsExt;

    #[test]
    fn created_and_healed_files_are_owner_only() {
        let dir = std::env::temp_dir().join(format!("camstead-priv-{}", camstead_core::ids::new_id()));
        std::fs::create_dir_all(&dir).unwrap();
        let key = dir.join("identity.key");
        write(&key, b"secret").unwrap();
        assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);

        // Even if an existing file had looser permissions, `write` heals it.
        std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o644)).unwrap();
        write(&key, b"updated").unwrap();
        assert_eq!(std::fs::metadata(&key).unwrap().permissions().mode() & 0o777, 0o600);
        assert_eq!(std::fs::read(&key).unwrap(), b"updated");
        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(windows)]
mod windows {
    use std::io;
    use std::os::windows::ffi::OsStrExt;
    use std::path::Path;
    use std::ptr::{null, null_mut};

    use windows_sys::Win32::Foundation::{CloseHandle, ERROR_SUCCESS, HANDLE, LocalFree};
    use windows_sys::Win32::Security::Authorization::{
        EXPLICIT_ACCESS_W, NO_MULTIPLE_TRUSTEE, SE_FILE_OBJECT, SET_ACCESS, SetEntriesInAclW, SetNamedSecurityInfoW, TRUSTEE_IS_SID,
        TRUSTEE_IS_USER, TRUSTEE_W,
    };
    use windows_sys::Win32::Security::{
        ACL, DACL_SECURITY_INFORMATION, GetTokenInformation, NO_INHERITANCE, PROTECTED_DACL_SECURITY_INFORMATION, PSID, TOKEN_QUERY,
        TOKEN_USER, TokenUser,
    };
    use windows_sys::Win32::Storage::FileSystem::FILE_ALL_ACCESS;
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    /// The process token's user (a `TOKEN_USER` and the SID it points into),
    /// in a buffer aligned for its pointer.
    struct TokenUserBuf(Vec<u64>);

    impl TokenUserBuf {
        fn current() -> io::Result<Self> {
            let mut token: HANDLE = null_mut();
            // SAFETY: GetCurrentProcess is a pseudo handle; `token` receives a handle closed below.
            if unsafe { OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) } == 0 {
                return Err(io::Error::last_os_error());
            }
            let read = || -> io::Result<Self> {
                let mut len = 0u32;
                // SAFETY: a size query with no buffer; it only writes `len`.
                unsafe { GetTokenInformation(token, TokenUser, null_mut(), 0, &mut len) };
                if len == 0 {
                    return Err(io::Error::last_os_error());
                }
                let mut buf = vec![0u64; (len as usize).div_ceil(8)];
                // SAFETY: `buf` holds at least `len` bytes, 8-byte aligned.
                if unsafe { GetTokenInformation(token, TokenUser, buf.as_mut_ptr().cast(), len, &mut len) } == 0 {
                    return Err(io::Error::last_os_error());
                }
                Ok(Self(buf))
            };
            let out = read();
            // SAFETY: `token` is the handle opened above, closed once.
            unsafe { CloseHandle(token) };
            out
        }

        fn sid(&self) -> PSID {
            // SAFETY: the buffer holds the TOKEN_USER GetTokenInformation wrote.
            unsafe { (*self.0.as_ptr().cast::<TOKEN_USER>()).User.Sid }
        }
    }

    pub(super) fn owner_only(path: &Path) -> io::Result<()> {
        let user = TokenUserBuf::current()?;
        let entry = EXPLICIT_ACCESS_W {
            grfAccessPermissions: FILE_ALL_ACCESS,
            grfAccessMode: SET_ACCESS,
            grfInheritance: NO_INHERITANCE,
            Trustee: TRUSTEE_W {
                pMultipleTrustee: null_mut(),
                MultipleTrusteeOperation: NO_MULTIPLE_TRUSTEE,
                TrusteeForm: TRUSTEE_IS_SID,
                TrusteeType: TRUSTEE_IS_USER,
                ptstrName: user.sid().cast(),
            },
        };
        let mut acl: *mut ACL = null_mut();
        // SAFETY: one entry whose SID lives in `user` for the call; `acl` is
        // allocated by the system and freed below.
        let rc = unsafe { SetEntriesInAclW(1, &entry, null(), &mut acl) };
        if rc != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
        // SAFETY: `wide` is NUL-terminated and `acl` a valid ACL; only the
        // DACL is set, protected from the folder's inherited entries.
        let rc = unsafe {
            SetNamedSecurityInfoW(
                wide.as_ptr(),
                SE_FILE_OBJECT,
                DACL_SECURITY_INFORMATION | PROTECTED_DACL_SECURITY_INFORMATION,
                null_mut(),
                null_mut(),
                acl,
                null(),
            )
        };
        // SAFETY: allocated by SetEntriesInAclW above.
        unsafe { LocalFree(acl.cast()) };
        if rc != ERROR_SUCCESS {
            return Err(io::Error::from_raw_os_error(rc as i32));
        }
        Ok(())
    }

    #[cfg(test)]
    mod tests {
        use super::*;
        use windows_sys::Win32::Security::Authorization::GetNamedSecurityInfoW;
        use windows_sys::Win32::Security::{
            ACCESS_ALLOWED_ACE, EqualSid, GetAce, GetSecurityDescriptorControl, PSECURITY_DESCRIPTOR, SE_DACL_PROTECTED,
        };

        /// The file's DACL as (protected, [(allowed to the current user, mask)]).
        fn dacl(path: &Path) -> (bool, Vec<(bool, u32)>) {
            let wide: Vec<u16> = path.as_os_str().encode_wide().chain(std::iter::once(0)).collect();
            let (mut acl, mut sd): (*mut ACL, PSECURITY_DESCRIPTOR) = (null_mut(), null_mut());
            // SAFETY: out-parameters for the DACL and its descriptor (freed below).
            let rc = unsafe {
                GetNamedSecurityInfoW(
                    wide.as_ptr(),
                    SE_FILE_OBJECT,
                    DACL_SECURITY_INFORMATION,
                    null_mut(),
                    null_mut(),
                    &mut acl,
                    null_mut(),
                    &mut sd,
                )
            };
            assert_eq!(rc, ERROR_SUCCESS);
            let (mut control, mut revision) = (0u16, 0u32);
            // SAFETY: `sd` is the descriptor just read.
            assert_ne!(unsafe { GetSecurityDescriptorControl(sd, &mut control, &mut revision) }, 0);
            let user = TokenUserBuf::current().unwrap();
            let mut aces = Vec::new();
            // SAFETY: `acl` points into `sd`; each index is below its ACE count.
            for i in 0..u32::from(unsafe { (*acl).AceCount }) {
                let mut ace = null_mut();
                assert_ne!(unsafe { GetAce(acl, i, &mut ace) }, 0);
                let ace = ace.cast::<ACCESS_ALLOWED_ACE>();
                let (kind, mask) = unsafe { ((*ace).Header.AceType, (*ace).Mask) };
                let sid: PSID = unsafe { std::ptr::addr_of_mut!((*ace).SidStart).cast() };
                aces.push((kind == 0 && unsafe { EqualSid(sid, user.sid()) } != 0, mask));
            }
            // SAFETY: allocated by GetNamedSecurityInfoW.
            unsafe { LocalFree(sd) };
            (control & SE_DACL_PROTECTED != 0, aces)
        }

        #[test]
        fn only_the_current_user_keeps_access() {
            let dir = std::env::temp_dir().join(format!("camstead-private-{}", std::process::id()));
            std::fs::create_dir_all(&dir).unwrap();
            let file = dir.join("secret.txt");
            std::fs::write(&file, b"hunter2").unwrap();
            let (protected, before) = dacl(&file);
            assert!(
                !protected && before.len() > 1,
                "a temp file inherits its folder's entries: {before:?}"
            );

            owner_only(&file).unwrap();
            assert_eq!(dacl(&file), (true, vec![(true, FILE_ALL_ACCESS)]));
            // Still ours: read, rewritten, and restricted again.
            assert_eq!(std::fs::read(&file).unwrap(), b"hunter2");
            std::fs::write(&file, b"hunter3").unwrap();
            owner_only(&file).unwrap();
            std::fs::remove_dir_all(&dir).unwrap();
        }
    }
}
