//! A command and every program it starts, ended together. Also holds the engines Djinio runs.

use std::io;

use tokio::process::Child;

pub use system::{Tree, end_all};

#[cfg(windows)]
mod system {
    use std::{ffi::c_void, mem::size_of, ptr::null};

    use windows_sys::Win32::{
        Foundation::{CloseHandle, HANDLE},
        System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JobObjectExtendedLimitInformation, SetInformationJobObject,
        },
    };

    use super::{Child, io};

    /// A Windows job object: the programs a member starts are members too, and closing the
    /// job ends them all, even if the app itself is killed.
    #[derive(Debug)]
    pub struct Tree(HANDLE);

    // SAFETY: a job handle can be used and closed from any thread.
    unsafe impl Send for Tree {}
    unsafe impl Sync for Tree {}

    impl Tree {
        /// Right after the start: the shell takes far longer to load and start anything.
        pub fn hold(child: &Child) -> io::Result<Self> {
            // Already over: nothing to hold, and the job stays empty.
            let process = child.raw_handle();
            // SAFETY: plain Win32 calls; the job handle is checked, then owned by `Tree`,
            // and `limits` lives for the whole call that reads it.
            unsafe {
                let job = CreateJobObjectW(null(), null());
                if job.is_null() {
                    return Err(io::Error::last_os_error());
                }
                let tree = Self(job);
                let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
                limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let set = SetInformationJobObject(
                    job,
                    JobObjectExtendedLimitInformation,
                    (&raw const limits).cast::<c_void>(),
                    size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if set == 0 {
                    return Err(io::Error::last_os_error());
                }
                if let Some(process) = process
                    && AssignProcessToJobObject(job, process.cast()) == 0
                {
                    return Err(io::Error::last_os_error());
                }
                Ok(tree)
            }
        }
    }

    /// Nothing to do: the system closes the jobs when the app goes, however it goes.
    pub fn end_all() {}

    impl Drop for Tree {
        fn drop(&mut self) {
            // SAFETY: the handle is ours and closed once.
            unsafe { CloseHandle(self.0) };
        }
    }
}

#[cfg(unix)]
mod system {
    use std::sync::{Mutex, MutexGuard};

    use super::{Child, io};

    /// The groups still held, for [`end_all`].
    static HELD: Mutex<Vec<libc::pid_t>> = Mutex::new(Vec::new());

    fn held() -> MutexGuard<'static, Vec<libc::pid_t>> {
        HELD.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// A process group of its own (start it with `process_group(0)`), that the programs it
    /// starts join.
    #[derive(Debug)]
    pub struct Tree(Option<libc::pid_t>);

    impl Tree {
        pub fn hold(child: &Child) -> io::Result<Self> {
            let group = child.id().and_then(|id| id.try_into().ok());
            held().extend(group);
            Ok(Self(group))
        }
    }

    impl Drop for Tree {
        fn drop(&mut self) {
            if let Some(group) = self.0 {
                let mut held = held();
                held.retain(|other| *other != group);
                kill(group);
            }
        }
    }

    pub fn end_all() {
        for group in held().drain(..) {
            kill(group);
        }
    }

    fn kill(group: libc::pid_t) {
        // SAFETY: only sends a signal, to a group a command of ours was started in.
        unsafe { libc::killpg(group, libc::SIGKILL) };
    }
}
