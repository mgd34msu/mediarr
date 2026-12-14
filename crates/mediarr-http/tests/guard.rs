//! What a process does with the live environment files it finds when it starts, and with the
//! variable that declares disposable test services. Each case is a copy of this program started
//! with its own environment and working directory. The files of the machine that runs the tests
//! are found as well, as by every process, and nothing can leave them out of one. The cases are
//! written so that services such a file lists on other machines do not change their outcome. A
//! file that lists a real service on this machine itself changes one: the test of the switch,
//! whose server runs on this machine, where no port can then be opened or declared disposable.
//!
//! The tests of the guard itself are in `src/guard_tests.rs`: they build their clients apart
//! from the files of the machine, which only the crate's own tests can do.

#![allow(clippy::disallowed_methods, clippy::disallowed_types)] // Some tests start a copy of this program with another environment, and build files to load.

use std::sync::Arc;

use mediarr_http::{Decision, Error, HttpClient, Method, Policy, Request};
use wiremock::matchers::any;
use wiremock::{Mock, MockServer, ResponseTemplate};

async fn server() -> MockServer {
    let server = MockServer::start().await;
    Mock::given(any()).respond_with(ResponseTemplate::new(200).set_body_string("ok")).mount(&server).await;
    server
}

fn req(method: &str, url: &str, body: Option<&str>) -> Request {
    let r = Request::new(Method::from_bytes(method.as_bytes()).unwrap(), url).unwrap();
    match body {
        Some(b) => r.body("application/json", b.to_string()).unwrap(),
        None => r,
    }
}

/// Collects what this thread logs, for tests of what must be said loudly.
#[derive(Debug, Clone, Default)]
struct Logged {
    lines: Arc<std::sync::Mutex<Vec<(tracing::Level, String)>>>,
}

impl Logged {
    fn at(&self, level: tracing::Level) -> Vec<String> {
        self.lines.lock().unwrap().iter().filter(|(l, _)| *l == level).map(|(_, text)| text.clone()).collect()
    }
}

struct Fields(String);

impl tracing::field::Visit for Fields {
    fn record_debug(&mut self, field: &tracing::field::Field, value: &dyn std::fmt::Debug) {
        use std::fmt::Write as _;
        let _ = write!(self.0, "{}={value:?} ", field.name());
    }
}

impl tracing::Subscriber for Logged {
    fn enabled(&self, _: &tracing::Metadata<'_>) -> bool {
        true
    }

    fn new_span(&self, _: &tracing::span::Attributes<'_>) -> tracing::span::Id {
        tracing::span::Id::from_u64(1)
    }

    fn record(&self, _: &tracing::span::Id, _: &tracing::span::Record<'_>) {}

    fn record_follows_from(&self, _: &tracing::span::Id, _: &tracing::span::Id) {}

    fn event(&self, event: &tracing::Event<'_>) {
        let mut fields = Fields(String::new());
        event.record(&mut fields);
        self.lines.lock().unwrap().push((*event.metadata().level(), fields.0));
    }

    fn enter(&self, _: &tracing::span::Id) {}

    fn exit(&self, _: &tracing::span::Id) {}
}

// ----- the live environment file and the test switch, as a process finds them ---------------------

/// Starts a copy of this test program that runs one test, with the given environment added.
fn probe(test: &'static str, env: Vec<(&'static str, String)>) -> std::process::Output {
    probe_in(None, test, env)
}

