//! External programs, through the gate.
//!
//! A child process can change files and talk to the network without passing either gate, so
//! programs are started here and nowhere else. There are two ways in:
//!
//! - [`Fs::run_reader`] starts a program that only reads what it is given: media analysis
//!   (`ffprobe`). It runs in safe mode too, but only when the program is one the gate knows to
//!   be a reader, by its file name.
//! - [`Fs::run_program`] starts anything else the user configured, such as a custom script for
//!   notifications or for importing. In safe mode it is refused before anything is started.
//!
//! Every program is given a time limit. When it runs over it, or when the caller gives up
//! waiting, it is ended together with everything it started. What a program that ended by
//! itself left running goes on.
//!
//! A program gets the environment of the application without the database password.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::Duration;

use tokio::io::{AsyncBufReadExt, AsyncRead, AsyncReadExt};
use tokio::task::JoinHandle;

use crate::{Fs, FsError, Mutation, Result};

/// Names of programs that only read the files they are pointed at.
const READERS: &[&str] = &["ffprobe", "ffprobe.exe", "mediainfo", "mediainfo.exe", "fpcalc", "fpcalc.exe"];

/// Variables of the application's environment that hold the database password. Only Mediarr
/// itself has a use for them; a script of somebody else's is not given them.
const PASSWORD_VARIABLES: [&str; 2] = ["MEDIARR_POSTGRES_URL", "PGPASSWORD"];

/// Takes out of the environment of somebody else's program what is meant for Mediarr alone.
fn leave_out_own_variables(command: &mut tokio::process::Command) {
    for name in PASSWORD_VARIABLES {
        command.env_remove(name);
    }
    // Whoever starts Mediarr may have set the number of arenas for what it starts as well.
    if std::env::var_os(ARENAS_LIMITED).is_some() {
        command.env_remove(ARENAS).env_remove(ARENAS_LIMITED);
    }
}

/// How long the output of a program that has ended is still waited for. Something it left
/// running may hold the output open for as long as it likes.
const OUTPUT_GRACE: Duration = Duration::from_secs(2);

/// What a program printed and how it ended.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProgramOutput {
    /// The exit code; `None` when the program was ended by a signal.
    pub status: Option<i32>,
    pub stdout: Vec<u8>,
    pub stderr: Vec<u8>,
}

impl ProgramOutput {
    pub fn success(&self) -> bool {
        self.status == Some(0)
    }

    pub fn stdout_text(&self) -> String {
        String::from_utf8_lossy(&self.stdout).into_owned()
    }

    pub fn stderr_text(&self) -> String {
        String::from_utf8_lossy(&self.stderr).into_owned()
    }
}

/// A program to run: the program, its arguments and the environment it gets on top of the
/// application's own (see the module).
#[derive(Debug, Clone, Default)]
pub struct Program {
    pub args: Vec<OsString>,
    /// Variables added to the environment.
    pub env: Vec<(String, String)>,
    /// The folder the program starts in.
    pub working_dir: Option<std::path::PathBuf>,
    pub timeout: Option<Duration>,
}

impl Program {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn arg(mut self, arg: impl Into<OsString>) -> Self {
        self.args.push(arg.into());
        self
    }

    pub fn args<I, S>(mut self, args: I) -> Self
    where
        I: IntoIterator<Item = S>,
        S: Into<OsString>,
    {
        self.args.extend(args.into_iter().map(Into::into));
        self
    }

    pub fn env(mut self, name: impl Into<String>, value: impl Into<String>) -> Self {
        self.env.push((name.into(), value.into()));
        self
    }

    pub fn timeout(mut self, timeout: Duration) -> Self {
        self.timeout = Some(timeout);
        self
    }

    pub fn working_dir(mut self, dir: impl Into<std::path::PathBuf>) -> Self {
        self.working_dir = Some(dir.into());
        self
    }
}

/// How long a program may run when the caller did not say.
const DEFAULT_TIMEOUT: Duration = Duration::from_secs(300);

fn is_reader(program: &Path) -> bool {
    program
        .file_name()
        .and_then(|n| n.to_str())
        .is_some_and(|name| READERS.iter().any(|r| r.eq_ignore_ascii_case(name)))
}

