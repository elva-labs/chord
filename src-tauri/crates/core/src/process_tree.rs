//! One run of a program that is given its input, answers on its output and
//! is ended with everything it started, by a deadline.
//!
//! On Windows the program runs in a job of its own, which no process it
//! starts can leave. Elsewhere it leads a process group. A process that
//! left the group is found by its parent, or by the mark in the
//! environment each of them inherits. macOS hides the environment of the
//! programs it ships, but tells which process started each one, even once
//! that has ended. Out of reach is only a process whose environment was
//! cleared or is hidden, and whose line back to the program is gone: on
//! macOS one that was started by such a process that ended before the run
//! did, elsewhere one that outlived its parent.

use std::io::{self, Read, Write};
use std::process::{Child, Command, Stdio};
use std::sync::mpsc::{self, RecvTimeoutError};
use std::time::{Duration, Instant};

use crate::short_lived::ended;

/// How often a run looks whether the program has ended.
const LOOK: Duration = Duration::from_millis(5);

/// What a program that ended by itself in time left.
pub(crate) struct Ran {
    pub output: Vec<u8>,
    pub success: bool,
}

#[derive(Debug, PartialEq, Eq)]
pub(crate) enum Stopped {
    NotStarted,
    Late,
    /// It wrote more than the limit.
    TooLong,
    Unreadable,
}

/// Runs `command` with `input` on its standard input, and answers with its
/// output, `limit` bytes at most, once it has ended. It is late once
/// `cancel` is set too. Its errors are dropped. Nothing it started outlives the run.
pub(crate) fn run(
    mut command: Command,
    input: Vec<u8>,
    deadline: Instant,
    limit: usize,
    cancel: Option<&crate::short_lived::Cancel>,
) -> Result<Ran, Stopped> {
    if Instant::now() >= deadline {
        return Err(Stopped::Late);
    }
    command
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::null());
    let mut tree = Tree::start(command).map_err(|_| Stopped::NotStarted)?;
    let (stdin, stdout) = tree.pipes().ok_or(Stopped::NotStarted)?;
    std::thread::spawn(move || {
        let mut stdin = stdin;
        // A program may answer without reading all of its input.
        let _ = stdin.write_all(&input);
    });
    let (sender, outputs) = mpsc::channel();
    std::thread::spawn(move || {
        let mut output = Vec::new();
        let read = stdout.take(limit as u64 + 1).read_to_end(&mut output);
        let _ = sender.send(match read {
            Ok(read) if read > limit => Err(Stopped::TooLong),
            Ok(_) => Ok(output),
            Err(_) => Err(Stopped::Unreadable),
        });
    });
    let left = || deadline.saturating_duration_since(Instant::now());
    let mut output = None;
    while !tree.ended() {
        let cancelled =
            cancel.is_some_and(|cancel| cancel.load(std::sync::atomic::Ordering::SeqCst));
        if cancelled || left().is_zero() {
            return Err(Stopped::Late);
        }
        let wait = left().min(LOOK);
        if output.is_some() {
            std::thread::sleep(wait);
            continue;
        }
        match outputs.recv_timeout(wait) {
            Ok(read) => output = Some(read?),
            Err(RecvTimeoutError::Timeout) => {}
            Err(RecvTimeoutError::Disconnected) => return Err(Stopped::Unreadable),
        }
    }
    // What it left behind may hold its output open, so that goes first.
    let success = tree.finish();
    let output = match output {
        Some(output) => output,
        None => outputs.recv_timeout(left()).map_err(|_| Stopped::Late)??,
    };
    Ok(Ran { output, success })
}

/// A program and everything it started, ended when this is dropped.
pub(crate) struct Tree {
    child: Option<Child>,
    #[cfg(unix)]
    family: Family,
    #[cfg(windows)]
    job: Option<job::Job>,
}

impl Tree {
    pub(crate) fn stderr(&mut self) -> Option<std::process::ChildStderr> {
        self.child.as_mut()?.stderr.take()
    }

    fn pipes(&mut self) -> Option<(std::process::ChildStdin, std::process::ChildStdout)> {
        let child = self.child.as_mut()?;
        Some((child.stdin.take()?, child.stdout.take()?))
    }