/// As [`probe`], started in the given working directory.
fn probe_in(
    dir: Option<&std::path::Path>,
    test: &'static str,
    env: Vec<(&'static str, String)>,
) -> std::process::Output {
    let mut command = std::process::Command::new(std::env::current_exe().unwrap());
    command.args(["--exact", test, "--test-threads=1", "--nocapture"]);
    command.env_remove("MEDIARR_LIVE_ENV").env_remove("MEDIARR_DISPOSABLE");
    if let Some(dir) = dir {
        command.current_dir(dir);
    }
    for (name, value) in env {
        command.env(name, value);
    }
    command.output().unwrap()
}

fn said(output: &std::process::Output) -> String {
    format!("{}\n{}", String::from_utf8_lossy(&output.stdout), String::from_utf8_lossy(&output.stderr))
}

/// Not a test of its own: what a process does at start with the live environment file that
/// `MEDIARR_LIVE_ENV` names. Run by the tests below in a copy of this program.
#[tokio::test]
async fn live_environment_probe() {
    let Ok(expected) = std::env::var("MEDIARR_TEST_LIVE_ENV_PROBE") else { return };
    let logged = Logged::default();
    let _listening = tracing::subscriber::set_default(logged.clone());
    let first = HttpClient::builder().build();
    let warnings: Vec<String> =
        logged.at(tracing::Level::WARN).into_iter().filter(|line| line.contains("without a value")).collect();

    if let Some(keys) = expected.strip_prefix("loads, warning once about ") {
        let client = first.unwrap();
        assert_eq!(warnings.len(), 1, "{warnings:?}");
        for key in keys.split(',') {
            assert!(warnings[0].contains(key), "{key} is not named in {}", warnings[0]);
        }
        assert!(!warnings[0].contains("RADARR_97_URL"), "a key that has a value is named in {}", warnings[0]);
        // More clients, no more warnings.
        HttpClient::builder().safe_mode(true).build().unwrap();
        assert_eq!(
            logged.at(tracing::Level::WARN).iter().filter(|l| l.contains("without a value")).count(),
            1
        );
        // The one service that is filled in is guarded; the empty ones guard nothing.
        let delete = req("DELETE", "http://192.168.0.60:7878/api/v3/movie/1", None);
        assert!(
            matches!(client.check(&delete).await, Decision::Rejected { guard, .. } if guard == "RADARR_97")
        );
        return;
    }

    // Every way of building a client fails, with a message that names the problem.
    let problem = match first {
        Err(Error::LiveEnv(problem)) => problem,
        other => panic!("a client was built, or failed for another reason: {other:?}"),
    };
    assert!(problem.contains(&expected), "{expected:?} is not in {problem:?}");
    for part in ["10.0.0.5", "8989"] {
        assert!(!problem.contains(part), "the value is repeated in {problem:?}");
    }
    assert!(matches!(HttpClient::builder().safe_mode(true).build(), Err(Error::LiveEnv(_))));
    assert!(matches!(HttpClient::builder().policy(Policy::new()).build(), Err(Error::LiveEnv(_))));
}

#[tokio::test]
async fn a_live_environment_file_that_cannot_be_read_or_understood_stops_every_client_from_being_built() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let mut cases: Vec<(String, std::path::PathBuf, &str)> = Vec::new();

    // Lines that look right to the person who wrote them and guard nothing.
    for (index, line) in
        ["SONARR_URL: http://10.0.0.5:8989", "SONARR_IP=10.0.0.5:8989", "SONARR=10.0.0.5:8989"]
            .into_iter()
            .enumerate()
    {
        let file = root.join(format!("lines-{index}.env"));
        std::fs::write(&file, format!("# services\nRADARR_URL=http://192.168.0.60:7878\n\n{line}\n"))
            .unwrap();
        cases.push((line.to_string(), file, "line 4"));
    }
    // Something by that name that is not a file that can be read.
    let dangling = root.join("dangling.env");
    std::os::unix::fs::symlink(root.join("nowhere"), &dangling).unwrap();
    cases.push(("a link that leads nowhere".into(), dangling, "dangling.env"));
    let folder = root.join("folder.env");
    std::fs::create_dir(&folder).unwrap();
    cases.push(("a directory".into(), folder, "folder.env"));
    let binary = root.join("binary.env");
    std::fs::write(&binary, [0xff, 0xfe, 0x00, b'S']).unwrap();
    cases.push(("not text".into(), binary, "binary.env"));
    let locked = root.join("locked.env");
    std::fs::write(&locked, "SONARR_URL=http://10.0.0.5:8989\n").unwrap();
    std::fs::set_permissions(&locked, std::os::unix::fs::PermissionsExt::from_mode(0o000)).unwrap();
    // Only a user whom permission bits bind can show this case; for the superuser the file is
    // readable, and the case would be left out without anybody noticing.
    assert_eq!(
        std::fs::read(&locked).map(|_| ()).map_err(|e| e.kind()),
        Err(std::io::ErrorKind::PermissionDenied),
        "this test must be run by a user who is bound by permission bits, not by the superuser"
    );
    cases.push(("a file that may not be read".into(), locked, "locked.env"));
    cases.push(("named and not there".into(), root.join("absent.env"), "absent.env"));

    // The same, not named by anyone: found by looking, in a directory above the one the
    // process works in.
    let mut found: Vec<(&str, std::path::PathBuf)> = Vec::new();
    for what in ["link", "folder", "line"] {
        let project = root.join(what);
        let deep = project.join("crates").join("deep");
        std::fs::create_dir_all(&deep).unwrap();
        let file = project.join(".env.live");
        match what {
            "link" => std::os::unix::fs::symlink(root.join("nowhere"), &file).unwrap(),
            "folder" => std::fs::create_dir(&file).unwrap(),
            _ => std::fs::write(&file, "SONARR_IP=10.0.0.5:8989\n").unwrap(),
        }
        found.push((what, deep));
    }

    // A file as it is before it is filled in: it loads, and says once which keys are empty.
    let unfilled = root.join("unfilled.env");
    std::fs::write(
        &unfilled,
        "SONARR_97_URL=\nSONARR_97_API_KEY=\nRADARR_97_URL=http://192.168.0.60:7878\nEMBY_97_TOKEN=\n",
    )
    .unwrap();

    tokio::task::spawn_blocking(move || {
        for (what, file, expected) in cases {
            let output = probe(
                "live_environment_probe",
                vec![
                    ("MEDIARR_LIVE_ENV", file.display().to_string()),
                    ("MEDIARR_TEST_LIVE_ENV_PROBE", expected.to_string()),
                ],
            );
            assert!(output.status.success(), "{what}: {}", said(&output));
        }
        for (what, deep) in found {
            let env = vec![("MEDIARR_TEST_LIVE_ENV_PROBE", ".env.live".to_string())];
            let output = probe_in(Some(&deep), "live_environment_probe", env);
            assert!(output.status.success(), "found by looking, {what}: {}", said(&output));
        }
        let output = probe(
            "live_environment_probe",
            vec![
                ("MEDIARR_LIVE_ENV", unfilled.display().to_string()),
                (
                    "MEDIARR_TEST_LIVE_ENV_PROBE",
                    "loads, warning once about SONARR_97_URL,SONARR_97_API_KEY,EMBY_97_TOKEN".to_string(),
                ),
            ],
        );
        assert!(output.status.success(), "a file with empty values: {}", said(&output));
    })
    .await
    .unwrap();
}

