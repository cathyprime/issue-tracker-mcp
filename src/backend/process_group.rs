//! Linux invocation groups cover ordinary descendants that inherit the group.
//! They do not contain processes deliberately escaping with setsid/setpgid.

use std::io;

pub(super) fn configure(command: &mut tokio::process::Command) -> io::Result<()> {
    #[cfg(target_os = "linux")]
    {
        command.process_group(0);
        Ok(())
    }
    #[cfg(not(target_os = "linux"))]
    {
        let _ = command;
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "invocation-group cleanup is currently supported only on Linux",
        ))
    }
}

pub(super) struct InvocationGroup {
    id: i32,
    terminated: bool,
}

impl InvocationGroup {
    /// Call only after a successful spawn configured with process_group(0).
    pub(super) fn new(child: &tokio::process::Child) -> Self {
        let id = i32::try_from(child.id().expect("newly spawned child has a PID"))
            .expect("Linux PIDs fit pid_t");
        assert!(id > 1, "never signal all processes or our inherited group");
        Self {
            id,
            terminated: false,
        }
    }

    pub(super) fn terminate(&mut self) -> io::Result<()> {
        if self.terminated {
            return Ok(());
        }
        #[cfg(target_os = "linux")]
        {
            unsafe extern "C" {
                fn kill(pid: std::ffi::c_int, signal: std::ffi::c_int) -> std::ffi::c_int;
            }
            // SAFETY: Linux pid_t/c_int and SIGKILL=9 have these ABI values. The
            // positive ID came from our process_group(0) child; negating it targets
            // only that group, never pid 0 or -1. No pointers are passed. Call while
            // owning the child, or immediately when its exit is observed, then
            // disarm: do not retain/reuse the group ID after cleanup.
            let result = unsafe { kill(-self.id, 9) };
            if result != 0 {
                let error = io::Error::last_os_error();
                // ESRCH: the leader and all group members have already exited.
                if error.raw_os_error() != Some(3) {
                    return Err(error);
                }
            }
            self.terminated = true;
            Ok(())
        }
        #[cfg(not(target_os = "linux"))]
        {
            let _ = self.id;
            Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "invocation-group cleanup is unavailable",
            ))
        }
    }
}

impl Drop for InvocationGroup {
    fn drop(&mut self) {
        // Also contain descendants if the supervisor unwinds or the runtime drops it.
        let _ = self.terminate();
    }
}