    pub(crate) fn ended(&mut self) -> bool {
        self.child.as_mut().is_none_or(ended)
    }
}

#[cfg(unix)]
const MARK: &str = "CHORD_REVIEW_RUN";

#[cfg(unix)]
impl Tree {
    pub(crate) fn start(mut command: Command) -> io::Result<Self> {
        use std::os::unix::process::CommandExt;
        let mark = uuid::Uuid::new_v4().simple().to_string();
        let child = command.process_group(0).env(MARK, &mark).spawn()?;
        Ok(Self {
            family: Family::of(child.id(), &mark),
            child: Some(child),
        })
    }

    /// Ends what the program, itself ended, left behind, and says whether
    /// it succeeded.
    pub(crate) fn finish(&mut self) -> bool {
        let Some(mut child) = self.child.take() else {
            return false;
        };
        // The unreaped program keeps the group's id its own.
        signal_group(&child, libc::SIGKILL);
        let success = child.wait().is_ok_and(|status| status.success());
        let mut family = self.family.clone();
        std::thread::spawn(move || family.end(None));
        success
    }
}

#[cfg(unix)]
impl Drop for Tree {
    /// Stops the group at once, so nothing in it goes on and every process
    /// still has its parent, then ends the tree on a thread of its own.
    fn drop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        signal_group(&child, libc::SIGSTOP);
        let mut family = self.family.clone();
        std::thread::spawn(move || {
            family.end(Some(child.id()));
            signal_group(&child, libc::SIGKILL);
            let _ = child.wait();
            family.end(None);
        });
    }
}

#[cfg(unix)]
fn signal_group(child: &Child, signal: libc::c_int) {
    if let Ok(group) = i32::try_from(child.id()) {
        // SAFETY: the group is the child's own, made at its start, and the
        // child is not reaped yet.
        unsafe {
            libc::killpg(group, signal);
        }
    }
}

/// What tells the processes of one run from all others.
#[cfg(unix)]
#[derive(Clone)]
struct Family {
    /// The entry of the environment they inherit.
    mark: String,
    /// The ids macOS never uses twice, of the program and of what it
    /// started, as far as seen.
    #[cfg(target_os = "macos")]
    known: std::collections::HashSet<u64>,
}

#[cfg(unix)]
impl Family {
    fn of(program: u32, mark: &str) -> Self {
        #[cfg(not(target_os = "macos"))]
        let _ = program;
        Self {
            mark: format!("{MARK}={mark}"),
            #[cfg(target_os = "macos")]
            known: lineage(program).map(|(id, _)| id).into_iter().collect(),
        }
    }

    /// Those of `processes` that were started by one known to be of the
    /// run, which makes them known too.
    #[cfg(target_os = "macos")]
    fn started(&mut self, processes: impl Iterator<Item = u32>) -> std::collections::HashSet<u32> {
        let lines: Vec<_> = processes
            .filter_map(|pid| lineage(pid).map(|(id, parent)| (pid, id, parent)))
            .collect();
        loop {
            let before = self.known.len();
            for (_, id, parent) in &lines {
                if self.known.contains(parent) {
                    self.known.insert(*id);
                }
            }
            if self.known.len() == before {
                break;
            }
        }
        lines
            .into_iter()
            .filter(|(_, id, _)| self.known.contains(id))
            .map(|(pid, ..)| pid)
            .collect()
    }

    #[cfg(not(target_os = "macos"))]
    fn started(&mut self, _: impl Iterator<Item = u32>) -> std::collections::HashSet<u32> {
        std::collections::HashSet::new()
    }