/// Not a test of its own: what clients built in a process do to the service that the process's
/// live environment file lists, at the address in `MEDIARR_TEST_GUARDED_PROBE`. The clients are
/// given no policy, or one that does its best to open the service. Run by the test below in a
/// copy of this program.
#[tokio::test]
async fn guarded_service_probe() {
    let Ok(service) = std::env::var("MEDIARR_TEST_GUARDED_PROBE") else { return };
    let mut vouching = Policy::new();
    // Where the file is known to the process this registration is an error; either way it
    // must open nothing.
    let vouched = vouching.allow_service("mine, really", &service);
    assert!(
        matches!(&vouched, Err(mediarr_http::GuardError::LiveGuarded { guard, .. }) if guard == "SONARR"),
        "an address the live environment file lists was accepted as an open service: {vouched:?}"
    );
    let builders = [
        ("no policy", HttpClient::builder()),
        ("an empty policy", HttpClient::builder().policy(Policy::new())),
        ("safe mode", HttpClient::builder().safe_mode(true)),
        ("a policy that tried to vouch for the service", HttpClient::builder().policy(vouching)),
    ];
    for (what, builder) in builders {
        let client = builder.build().unwrap();
        assert!(client.policy().protects_live(), "{what}");
        for request in [
            req("DELETE", &format!("{service}/api/v3/series/1"), None),
            req("POST", &format!("{service}/api/v3/command"), Some(r#"{"name":"RssSync"}"#)),
        ] {
            match client.execute(request).await {
                Err(Error::Refused { guard, .. }) => assert_eq!(guard, "SONARR", "{what}"),
                other => panic!("{what}: a write to a listed service must be refused: {other:?}"),
            }
        }
        let read = client.get(&format!("{service}/api/v3/series")).await.unwrap();
        assert!(read.status().is_success(), "{what}");
    }
}

/// The live environment file as a process finds it: named by the variable, or lying in a
/// directory above the one the process works in. Either way every client the process builds
/// guards the listed service, and what it refuses does not arrive.
#[tokio::test]
async fn every_client_of_a_process_guards_what_its_live_environment_file_lists() {
    for found_by in ["the variable", "looking above the working directory"] {
        let sonarr = server().await;
        let dir = tempfile::tempdir().unwrap();
        let project = dir.path().join("project");
        let deep = project.join("crates").join("deep");
        std::fs::create_dir_all(&deep).unwrap();
        std::fs::create_dir(project.join("evidence")).unwrap();
        let name = if found_by == "the variable" { "services.env" } else { ".env.live" };
        let file = project.join(name);
        std::fs::write(&file, format!("SONARR_URL={}\n", sonarr.uri())).unwrap();

        let mut env = vec![("MEDIARR_TEST_GUARDED_PROBE", sonarr.uri())];
        let cwd = if found_by == "the variable" {
            env.push(("MEDIARR_LIVE_ENV", file.display().to_string()));
            None
        } else {
            Some(deep.clone())
        };
        let output =
            tokio::task::spawn_blocking(move || probe_in(cwd.as_deref(), "guarded_service_probe", env))
                .await
                .unwrap();
        assert!(output.status.success(), "found by {found_by}: {}", said(&output));
        assert!(said(&output).contains("test guarded_service_probe ... ok"), "{}", said(&output));

        // The service saw the four reads, one from each client, and no write.
        let arrived: Vec<(String, String)> = sonarr
            .received_requests()
            .await
            .unwrap()
            .iter()
            .map(|r| (r.method.to_string(), r.url.path().to_string()))
            .collect();
        assert_eq!(arrived.len(), 4, "found by {found_by}: {arrived:?}");
        assert!(
            arrived.iter().all(|(method, path)| method == "GET" && path == "/api/v3/series"),
            "{arrived:?}"
        );

        // The record beside the file has all twelve requests.
        let log = std::fs::read_to_string(project.join("evidence").join("live-guard.jsonl")).unwrap();
        let records: Vec<mediarr_http::AuditRecord> =
            log.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
        assert_eq!(records.len(), 12, "found by {found_by}: {log}");
        assert!(records.iter().all(|r| r.guard == "SONARR"), "{log}");
        assert_eq!(records.iter().filter(|r| r.outcome == "rejected" && !r.sent).count(), 8, "{log}");
        assert_eq!(records.iter().filter(|r| r.outcome == "allowed" && r.sent).count(), 4, "{log}");
    }
}

/// Not a test of its own: one write to a server on this machine, by a process that was told
/// through `MEDIARR_DISPOSABLE` that the server is a disposable test service.
#[tokio::test]
async fn disposable_variable_probe() {
    let Ok(target) = std::env::var("MEDIARR_TEST_DISPOSABLE_PROBE") else { return };
    let client = HttpClient::builder().build().unwrap();
    let outcome = client.execute(req("POST", &target, Some("{}"))).await;
    if mediarr_http::disposable::available() {
        outcome.unwrap();
    } else {
        let err = outcome.unwrap_err();
        assert!(matches!(&err, Error::Refused { guard, .. } if guard == "live-guard"), "{err}");
    }
}

#[tokio::test]
async fn the_environment_variable_opens_a_port_only_in_a_build_with_the_test_switch() {
    let target = server().await;
    let dir = tempfile::tempdir().unwrap();
    let file = dir.path().join("services.env");
    std::fs::write(&file, "SONARR_URL=http://192.168.0.50:8989\n").unwrap();
    std::fs::create_dir(dir.path().join("evidence")).unwrap();
    let env = vec![
        ("MEDIARR_LIVE_ENV", file.display().to_string()),
        ("MEDIARR_DISPOSABLE", target.address().to_string()),
        ("MEDIARR_TEST_DISPOSABLE_PROBE", format!("{}/x", target.uri())),
    ];
    let output = tokio::task::spawn_blocking(move || probe("disposable_variable_probe", env)).await.unwrap();
    assert!(output.status.success(), "{}", said(&output));

    // This program is built against the crate as the application gets it, without the switch,
    // unless the build it is part of turned the switch on for a test that needs it.
    let switch = mediarr_http::disposable::available();
    let arrived = target.received_requests().await.unwrap().len();
    assert_eq!(arrived, usize::from(switch), "switch: {switch}, requests that arrived: {arrived}");

    // Either way the request is in the record kept beside the live environment file.
    let log = std::fs::read_to_string(dir.path().join("evidence").join("live-guard.jsonl")).unwrap();
    let records: Vec<mediarr_http::AuditRecord> =
        log.lines().map(|l| serde_json::from_str(l).unwrap()).collect();
    assert_eq!(records.len(), 1, "{log}");
    let expected = if switch { ("unrestricted", true) } else { ("rejected", false) };
    assert_eq!((records[0].outcome.as_str(), records[0].sent), expected);
    assert_eq!(records[0].target, format!("this-machine:{}", target.address().port()));
}
