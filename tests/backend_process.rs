use std::{
    io::{Read, Write},
    path::PathBuf,
    sync::atomic::{AtomicU64, Ordering},
    time::Duration,
};

use issue_tracker_mcp::{
    backend::process::{
        Cancellation, CommandSpec, ProcessLimits, ProcessRunner, TokioProcessRunner,
    },
    model::{CommandCategory, Completion, FailureKind},
};

static NEXT: AtomicU64 = AtomicU64::new(0);

fn scratch() -> PathBuf {
    loop {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("target")
            .join(format!(
                "backend-process-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
        match std::fs::create_dir(&path) {
            Ok(()) => return path,
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => panic!("cannot create fresh fixture: {error}"),
        }
    }
}

fn command(input: &[u8], directory: &std::path::Path) -> CommandSpec {
    let program = std::env::current_exe().unwrap();
    CommandSpec {
        git_directory: program.parent().unwrap().to_owned(),
        repository: None,
        program,
        cwd: directory.to_owned(),
        args: ["--exact", "process_child", "--ignored", "--nocapture"]
            .map(Into::into)
            .into(),
        stdin: input.into(),
        category: CommandCategory::Create,
        limits: ProcessLimits {
            timeout: Duration::from_secs(3),
            ..ProcessLimits::default()
        },
    }
}

// A self-contained executable fixture: no shell, Python, downloads, or unbounded helper.
#[test]
#[ignore = "invoked only as a bounded child by the process tests"]
#[expect(
    clippy::zombie_processes,
    reason = "leader-exit fixtures intentionally orphan the descendant; the isolated subreaper fixture kills and explicitly reaps it"
)]
fn process_child() {
    let mut input = String::new();
    std::io::stdin().read_to_string(&mut input).unwrap();
    let (mode, content) = input.split_once('\n').unwrap_or(("", ""));
    match mode {
        "echo" => {
            println!("STDIN:{content}");
            eprintln!("STDERR:{content}");
            println!("CWD:{}", std::env::current_dir().unwrap().display());
            for name in [
                "GIT_TERMINAL_PROMPT",
                "GIT_EDITOR",
                "GIT_PAGER",
                "GIT_NO_LAZY_FETCH",
            ] {
                println!("ENV:{name}={}", std::env::var(name).unwrap());
            }
        }
        "sleep" => {
            std::fs::write(content, std::process::id().to_string()).unwrap();
            println!("MUTATION-MAY-HAVE-HAPPENED");
            std::io::stdout().flush().unwrap();
            std::thread::sleep(Duration::from_secs(10));
        }
        "stdout" => {
            std::io::stdout().write_all(&vec![b'x'; 200_000]).unwrap();
        }
        "stderr" => {
            std::io::stderr().write_all(&vec![b'x'; 200_000]).unwrap();
        }
        "exit" => {
            eprintln!("exit evidence");
            std::process::exit(7);
        }
        "parent" | "parent-exits" | "parent-exits-closed" => {
            std::fs::write("leader-pid", std::process::id().to_string()).unwrap();
            let mut command = std::process::Command::new(std::env::current_exe().unwrap());
            command
                .args(["--exact", "process_grandchild", "--ignored", "--nocapture"])
                .stdin(std::process::Stdio::null());
            if mode == "parent-exits-closed" {
                command
                    .stdout(std::process::Stdio::null())
                    .stderr(std::process::Stdio::null());
            }
            let mut child = command.spawn().unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(2);
            while !std::path::Path::new("descendant-pid").exists() {
                assert!(
                    std::time::Instant::now() < deadline,
                    "descendant did not start"
                );
                std::thread::sleep(Duration::from_millis(5));
            }
            if mode == "parent" {
                child.wait().unwrap();
            }
        }
        _ => (),
    }
}

