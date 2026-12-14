//! The program as the tests start it. Every test that starts the program starts it through
//! [`program`], so that a program cannot outlive the test that started it, and holds nothing
//! the test process was given.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // It starts the program: std::process.

use std::path::PathBuf;

/// What `bash` runs in front of the program. It closes every descriptor above the standard
/// three that the test process passed on (the lock of the build that runs the tests among
/// them: a program that held it would keep every other build on the machine waiting), then
/// `setpriv` asks the kernel to kill the program when the thread of the test that started it
/// ends, however that ends, and becomes the program. The program keeps the process id that
/// was started, so a signal sent to it reaches the program.
const IN_FRONT: &str = r#"setpriv=$1; shift
for fd in /proc/$$/fd/*; do
  n=${fd##*/}
  if [ "$n" -gt 2 ]; then eval "exec $n>&-"; fi
done
exec "$setpriv" --pdeathsig KILL -- "$@""#;

/// `name` on the search path of the test process, so that a program started with an emptied
/// environment is found all the same.
fn found(name: &str) -> PathBuf {
    let path = std::env::var_os("PATH").unwrap_or_default();
    std::env::split_paths(&path)
        .map(|folder| folder.join(name))
        .find(|candidate| candidate.is_file())
        .unwrap_or_else(|| panic!("{name} is not on the search path; the tests start the program through it"))
}

/// The program, ready for its arguments, environment and standard streams. For a test that
/// waits on it asynchronously, `tokio::process::Command::from` it with `kill_on_drop`.
pub fn program() -> std::process::Command {
    let mut command = std::process::Command::new(found("bash"));
    command.arg("-c").arg(IN_FRONT).arg("mediarr").arg(found("setpriv")).arg(env!("CARGO_BIN_EXE_mediarr"));
    command
}