impl Fs {
    /// Runs a program that only reads, such as `ffprobe`. Allowed in safe mode only for the
    /// programs the gate knows to be readers.
    pub async fn run_reader(&self, program: &Path, spec: Program) -> Result<ProgramOutput> {
        if self.safe_mode() && !is_reader(program) {
            return Err(self.refuse(Mutation::Execute, program));
        }
        spawn(program, spec).await
    }

    /// Runs a program the user configured. Refused in safe mode.
    pub async fn run_program(&self, program: &Path, spec: Program) -> Result<ProgramOutput> {
        if self.safe_mode() {
            return Err(self.refuse(Mutation::Execute, program));
        }
        spawn(program, spec).await
    }
}

/// The path this process was started from. An update puts the new program there, and runs it
/// from there to see that it starts.
fn own_program() -> Option<&'static Path> {
    static STARTED_FROM: OnceLock<Option<PathBuf>> = OnceLock::new();
    STARTED_FROM
        .get_or_init(|| {
            let path = std::env::current_exe().ok()?;
            // A program replaced on disk while it runs is listed with this note on Linux.
            match path.to_str().and_then(|text| text.strip_suffix(" (deleted)")) {
                Some(stripped) => Some(PathBuf::from(stripped)),
                None => Some(path),
            }
        })
        .as_deref()
}

/// Notes where this process was started from while the file there is still the one it runs.
pub(crate) fn note_own_program() {
    let _ = own_program();
}

fn command(program: &Path, spec: &Program) -> tokio::process::Command {
    let mut command = tokio::process::Command::new(program);
    command
        .args(&spec.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    if own_program() != Some(program) {
        leave_out_own_variables(&mut command);
    }
    for (name, value) in &spec.env {
        command.env(name, value);
    }
    if let Some(dir) = &spec.working_dir {
        command.current_dir(dir);
    }
    // A group of its own, so that what it starts can be ended with it.
    #[cfg(unix)]
    command.process_group(0);
    command
}

/// A program that was started, with everything it starts. Dropped before the program has
/// ended, it ends them all: `kill_on_drop` ends only the program itself.
struct Running(Option<u32>);

impl Running {
    /// The program has ended by itself; what it left running stays.
    fn ended(&mut self) {
        self.0 = None;
    }

    fn end(&mut self) {
        let Some(id) = self.0.take() else { return };
        #[cfg(unix)]
        if let Some(group) = i32::try_from(id).ok().and_then(rustix::process::Pid::from_raw) {
            // Fails only when nothing of the group is left.
            let _ = rustix::process::kill_process_group(group, rustix::process::Signal::KILL);
        }
        // Windows finds what a program started through the program, so this comes before the
        // program itself is ended.
        #[cfg(windows)]
        {
            let _ = std::process::Command::new("taskkill")
                .args(["/T", "/F", "/PID", &id.to_string()])
                .stdout(std::process::Stdio::null())
                .stderr(std::process::Stdio::null())
                .status();
        }
    }
}

impl Drop for Running {
    fn drop(&mut self) {
        self.end();
    }
}

/// Reads a stream to its end in a task of its own and hands what comes to `take`. It reads on
/// after the caller has what it waited for, because something left running that writes into a
/// closed pipe would be ended by that.
fn read_on(
    stream: Option<impl AsyncRead + Unpin + Send + 'static>,
    mut take: impl FnMut(&[u8]) + Send + 'static,
) -> JoinHandle<()> {
    tokio::spawn(async move {
        let Some(stream) = stream else { return };
        let mut stream = tokio::io::BufReader::new(stream);
        let mut line = Vec::new();
        loop {
            line.clear();
            // Line by line, and a part at a time of a line without end.
            match (&mut stream).take(64 * 1024).read_until(b'\n', &mut line).await {
                Ok(0) | Err(_) => return,
                Ok(_) => take(&line),
            }
        }
    })
}

/// Waits for the rest of the output of a program that has ended, for a short time.
async fn rest_of(out: JoinHandle<()>, err: JoinHandle<()>) {
    let _ = tokio::time::timeout(OUTPUT_GRACE, async {
        let _ = tokio::join!(out, err);
    })
    .await;
}

/// Runs a started program to its end, or ends it when the time is up.
async fn finish(
    program: &Path,
    mut child: tokio::process::Child,
    mut running: Running,
    timeout: Duration,
) -> Result<std::process::ExitStatus> {
    let fail =
        |source: std::io::Error| FsError::Io { op: "run", path: program.to_path_buf(), to: None, source };
    match tokio::time::timeout(timeout, child.wait()).await {
        Ok(status) => {
            let status = status.map_err(fail)?;
            running.ended();
            Ok(status)
        }
        Err(_) => {
            running.end();
            // Waits until it is gone.
            let _ = child.kill().await;
            Err(fail(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("the program did not finish within {} seconds", timeout.as_secs()),
            )))
        }
    }
}