#[test]
#[ignore = "invoked as a descendant by the isolated lifecycle fixture"]
fn process_grandchild() {
    std::fs::write("descendant-pid", std::process::id().to_string()).unwrap();
    let deadline = std::time::Instant::now() + Duration::from_secs(3);
    while std::time::Instant::now() < deadline {
        if std::path::Path::new("allow-write").exists() {
            std::fs::write("late-write", "descendant wrote after cleanup").unwrap();
            return;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
#[ignore = "invoked in a separate process to isolate test-only subreaper state"]
async fn process_group_fixture() {
    unsafe extern "C" {
        fn prctl(option: std::ffi::c_int, ...) -> std::ffi::c_int;
        fn waitpid(
            pid: std::ffi::c_int,
            status: *mut std::ffi::c_int,
            options: std::ffi::c_int,
        ) -> std::ffi::c_int;
    }
    // SAFETY: Linux PR_SET_CHILD_SUBREAPER=36, with correctly sized unsigned long
    // varargs and no pointers. This affects ONLY this disposable helper process,
    // not the test runner/server. It lets us reap our own orphaned grandchildren.
    assert_eq!(unsafe { prctl(36, 1usize, 0usize, 0usize, 0usize) }, 0);
    let root = std::env::current_dir().unwrap();
    for mode in [
        "timeout",
        "cancel",
        "drop",
        "parent-exits",
        "parent-exits-closed",
    ] {
        let directory = root.join(mode);
        std::fs::create_dir(&directory).unwrap();
        let parent_mode = if mode.starts_with("parent-exits") {
            mode
        } else {
            "parent"
        };
        let mut spec = command(format!("{parent_mode}\n").as_bytes(), &directory);
        spec.limits.timeout = Duration::from_millis(300);
        let cancel = Cancellation::default();
        let task_cancel = cancel.clone();
        let task =
            tokio::spawn(async move { TokioProcessRunner::default().run(spec, task_cancel).await });
        let descendant = wait_for_pid(&directory.join("descendant-pid")).await;
        let leader = wait_for_pid(&directory.join("leader-pid")).await;
        match mode {
            "cancel" => cancel.cancel(),
            "drop" => task.abort(),
            _ => (),
        }
        match task.await {
            Err(error) if mode == "drop" => assert!(error.is_cancelled()),
            Ok(Err(error)) if mode == "timeout" => assert_eq!(error.kind, FailureKind::Timeout),
            Ok(Err(error)) if mode == "cancel" => assert_eq!(error.kind, FailureKind::Cancelled),
            Ok(Ok(evidence)) if mode.starts_with("parent-exits") => {
                assert_eq!(evidence.exit_code, Some(0))
            }
            other => panic!("unexpected {mode} outcome: {other:?}"),
        }
        assert_reaped(leader).await;
        // A surviving descendant would now perform a write after the invocation.
        std::fs::write(directory.join("allow-write"), "go").unwrap();
        let status = tokio::time::timeout(Duration::from_secs(2), async {
            loop {
                let mut status = 0;
                // SAFETY: positive, exact PID of our adopted fixture descendant;
                // status points to writable c_int storage; Linux WNOHANG=1.
                let result = unsafe { waitpid(i32::try_from(descendant).unwrap(), &mut status, 1) };
                if result > 0 {
                    break status;
                }
                assert_eq!(
                    result,
                    0,
                    "waitpid failed: {}",
                    std::io::Error::last_os_error()
                );
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
        })
        .await
        .expect("descendant survived invocation cleanup");
        assert_eq!(
            status & 0x7f,
            9,
            "{mode}: descendant was not killed by SIGKILL"
        );
        assert!(
            !directory.join("late-write").exists(),
            "{mode}: descendant wrote after cleanup"
        );
    }
}

#[cfg(target_os = "linux")]
#[tokio::test]
async fn invocation_groups_stop_descendants_including_after_the_leader_exits() {
    let mut spec = command(b"", &scratch());
    spec.args[1] = "process_group_fixture".into();
    spec.limits.timeout = Duration::from_secs(12);
    let result = TokioProcessRunner::default()
        .run(spec, Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        result.exit_code,
        Some(0),
        "{}\n{}",
        String::from_utf8_lossy(&result.stdout),
        String::from_utf8_lossy(&result.stderr)
    );
}

#[test]
#[ignore = "invoked by the large-input early-rejection test"]
fn process_child_rejects_input() {
    eprintln!("Error: the repository you want to access is already locked by the process pid 123");
    std::process::exit(1);
}

#[tokio::test]
async fn large_input_early_rejection_retains_complete_exit_and_diagnostics() {
    let mut spec = command(&vec![b'x'; 1024 * 1024], &scratch());
    spec.args[1] = "process_child_rejects_input".into();
    let error = TokioProcessRunner::default()
        .run(spec, Cancellation::default())
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind, error.evidence.exit_code),
        (FailureKind::StdinFailed, Some(1))
    );
    assert_eq!(
        error.evidence.stderr,
        b"Error: the repository you want to access is already locked by the process pid 123\n"
    );
    assert!(error.evidence.stdout_complete && error.evidence.stderr_complete);
    assert_eq!(error.evidence.completion, Completion::MayHaveApplied);
}

#[test]
#[ignore = "invoked only as a bounded child by the blocked-stdin test"]
fn process_child_stalls_input() {
    println!("WAITING-WITHOUT-READING");
    std::io::stdout().flush().unwrap();
    std::thread::sleep(Duration::from_secs(10));
}

#[tokio::test]
async fn a_full_stdin_pipe_cannot_bypass_the_deadline() {
    let mut spec = command(&vec![b'x'; 1024 * 1024], &scratch());
    spec.args[1] = "process_child_stalls_input".into();
    spec.limits.timeout = Duration::from_millis(400);
    let error = TokioProcessRunner::default()
        .run(spec, Cancellation::default())
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind, error.evidence.completion),
        (FailureKind::Timeout, Completion::MayHaveApplied)
    );
    assert!(String::from_utf8_lossy(&error.evidence.stdout).contains("WAITING-WITHOUT-READING"));
}

