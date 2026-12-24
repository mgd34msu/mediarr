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
//! Every program is given a time limit and is killed when it runs over it or when the caller
//! gives up waiting.
//!
//! A program gets the environment of the application without the database password.

use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;

use crate::{Fs, FsError, Mutation, Result};

/// Names of programs that only read the files they are pointed at.
const READERS: &[&str] = &["ffprobe", "ffprobe.exe", "mediainfo", "mediainfo.exe", "fpcalc", "fpcalc.exe"];

/// Variables of the application's environment that hold the database password. Only Mediarr
/// itself has a use for them; a script of somebody else's is not given them.
const PASSWORD_VARIABLES: [&str; 2] = ["MEDIARR_POSTGRES_URL", "PGPASSWORD"];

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

/// Leaves the database password out of what a program inherits, unless it is Mediarr itself.
fn keep_password(command: &mut tokio::process::Command, program: &Path) {
    if own_program() != Some(program) {
        for name in PASSWORD_VARIABLES {
            command.env_remove(name);
        }
    }
}

async fn spawn(program: &Path, spec: Program) -> Result<ProgramOutput> {
    let fail = |source: std::io::Error| FsError::Io { op: "run", path: program.to_path_buf(), source };
    let mut command = tokio::process::Command::new(program);
    command
        .args(&spec.args)
        .stdin(std::process::Stdio::null())
        .stdout(std::process::Stdio::piped())
        .stderr(std::process::Stdio::piped())
        .kill_on_drop(true);
    keep_password(&mut command, program);
    for (name, value) in &spec.env {
        command.env(name, value);
    }
    if let Some(dir) = &spec.working_dir {
        command.current_dir(dir);
    }
    let child = command.spawn().map_err(fail)?;
    let timeout = spec.timeout.unwrap_or(DEFAULT_TIMEOUT);
    match tokio::time::timeout(timeout, child.wait_with_output()).await {
        Ok(Ok(output)) => {
            Ok(ProgramOutput { status: output.status.code(), stdout: output.stdout, stderr: output.stderr })
        }
        Ok(Err(e)) => Err(fail(e)),
        Err(_) => Err(fail(std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            format!("the program did not finish within {} seconds", timeout.as_secs()),
        ))),
    }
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
        spawn(opener, Program::new().arg(url).timeout(Duration::from_secs(30))).await.map(|_| ())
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
        use tokio::io::AsyncBufReadExt;
        if self.safe_mode() {
            return Err(self.refuse(Mutation::Execute, program));
        }
        let fail = |source: std::io::Error| FsError::Io { op: "run", path: program.to_path_buf(), source };
        let mut command = tokio::process::Command::new(program);
        command
            .args(&spec.args)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::piped())
            .stderr(std::process::Stdio::piped())
            .kill_on_drop(true);
        keep_password(&mut command, program);
        for (name, value) in &spec.env {
            command.env(name, value);
        }
        if let Some(dir) = &spec.working_dir {
            command.current_dir(dir);
        }
        let mut child = command.spawn().map_err(fail)?;
        let forward = |stream: Option<Box<dyn tokio::io::AsyncRead + Unpin + Send>>| {
            let lines = lines.clone();
            async move {
                let Some(stream) = stream else { return };
                let mut reader = tokio::io::BufReader::new(stream).lines();
                while let Ok(Some(line)) = reader.next_line().await {
                    let _ = lines.send(line);
                }
            }
        };
        let out =
            forward(child.stdout.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>));
        let err =
            forward(child.stderr.take().map(|s| Box::new(s) as Box<dyn tokio::io::AsyncRead + Unpin + Send>));
        let timeout = spec.timeout.unwrap_or(DEFAULT_TIMEOUT);
        let run = async {
            let ((), (), status) = tokio::join!(out, err, child.wait());
            status
        };
        match tokio::time::timeout(timeout, run).await {
            Ok(Ok(status)) => Ok(status.code()),
            Ok(Err(e)) => Err(fail(e)),
            Err(_) => Err(fail(std::io::Error::new(
                std::io::ErrorKind::TimedOut,
                format!("the program did not finish within {} seconds", timeout.as_secs()),
            ))),
        }
    }
}

/// The exit code of a process that asks the service wrapper to start it again: any but zero,
/// which the wrapper takes for an orderly stop.
#[cfg(not(unix))]
const RESTART_EXIT_CODE: i32 = 75;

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