    /// Kills every process of the run but `root`, whose descendants are all
    /// of it, looking again for what started meanwhile.
    fn end(&mut self, root: Option<u32>) {
        use std::collections::{HashMap, HashSet};
        use sysinfo::{Pid, ProcessRefreshKind, ProcessesToUpdate, System, UpdateKind};

        let root = root.map(Pid::from_u32);
        let own = Pid::from_u32(std::process::id());
        let mut killed = HashSet::new();
        for _ in 0..10 {
            let Ok(mut system) = System::new() else {
                return;
            };
            system.refresh_processes_specifics(
                ProcessesToUpdate::All,
                true,
                ProcessRefreshKind::nothing().with_environ(UpdateKind::Always),
            );
            let parents: HashMap<Pid, Pid> = system
                .processes()
                .iter()
                .filter_map(|(pid, process)| Some((*pid, process.parent()?)))
                .collect();
            let descends = |mut pid: Pid| {
                let mut seen = HashSet::new();
                while let Some(parent) = parents.get(&pid).filter(|_| seen.insert(pid)) {
                    if Some(*parent) == root {
                        return true;
                    }
                    pid = *parent;
                }
                false
            };
            let started = self.started(system.processes().keys().map(|pid| pid.as_u32()));
            let mut more = false;
            for (pid, process) in system.processes() {
                if *pid == own || Some(*pid) == root || process.thread_kind().is_some() {
                    continue;
                }
                if started.contains(&pid.as_u32())
                    || process.environ().iter().any(|entry| *entry == *self.mark)
                    || descends(*pid)
                {
                    process.kill();
                    more |= killed.insert((*pid, process.start_time()));
                }
            }
            if !more {
                return;
            }
        }
    }
}

/// The id of a process that no other ever has, and that of the one that
/// started it, which stays when that has ended.
#[cfg(target_os = "macos")]
fn lineage(pid: u32) -> Option<(u64, u64)> {
    /// The system's `proc_uniqidentifierinfo`.
    #[repr(C)]
    #[derive(Default)]
    struct Ids {
        image: [u8; 16],
        id: u64,
        parent: u64,
        rest: [u64; 3],
    }
    const PROC_PIDUNIQIDENTIFIERINFO: libc::c_int = 17;

    let mut ids = Ids::default();
    let size = std::mem::size_of::<Ids>() as libc::c_int;
    // SAFETY: `ids` has the layout this flavor writes, and its size is given.
    let read = unsafe {
        libc::proc_pidinfo(
            pid.try_into().ok()?,
            PROC_PIDUNIQIDENTIFIERINFO,
            0,
            std::ptr::from_mut(&mut ids).cast(),
            size,
        )
    };
    (read == size).then_some((ids.id, ids.parent))
}

#[cfg(windows)]
impl Tree {
    pub(crate) fn start(command: Command) -> io::Result<Self> {
        let (job, child) = job::start(command)?;
        Ok(Self {
            child: Some(child),
            job: Some(job),
        })
    }

    /// Ends everything in the job. Where the system does not, the job is
    /// closed, which ends it too, so waiting for the program is not for
    /// long.
    fn end(&mut self) {
        if !self.job.as_ref().is_some_and(job::Job::end) {
            self.job = None;
        }
    }

    /// Ends what the program, itself ended, left behind, and says whether
    /// it succeeded.
    pub(crate) fn finish(&mut self) -> bool {
        self.end();
        self.child
            .take()
            .is_some_and(|mut child| child.wait().is_ok_and(|status| status.success()))
    }
}

#[cfg(windows)]
impl Drop for Tree {
    fn drop(&mut self) {
        self.end();
        if let Some(mut child) = self.child.take() {
            let _ = child.wait();
        }
    }
}

#[cfg(windows)]
mod job {
    use std::io;
    use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
    use std::os::windows::process::CommandExt;
    use std::process::{Child, Command};