async fn wait_for_pid(path: &std::path::Path) -> u32 {
    tokio::time::timeout(Duration::from_secs(2), async {
        loop {
            if let Ok(value) = std::fs::read_to_string(path)
                && let Ok(pid) = value.parse()
            {
                return pid;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("child never reached its ready point")
}

#[cfg(target_os = "linux")]
async fn assert_reaped(pid: u32) {
    tokio::time::timeout(Duration::from_secs(2), async {
        while PathBuf::from(format!("/proc/{pid}")).exists() {
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    })
    .await
    .expect("child is still alive or unreaped");
}

#[tokio::test]
async fn runner_closes_stdin_captures_streams_separately_and_sets_environment() {
    let directory = scratch();
    let result = TokioProcessRunner::default()
        .run(
            command(b"echo\n--literal \r\n text", &directory),
            Cancellation::default(),
        )
        .await
        .unwrap();
    let stdout = String::from_utf8(result.stdout).unwrap();
    assert!(stdout.contains("STDIN:--literal \r\n text"));
    assert!(stdout.contains(&format!("CWD:{}", directory.display())));
    assert!(stdout.contains("ENV:GIT_TERMINAL_PROMPT=0"));
    assert!(stdout.contains("ENV:GIT_EDITOR=true"));
    assert!(stdout.contains("ENV:GIT_PAGER=cat"));
    assert!(stdout.contains("ENV:GIT_NO_LAZY_FETCH=1"));
    assert_eq!(
        String::from_utf8(result.stderr).unwrap(),
        "STDERR:--literal \r\n text\n"
    );
}

#[tokio::test]
async fn runner_reports_nonzero_exit_without_discarding_stderr() {
    let result = TokioProcessRunner::default()
        .run(command(b"exit\n", &scratch()), Cancellation::default())
        .await
        .unwrap();
    assert_eq!(
        (result.exit_code, result.stderr, result.completion),
        (
            Some(7),
            b"exit evidence\n".to_vec(),
            Completion::MayHaveApplied
        )
    );
}

#[tokio::test]
async fn missing_executable_did_not_start() {
    let directory = scratch();
    let mut spec = command(b"", &directory);
    spec.program = directory.join("nonexistent-executable");
    let error = TokioProcessRunner::default()
        .run(spec, Cancellation::default())
        .await
        .unwrap_err();
    assert_eq!(
        (
            error.kind,
            error.evidence.spawned,
            error.evidence.completion
        ),
        (
            FailureKind::ExecutableUnavailable,
            false,
            Completion::NotStarted
        )
    );
}

#[tokio::test]
async fn both_output_streams_are_bounded_independently() {
    for stream in ["stdout", "stderr"] {
        let mut spec = command(format!("{stream}\n").as_bytes(), &scratch());
        spec.limits.stdout_bytes = 1024;
        spec.limits.stderr_bytes = 2048;
        let error = TokioProcessRunner::default()
            .run(spec, Cancellation::default())
            .await
            .unwrap_err();
        assert_eq!(error.kind, FailureKind::OutputLimit);
        assert!(error.evidence.stdout.len() <= 1024 && error.evidence.stderr.len() <= 2048);
        assert_eq!(
            (error.evidence.stdout_limited, error.evidence.stderr_limited),
            (stream == "stdout", stream == "stderr")
        );
    }
}

#[tokio::test]
async fn timeout_preserves_possible_mutation_and_reaps_child() {
    let directory = scratch();
    let ready = directory.join("ready");
    let mut spec = command(format!("sleep\n{}", ready.display()).as_bytes(), &directory);
    spec.limits.timeout = Duration::from_millis(400);
    let error = TokioProcessRunner::default()
        .run(spec, Cancellation::default())
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind, error.evidence.completion),
        (FailureKind::Timeout, Completion::MayHaveApplied)
    );
    assert!(String::from_utf8_lossy(&error.evidence.stdout).contains("MUTATION-MAY-HAVE-HAPPENED"));
    #[cfg(target_os = "linux")]
    assert_reaped(wait_for_pid(&ready).await).await;
}

#[tokio::test]
async fn cancellation_before_spawn_has_not_started_evidence() {
    let cancel = Cancellation::default();
    cancel.cancel();
    let error = TokioProcessRunner::default()
        .run(command(b"exit\n", &scratch()), cancel)
        .await
        .unwrap_err();
    assert_eq!(
        (error.kind, error.evidence.completion),
        (FailureKind::Cancelled, Completion::NotStarted)
    );
}

#[tokio::test]
async fn explicit_cancellation_returns_evidence_after_reaping() {
    let directory = scratch();
    let ready = directory.join("ready");
    let spec = command(format!("sleep\n{}", ready.display()).as_bytes(), &directory);
    let cancel = Cancellation::default();
    let child_cancel = cancel.clone();
    let task =
        tokio::spawn(async move { TokioProcessRunner::default().run(spec, child_cancel).await });
    let pid = wait_for_pid(&ready).await;
    cancel.cancel();
    let error = task.await.unwrap().unwrap_err();
    assert_eq!(
        (error.kind, error.evidence.completion),
        (FailureKind::Cancelled, Completion::MayHaveApplied)
    );
    #[cfg(target_os = "linux")]
    assert_reaped(pid).await;
}

#[tokio::test]
async fn dropping_a_call_still_kills_and_reaps_its_child() {
    let directory = scratch();
    let ready = directory.join("ready");
    let spec = command(format!("sleep\n{}", ready.display()).as_bytes(), &directory);
    let task = tokio::spawn(async move {
        TokioProcessRunner::default()
            .run(spec, Cancellation::default())
            .await
    });
    let pid = wait_for_pid(&ready).await;
    task.abort();
    assert!(task.await.unwrap_err().is_cancelled());
    #[cfg(target_os = "linux")]
    assert_reaped(pid).await;
}
