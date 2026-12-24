//! PGP for request email (upstream Seerr's `pgpKey` of a user and `pgpPrivateKey` of the email
//! agent): the text of a message is encrypted to the user's public key and signed with the
//! installation's private key, by the `gpg` program on this machine.
//!
//! Each message gets a keyring of its own in a folder of the data directory, which is removed
//! when the message is made or given up; what a stopped process left is removed at the next
//! start. Nothing is kept in the user's own keyring. Like every program,
//! `gpg` is not started in safe mode: email that has to be encrypted is then not sent.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use mediarr_fs::{Fs, Program, ProgramOutput};

use crate::error::{Error, Result};
use crate::fields::Cfg;
use crate::model::Ctx;

const GPG: &str = "gpg";

/// Set while gpg could not be started the last time it was asked for.
static MISSING: AtomicBool = AtomicBool::new(false);

fn unique() -> String {
    let mut bytes = [0u8; 8];
    if getrandom::fill(&mut bytes).is_err() {
        let nanos = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or_default();
        return format!("{nanos:x}");
    }
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

async fn gpg(ctx: &Ctx, home: &Path, args: &[&str]) -> Result<String> {
    let mut program = Program::new()
        .arg("--homedir")
        .arg(home.as_os_str())
        .args(["--batch", "--yes", "--no-tty", "--quiet"])
        .timeout(Duration::from_secs(60));
    program = program.args(args.iter().copied());
    let output = run(ctx, program).await?;
    if output.success() {
        return Ok(output.stdout_text());
    }
    let said: String = output.stderr_text().trim().chars().take(300).collect();
    Err(Error::service("gpg", if said.is_empty() { "it failed".into() } else { said }))
}

/// Runs gpg. That it cannot be started is a failure to show, not a fault of this program's:
/// whoever runs the installation has to put it there.
async fn run(ctx: &Ctx, program: Program) -> Result<ProgramOutput> {
    let outcome = ctx.fs.run_program(Path::new(GPG), program).await;
    if let Err(error) = &outcome
        && !error.is_safe_mode()
    {
        MISSING.store(true, Ordering::Relaxed);
        return Err(Error::service("gpg", format!("it could not be started; install GnuPG ({error})")));
    }
    MISSING.store(false, Ordering::Relaxed);
    Ok(outcome?)
}

/// Whether gpg is known to be missing: since the last message that needed it, or, where
/// `needed` says that mail will need it, as of now.
pub async fn missing(ctx: &Ctx, needed: bool) -> bool {
    if needed || MISSING.load(Ordering::Relaxed) {
        // What safe mode refuses says nothing about the program.
        let _ = run(ctx, Program::new().arg("--version").timeout(Duration::from_secs(30))).await;
    }
    MISSING.load(Ordering::Relaxed)
}

/// The folder of one message's keyring. It holds the text in the clear, and the private key
/// with its passphrase, so it also goes when whoever waits for the message gives up.
struct Keyring {
    fs: Fs,
    home: PathBuf,
    removed: bool,
}

impl Keyring {
    async fn remove(mut self) {
        remove_folder(&self.fs, &self.home).await;
        self.removed = true;
    }
}

impl Drop for Keyring {
    fn drop(&mut self) {
        if !self.removed
            && let Ok(runtime) = tokio::runtime::Handle::try_current()
        {
            let (fs, home) = (self.fs.clone(), std::mem::take(&mut self.home));
            runtime.spawn(async move { remove_folder(&fs, &home).await });
        }
    }
}

async fn remove_folder(fs: &Fs, folder: &Path) {
    if let Err(error) = fs.remove_dir_all(folder).await {
        tracing::warn!(%error, "the keyring of a message could not be removed");
    }
}

/// Removes the keyrings of messages that a process was stopped in the middle of. Only for the
/// start, when no message is being made.
pub async fn clear_keyrings(fs: &Fs) {
    let Ok(left) = fs.read_dir(&fs.app_data().join("pgp")).await else { return };
    for entry in left.into_iter().filter(|e| e.is_dir) {
        remove_folder(fs, &entry.path).await;
    }
}

/// The text of a message, encrypted and signed as the settings ask; `None` when they ask for
/// neither.
pub async fn protect(ctx: &Ctx, cfg: &Cfg, text: &str) -> Result<Option<String>> {
    let public = cfg.text("pgpKey");
    let private = cfg.text("pgpPrivateKey");
    if public.is_empty() && private.is_empty() {
        return Ok(None);
    }
    let home: PathBuf = ctx.fs.app_data().join("pgp").join(unique());
    ctx.fs.create_dir_all(&home).await?;
    let keyring = Keyring { fs: ctx.fs.clone(), home: home.clone(), removed: false };
    ctx.fs.set_mode(&home, 0o700).await.ok();
    let outcome = sealed(ctx, &home, &public, &private, cfg.str("pgpPassword"), text).await;
    keyring.remove().await;
    outcome.map(Some)
}

async fn sealed(
    ctx: &Ctx,
    home: &Path,
    public: &str,
    private: &str,
    password: &str,
    text: &str,
) -> Result<String> {
    let message = home.join("message.txt");
    let out = home.join("message.asc");
    ctx.fs.write(&message, text).await?;
    let out_text = out.to_string_lossy().to_string();
    let message_text = message.to_string_lossy().to_string();
    let mut args: Vec<String> =
        vec!["--armor".into(), "--trust-model".into(), "always".into(), "--output".into(), out_text];
    if !public.is_empty() {
        let key = home.join("recipient.asc");
        ctx.fs.write(&key, public).await?;
        args.push("--recipient-file".into());
        args.push(key.to_string_lossy().to_string());
        args.push("--encrypt".into());
    }
    if !private.is_empty() {
        let key = home.join("signer.asc");
        ctx.fs.write(&key, private).await?;
        let pass = home.join("pass.txt");
        ctx.fs.write(&pass, password).await?;
        let pass_text = pass.to_string_lossy().to_string();
        gpg(
            ctx,
            home,
            &[
                "--pinentry-mode",
                "loopback",
                "--passphrase-file",
                &pass_text,
                "--import",
                &key.to_string_lossy(),
            ],
        )
        .await?;
        args.extend(["--pinentry-mode".into(), "loopback".into(), "--passphrase-file".into(), pass_text]);
        args.push(if public.is_empty() { "--clearsign".into() } else { "--sign".into() });
    }
    args.push(message_text);
    let refs: Vec<&str> = args.iter().map(String::as_str).collect();
    gpg(ctx, home, &refs).await?;
    let armored = ctx.fs.read_to_string(&out).await?;
    if armored.trim().is_empty() {
        return Err(Error::service("gpg", "it wrote no message"));
    }
    Ok(armored)
}