    use windows_sys::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, Thread32First, Thread32Next, TH32CS_SNAPTHREAD, THREADENTRY32,
    };
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{
        OpenThread, ResumeThread, CREATE_NO_WINDOW, CREATE_SUSPENDED, THREAD_SUSPEND_RESUME,
    };

    /// Everything that runs in one job. Closing it ends them too.
    pub(super) struct Job(OwnedHandle);

    impl Job {
        fn new() -> io::Result<Self> {
            // SAFETY: neither argument is needed, and the handle returned
            // is this function's to own.
            let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
            if job.is_null() {
                return Err(io::Error::last_os_error());
            }
            let job = Job(unsafe { OwnedHandle::from_raw_handle(job) });
            let mut limits = JOBOBJECT_EXTENDED_LIMIT_INFORMATION::default();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            // SAFETY: `limits` is what this class of information takes, and
            // its size is given.
            let set = unsafe {
                SetInformationJobObject(
                    job.0.as_raw_handle(),
                    JobObjectExtendedLimitInformation,
                    std::ptr::from_ref(&limits).cast(),
                    std::mem::size_of_val(&limits) as u32,
                )
            };
            if set == 0 {
                return Err(io::Error::last_os_error());
            }
            Ok(job)
        }

        /// Ends everything in it, and says whether the system did.
        pub(super) fn end(&self) -> bool {
            // SAFETY: the handle is open for as long as `self` is.
            unsafe { TerminateJobObject(self.0.as_raw_handle(), 1) != 0 }
        }

        /// The same job through a handle that may not end it.
        #[cfg(test)]
        pub(super) fn that_cannot_be_ended(self) -> Self {
            use windows_sys::Win32::Foundation::{DuplicateHandle, DUPLICATE_CLOSE_SOURCE};
            use windows_sys::Win32::System::Threading::GetCurrentProcess;
            const JOB_OBJECT_QUERY: u32 = 4;
            let mut handle = std::ptr::null_mut();
            // SAFETY: the source is given up here and closed by the call,
            // and the handle returned is this function's to own.
            unsafe {
                let source = std::os::windows::io::IntoRawHandle::into_raw_handle(self.0);
                let copied = DuplicateHandle(
                    GetCurrentProcess(),
                    source,
                    GetCurrentProcess(),
                    &mut handle,
                    JOB_OBJECT_QUERY,
                    0,
                    DUPLICATE_CLOSE_SOURCE,
                );
                assert_ne!(copied, 0, "{}", io::Error::last_os_error());
                Self(OwnedHandle::from_raw_handle(handle))
            }
        }
    }

    /// Starts `command` held, puts it in a job and lets it go, so nothing
    /// it starts is outside the job.
    pub(super) fn start(mut command: Command) -> io::Result<(Job, Child)> {
        let job = Job::new()?;
        let mut child = command
            .creation_flags(CREATE_NO_WINDOW | CREATE_SUSPENDED)
            .spawn()?;
        // SAFETY: both handles are open.
        let held =
            unsafe { AssignProcessToJobObject(job.0.as_raw_handle(), child.as_raw_handle()) };
        let going = if held == 0 {
            Err(io::Error::last_os_error())
        } else {
            resume(child.id())
        };
        if let Err(error) = going {
            let _ = child.kill();
            let _ = child.wait();
            return Err(error);
        }
        Ok((job, child))
    }

    /// Lets the threads of a process started held go.
    fn resume(process: u32) -> io::Result<()> {
        // SAFETY: the snapshot is checked before it is owned, `entry` says
        // its own size, and each thread's handle is checked and owned.
        unsafe {
            let snapshot = CreateToolhelp32Snapshot(TH32CS_SNAPTHREAD, 0);
            if snapshot as isize == -1 {
                return Err(io::Error::last_os_error());
            }
            let snapshot = OwnedHandle::from_raw_handle(snapshot);
            let mut entry = THREADENTRY32 {
                dwSize: std::mem::size_of::<THREADENTRY32>() as u32,
                ..Default::default()
            };
            let mut resumed = false;
            let mut more = Thread32First(snapshot.as_raw_handle(), &mut entry);
            while more != 0 {
                if entry.th32OwnerProcessID == process {
                    let thread = OpenThread(THREAD_SUSPEND_RESUME, 0, entry.th32ThreadID);
                    if thread.is_null() {
                        return Err(io::Error::last_os_error());
                    }
                    let thread = OwnedHandle::from_raw_handle(thread);
                    if ResumeThread(thread.as_raw_handle()) == u32::MAX {
                        return Err(io::Error::last_os_error());
                    }
                    resumed = true;
                }
                more = Thread32Next(snapshot.as_raw_handle(), &mut entry);
            }
            if resumed {
                Ok(())
            } else {
                Err(io::Error::other("the program has no thread"))
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::processes::{named, runs};
    use crate::scratch::Scratch;
    use std::path::Path;

    /// The process whose id is in `file`, once it is there.
    fn written(file: &Path) -> Option<String> {
        let text = std::fs::read_to_string(file).ok()?;
        named(text.trim().parse().ok()?)
    }

    fn wait_until_gone(name: &str) {
        let until = Instant::now() + Duration::from_secs(60);
        while runs(name) {
            assert!(Instant::now() < until, "{name} outlived the run");
            std::thread::sleep(Duration::from_millis(20));
        }
    }

    /// Perl, which macOS and Linux both have, starts a process in a session
    /// of its own and writes its id.
    #[cfg(unix)]
    fn command(file: &Path, then: &str) -> Command {
        let script = format!(
            "use POSIX; my $p = fork; if (!$p) {{ POSIX::setsid(); sleep 600; exit }} \
             open my $f, '>', \"$ARGV[0].new\"; print $f $p; close $f; \
             rename \"$ARGV[0].new\", $ARGV[0]; $| = 1; print 'said'; {then}"
        );
        let mut command = Command::new("perl");
        command.args(["-e", &script]).arg(file);
        command
    }

    #[cfg(windows)]
    fn command(file: &Path, then: &str) -> Command {
        let script = file.with_extension("ps1");
        std::fs::write(
            &script,
            format!(
                "param([string]$File)\n$p = Start-Process ping -ArgumentList '-n','600','127.0.0.1' -PassThru -WindowStyle Hidden\n\
                 [IO.File]::WriteAllText(\"$File.new\", \"$($p.Id)\")\nMove-Item \"$File.new\" $File\n\
                 [Console]::Out.Write('said')\n{then}\n"
            ),
        )
        .unwrap();
        let mut command = Command::new("powershell.exe");
        command
            .args(["-NoProfile", "-ExecutionPolicy", "Bypass", "-File"])
            .arg(script)
            .arg("-File")
            .arg(file);
        command
    }

    #[test]
    fn what_a_program_leaves_behind_is_ended_with_it() {
        let dir = Scratch::new("tree-left");
        let file = dir.join("pid");
        // It holds the output open for ten minutes, so the run ends in time
        // only once it is gone. A busy Windows machine can take more than a
        // minute to start PowerShell.
        let deadline = Instant::now() + Duration::from_secs(240);
        let ran = run(command(&file, "exit 0;"), vec![], deadline, 100, None).unwrap();
        assert!(ran.success);
        assert_eq!(ran.output, b"said");
        if let Some(left) = written(&file) {
            wait_until_gone(&left);
        }
    }

    #[test]
    fn the_whole_tree_is_ended_at_the_deadline() {
        let dir = Scratch::new("tree-late");
        // Twice as long each time the machine was too slow to start it all.
        let mut time = Duration::from_secs(2);
        for at in 0.. {
            assert!(at < 7, "the program never started");
            let file = dir.join(format!("pid-{at}"));
            let then = if cfg!(windows) {
                "Start-Sleep 600"
            } else {
                "sleep 600;"
            };
            let watched = {
                let file = file.clone();
                let until = Instant::now() + time;
                std::thread::spawn(move || {
                    while Instant::now() < until {
                        if let Some(name) = written(&file) {
                            return Some(name);
                        }
                        std::thread::sleep(Duration::from_millis(5));
                    }
                    None
                })
            };
            let ran = run(
                command(&file, then),
                vec![],
                Instant::now() + time,
                100,
                None,
            );
            assert_eq!(ran.err(), Some(Stopped::Late));
            if let Some(name) = watched.join().unwrap() {
                wait_until_gone(&name);
                return;
            }
            time *= 2;
        }
    }

    #[cfg(windows)]
    #[test]
    fn a_job_that_is_not_ended_is_closed_before_the_wait() {
        let mut command = Command::new("ping");
        command
            .args(["-n", "600", "127.0.0.1"])
            .stdout(Stdio::null());
        let mut tree = Tree::start(command).unwrap();
        let name = named(tree.child.as_ref().unwrap().id()).unwrap();
        tree.job = tree.job.take().map(job::Job::that_cannot_be_ended);
        assert!(!tree.job.as_ref().unwrap().end());
        let (sender, dropped) = mpsc::channel();
        std::thread::spawn(move || {
            drop(tree);
            let _ = sender.send(());
        });
        dropped.recv_timeout(Duration::from_secs(60)).unwrap();
        wait_until_gone(&name);
    }
}
