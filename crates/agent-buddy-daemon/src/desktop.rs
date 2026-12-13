use std::io;
use std::path::Path;
use std::time::{Duration, Instant};

#[derive(Clone, Copy)]
pub(crate) enum Owner {
    Worker,
    Guardian,
}

impl Owner {
    fn name(self) -> &'static str {
        match self {
            Self::Worker => "worker",
            Self::Guardian => "guardian",
        }
    }
}

/// Held until process exit. An endpoint name does not identify a desktop.
pub(crate) struct DesktopLease {
    #[cfg(windows)]
    _handle: std::os::windows::io::OwnedHandle,
    #[cfg(not(windows))]
    file: std::fs::File,
}

#[cfg(unix)]
impl Drop for DesktopLease {
    fn drop(&mut self) {
        // Release the open-file-description lock even if a concurrently forked child
        // briefly holds the same descriptor before exec closes its inherited copy.
        let _ = self.file.unlock();
    }
}

impl DesktopLease {
    pub(crate) fn acquire(owner: Owner, dir: &Path) -> io::Result<Self> {
        Self::claim("DccMcp.AgentBuddy.Desktop", owner, dir)
    }

    pub(crate) fn acquire_with_retry(
        owner: Owner,
        dir: &Path,
        timeout: Duration,
    ) -> io::Result<Self> {
        Self::claim_with_retry("DccMcp.AgentBuddy.Desktop", owner, dir, timeout)
    }

    pub(crate) fn claim_with_retry(
        scope: &str,
        owner: Owner,
        dir: &Path,
        timeout: Duration,
    ) -> io::Result<Self> {
        let deadline = Instant::now() + timeout;
        loop {
            match Self::claim(scope, owner, dir) {
                Err(err)
                    if err.kind() == io::ErrorKind::WouldBlock && Instant::now() < deadline =>
                {
                    std::thread::sleep(Duration::from_millis(40));
                }
                other => return other,
            }
        }
    }

    fn claim(scope: &str, owner: Owner, dir: &Path) -> io::Result<Self> {
        #[cfg(windows)]
        {
            use std::os::windows::io::{FromRawHandle, OwnedHandle};
            use windows::Win32::Foundation::{ERROR_ALREADY_EXISTS, GetLastError};
            use windows::Win32::System::Threading::CreateMutexW;
            let _ = dir;
            let name = windows::core::HSTRING::from(format!(r"Local\{scope}.{}", owner.name()));
            // The named kernel object is session-local, including when launchers use different HOME directories.
            let raw = unsafe { CreateMutexW(None, false, &name) }.map_err(io::Error::other)?;
            let existed = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
            let handle = unsafe { OwnedHandle::from_raw_handle(raw.0) };
            if existed {
                return Err(io::ErrorKind::WouldBlock.into());
            }
            Ok(Self { _handle: handle })
        }
        #[cfg(not(windows))]
        {
            std::fs::create_dir_all(dir)?;
            let path = dir.join(format!("{scope}.{}.lock", owner.name()));
            let file = std::fs::OpenOptions::new()
                .read(true)
                .write(true)
                .create(true)
                .truncate(false)
                .open(path)?;
            file.try_lock()?;
            // Leave the inode in place so a later claimant cannot lock a different file.
            Ok(Self { file })
        }
    }
}

pub(crate) fn public_endpoints() -> Vec<String> {
    let canonical = agent_buddy_protocol::expand_tilde(agent_buddy_protocol::DEFAULT_ENDPOINT);
    #[cfg(windows)]
    return vec![canonical, r"\\.\pipe\dcc-buddy-v1".to_owned()];
    #[cfg(not(windows))]
    vec![canonical]
}

#[cfg(test)]
mod tests {
    use super::*;

    // A child test uses an isolated object name. The production name is fixed.
    #[test]
    fn child_claims_desktop() {
        let Ok(scope) = std::env::var("BUDDY_TEST_LEASE_SCOPE") else {
            return;
        };
        let dir = std::env::temp_dir().join(&scope);
        let lease = DesktopLease::claim(&scope, Owner::Worker, &dir);
        let expect_busy = std::env::var_os("BUDDY_TEST_EXPECT_BUSY").is_some();
        if expect_busy {
            assert!(matches!(lease, Err(e) if e.kind() == io::ErrorKind::WouldBlock));
        } else {
            let _lease = lease.unwrap();
            if std::env::var_os("BUDDY_TEST_HOLD").is_some() {
                std::fs::write(dir.join("ready"), b"ready").unwrap();
                std::thread::sleep(std::time::Duration::from_secs(30));
            }
        }
    }

    #[test]
    fn one_process_holds_the_visual_lease_until_exit() {
        use std::process::{Command, Stdio};
        use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};
        let scope = format!(
            "buddy-lease-{}-{}",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        );
        let dir = std::env::temp_dir().join(&scope);
        std::fs::create_dir_all(&dir).unwrap();
        let exe = std::env::current_exe().unwrap();
        let child = || {
            let mut cmd = Command::new(&exe);
            cmd.args(["--exact", "desktop::tests::child_claims_desktop"])
                .env("BUDDY_TEST_LEASE_SCOPE", &scope)
                .stdout(Stdio::null());
            cmd
        };
        let mut owner = child().env("BUDDY_TEST_HOLD", "1").spawn().unwrap();
        let deadline = Instant::now() + Duration::from_secs(8);
        while !dir.join("ready").exists() && Instant::now() < deadline {
            std::thread::sleep(Duration::from_millis(15));
        }
        let ready = dir.join("ready").exists();
        let denied = ready
            && child()
                .env("BUDDY_TEST_EXPECT_BUSY", "1")
                .status()
                .unwrap()
                .success();
        owner.kill().unwrap();
        owner.wait().unwrap();
        assert!(ready && denied);
        assert!(child().status().unwrap().success());
        std::fs::remove_file(dir.join("ready")).unwrap();
        #[cfg(not(windows))]
        std::fs::remove_file(dir.join(format!("{scope}.worker.lock"))).unwrap();
        std::fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn desktop_ownership_is_exclusive_and_released_at_exit() {
        let scope = format!("buddy-test-{}", std::process::id());
        let dir = std::env::temp_dir().join(&scope);
        let first = DesktopLease::claim(&scope, Owner::Worker, &dir).unwrap();
        let other = DesktopLease::claim(&scope, Owner::Worker, &dir);
        assert!(matches!(other, Err(e) if e.kind() == io::ErrorKind::WouldBlock));
        let guardian = DesktopLease::claim(&scope, Owner::Guardian, &dir).unwrap();
        drop(first);
        let next = DesktopLease::claim(&scope, Owner::Worker, &dir).unwrap();
        drop((guardian, next));
    }
}