/// What a program has printed so far; `None` once it has been taken.
type Printed = Arc<Mutex<Option<Vec<u8>>>>;

fn keep(stream: Option<impl AsyncRead + Unpin + Send + 'static>) -> (Printed, JoinHandle<()>) {
    let printed: Printed = Arc::new(Mutex::new(Some(Vec::new())));
    let into = printed.clone();
    let reader = read_on(stream, move |part| {
        if let Some(all) = into.lock().unwrap_or_else(|e| e.into_inner()).as_mut() {
            all.extend_from_slice(part);
        }
    });
    (printed, reader)
}

fn taken(printed: &Printed) -> Vec<u8> {
    printed.lock().unwrap_or_else(|e| e.into_inner()).take().unwrap_or_default()
}

async fn spawn(program: &Path, spec: Program) -> Result<ProgramOutput> {
    let fail =
        |source: std::io::Error| FsError::Io { op: "run", path: program.to_path_buf(), to: None, source };
    let mut child = command(program, &spec).spawn().map_err(fail)?;
    // Declared after the child, so dropped before it.
    let running = Running(child.id());
    let (stdout, out) = keep(child.stdout.take());
    let (stderr, err) = keep(child.stderr.take());
    let status = finish(program, child, running, spec.timeout.unwrap_or(DEFAULT_TIMEOUT)).await?;
    rest_of(out, err).await;
    Ok(ProgramOutput { status: status.code(), stdout: taken(&stdout), stderr: taken(&stderr) })
}

impl Fs {
    /// Opens `url` in the desktop's default browser. Refused in safe mode, like every program
    /// that is not a reader.
    pub async fn open_in_browser(&self, url: &str) -> Result<()> {
        let opener: &Path = if cfg!(target_os = "windows") {
            Path::new("explorer.exe")
        } else if cfg!(target_os = "macos") {
            Path::new("open")
        } else {
            Path::new("xdg-open")
        };
        if self.safe_mode() {
            return Err(self.refuse(Mutation::Execute, opener));
        }
        // Not ended with its group, whatever happens: on some desktops the opener becomes the
        // browser, or stays for as long as it is open.
        let mut command = tokio::process::Command::new(opener);
        command
            .arg(url)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        leave_out_own_variables(&mut command);
        let fail =
            |source: std::io::Error| FsError::Io { op: "run", path: opener.to_path_buf(), to: None, source };
        let mut child = command.spawn().map_err(fail)?;
        match tokio::time::timeout(Duration::from_secs(30), child.wait()).await {
            Ok(status) => status.map(|_| ()).map_err(fail),
            Err(_) => Ok(()),
        }
    }
}

impl Fs {
    /// Runs a program the user asked for, as [`Fs::run_program`] does, and hands every line it
    /// prints (standard output and standard error alike) to `lines` as it comes, for a long
    /// job whose progress is shown while it runs, such as a build. Returns the exit code;
    /// `None` when the program was ended by a signal. Refused in safe mode.
    pub async fn run_program_lines(
        &self,
        program: &Path,
        spec: Program,
        lines: tokio::sync::mpsc::UnboundedSender<String>,
    ) -> Result<Option<i32>> {
        if self.safe_mode() {
            return Err(self.refuse(Mutation::Execute, program));
        }
        let fail =
            |source: std::io::Error| FsError::Io { op: "run", path: program.to_path_buf(), to: None, source };
        let mut child = command(program, &spec).spawn().map_err(fail)?;
        let running = Running(child.id());
        // Taken away at the end, so that nothing comes after this call has returned.
        let lines = Arc::new(Mutex::new(Some(lines)));
        let send = || {
            let lines = lines.clone();
            move |line: &[u8]| {
                if let Some(lines) = lines.lock().unwrap_or_else(|e| e.into_inner()).as_ref() {
                    let line = String::from_utf8_lossy(line);
                    let _ = lines.send(line.trim_end_matches(['\r', '\n']).to_string());
                }
            }
        };
        let out = read_on(child.stdout.take(), send());
        let err = read_on(child.stderr.take(), send());
        let status = finish(program, child, running, spec.timeout.unwrap_or(DEFAULT_TIMEOUT)).await;
        if status.is_ok() {
            rest_of(out, err).await;
        }
        lines.lock().unwrap_or_else(|e| e.into_inner()).take();
        Ok(status?.code())
    }
}

/// The exit code of a process that asks the service wrapper to start it again: any but zero,
/// which the wrapper takes for an orderly stop.
#[cfg(not(unix))]
const RESTART_EXIT_CODE: i32 = 75;

/// How many memory arenas glibc makes at most, which it reads once, when a program starts.
const ARENAS: &str = "MALLOC_ARENA_MAX";

/// Says that [`limit_memory_arenas`] has started this program again. glibc takes its own variable
/// away from a program that was given capabilities (`setcap`), which by that one alone would be
/// started again for ever.
const ARENAS_LIMITED: &str = "MEDIARR_ARENAS_LIMITED";

/// Makes this program keep less memory than it once used. By default glibc has up to eight
/// arenas for each processor and keeps in each what was ever freed there. The pages of a library
/// of tens of thousands of titles take hundreds of megabytes for a moment, on whichever thread is
/// free, until the process holds ten gigabytes and more; with fewer arenas what one page has freed
/// serves the next. Threads that ask at the same moment wait for each other: with two arenas the
/// largest pages took twice as long on 22 processors, with eight about as long as without a limit.
/// The number can only be given from outside, so where nobody has set one the program starts again
/// in its own place, with the same process id. To be called first of all, before anything is open.
/// Does nothing with other C libraries, and when starting again fails.
pub fn limit_memory_arenas() {
    #[cfg(all(target_os = "linux", target_env = "gnu"))]
    {
        use std::os::unix::process::CommandExt;
        if [ARENAS, ARENAS_LIMITED].iter().any(|name| std::env::var_os(name).is_some()) {
            return;
        }
        let Ok(program) = std::env::current_exe() else { return };
        // Started through the loader of the C library (`ld-linux-x86-64.so.2 ./mediarr`), the running
        // program is the loader, which would take the options for its own.
        let name = program.file_name().unwrap_or_default().to_string_lossy();
        if name.starts_with("ld-") || name.starts_with("ld.") {
            return;
        }
        let mut arguments = std::env::args_os();
        let mut command = std::process::Command::new(program);
        if let Some(name) = arguments.next() {
            command.arg0(name);
        }
        let arenas = std::thread::available_parallelism().map_or(2, |n| n.get().clamp(2, 8)).to_string();
        // Returns only when it could not be started; this process then goes on as it is.
        let _ = command.args(arguments).env(ARENAS, arenas).env(ARENAS_LIMITED, "true").exec();
    }
}

/// Starts this program again, with the arguments it was started with, in place of the running
/// process: on Unix the process image is replaced, keeping its process id for the service
/// manager; elsewhere a new process is started and this one ends. Run as a Windows service
/// through WinSW, this process ends with an exit code that makes the service start again
/// instead: a process started from here would run outside the service, which would count as
/// stopped and could not stop it. Returns only when the new program could not be started, with
/// the reason. Called after the application has closed its database and let go of its data
/// directory.
pub fn restart_current_process() -> std::io::Error {
    match std::env::current_exe() {
        Ok(program) => restart_as(&program),
        Err(error) => error,
    }
}

/// As [`restart_current_process`], starting the program at `program` instead: after an
/// update has put a new program where this one was started from, that is the one to start,
/// while this process's own file is the old one under another name.
pub fn restart_as(program: &Path) -> std::io::Error {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    let mut command = std::process::Command::new(program);
    command.args(args);
    #[cfg(unix)]
    {
        use std::os::unix::process::CommandExt;
        command.exec()
    }
    #[cfg(not(unix))]
    {
        // Set by WinSW for the program it runs. The service starts the program it is set up
        // for, which is this one's path, where an update puts the new program.
        if std::env::var_os("WINSW_SERVICE_ID").is_some() {
            std::process::exit(RESTART_EXIT_CODE);
        }
        match command.spawn() {
            Ok(_) => std::process::exit(0),
            Err(error) => error,
        }
    }
}
