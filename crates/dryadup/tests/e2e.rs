//! The `dryadup` binary against a local server that answers like GitHub's
//! releases API: real downloads, real archives, real checksums, real programs.
#![cfg(unix)]

use std::collections::HashMap;
use std::fs;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::path::{Path, PathBuf};
use std::process::{Command, Output};
use std::sync::{Arc, Mutex};
use std::thread;

use dryadup::{sha256_hex, Target};

/// A published release of a tool.
struct Published {
    tag: String,
    files: Vec<(String, Vec<u8>)>,
}

#[derive(Default)]
struct State {
    /// `owner/repo` to its releases.
    repos: HashMap<String, Vec<Published>>,
    /// Asset names whose download redirects once to `/cdn/<name>`.
    redirected: Vec<String>,
}

struct Server {
    port: u16,
    state: Arc<Mutex<State>>,
}

fn archive(tool: &str, version: &str, target: &str, script: &str) -> Vec<u8> {
    let top = format!("{tool}-{version}-{target}");
    let mut tar_bytes = Vec::new();
    {
        let mut builder = tar::Builder::new(&mut tar_bytes);
        let mut add = |path: String, content: &[u8], mode: u32| {
            let mut header = tar::Header::new_gnu();
            header.set_size(content.len() as u64);
            header.set_mode(mode);
            header.set_cksum();
            builder.append_data(&mut header, path, content).unwrap();
        };
        add(format!("{top}/bin/{tool}"), script.as_bytes(), 0o755);
        add(format!("{top}/LICENSE"), b"MIT", 0o644);
        builder.finish().unwrap();
    }
    let mut gz = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::fast());
    gz.write_all(&tar_bytes).unwrap();
    gz.finish().unwrap()
}

impl Server {
    fn start() -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let state = Arc::new(Mutex::new(State::default()));
        let shared = Arc::clone(&state);
        thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = Arc::clone(&shared);
                thread::spawn(move || serve(stream, port, &shared));
            }
        });
        Self { port, state }
    }

    fn api(&self) -> String {
        format!("http://127.0.0.1:{}", self.port)
    }

    /// Publishes `tool` at `version` for this machine, in the repository that
    /// ships it. The program prints `<tool> <version>`.
    fn publish(&self, repo: &str, tool: &str, version: &str) {
        let target = Target::current().unwrap().name();
        let name = format!("{tool}-{version}-{target}.tar.gz");
        let bytes = archive(
            tool,
            version,
            target,
            &format!("#!/bin/sh\necho '{tool} {version}'\n"),
        );
        self.publish_files(repo, version, vec![(name, bytes)], true);
    }

    fn publish_files(
        &self,
        repo: &str,
        version: &str,
        mut files: Vec<(String, Vec<u8>)>,
        sums: bool,
    ) {
        if sums {
            let listing: String = files
                .iter()
                .map(|(n, b)| format!("{}  {n}\n", sha256_hex(b)))
                .collect();
            files.push(("SHA256SUMS".to_owned(), listing.into_bytes()));
        }
        let mut state = self.state.lock().unwrap();
        state
            .repos
            .entry(repo.to_owned())
            .or_default()
            .push(Published {
                tag: format!("v{version}"),
                files,
            });
    }

    fn corrupt(&self, repo: &str, file: &str) {
        let mut state = self.state.lock().unwrap();
        for release in state.repos.get_mut(repo).unwrap() {
            for (name, bytes) in &mut release.files {
                if name.starts_with(file) {
                    bytes.push(0);
                }
            }
        }
    }

    fn redirect(&self, name: &str) {
        self.state.lock().unwrap().redirected.push(name.to_owned());
    }
}

fn respond(stream: &mut TcpStream, status: &str, headers: &[(&str, String)], body: &[u8]) {
    let mut head = format!(
        "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n",
        body.len()
    );
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str("\r\n");
    let _ = stream.write_all(head.as_bytes());
    let _ = stream.write_all(body);
}

fn serve(mut stream: TcpStream, port: u16, state: &Mutex<State>) {
    let mut buffer = [0u8; 4096];
    let read = stream.read(&mut buffer).unwrap_or(0);
    let request = String::from_utf8_lossy(&buffer[..read]).into_owned();
    let path = request.split_whitespace().nth(1).unwrap_or("/").to_owned();
    let state = state.lock().unwrap();

    if let Some(repo) = path
        .strip_prefix("/repos/")
        .and_then(|p| p.strip_suffix("/releases?per_page=100"))
    {
        let Some(releases) = state.repos.get(repo) else {
            return respond(&mut stream, "404 Not Found", &[], b"{}");
        };
        let list: Vec<String> = releases
            .iter()
            .map(|release| {
                let assets: Vec<String> = release
                    .files
                    .iter()
                    .map(|(name, _)| {
                        format!(r#"{{"name":"{name}","browser_download_url":"http://127.0.0.1:{port}/dl/{repo}/{}/{name}"}}"#, release.tag)
                    })
                    .collect();
                format!(r#"{{"tag_name":"{}","draft":false,"assets":[{}]}}"#, release.tag, assets.join(","))
            })
            .collect();
        return respond(
            &mut stream,
            "200 OK",
            &[("Content-Type", "application/json".into())],
            format!("[{}]", list.join(",")).as_bytes(),
        );
    }

    let (cdn, rest) = match path.strip_prefix("/cdn") {
        Some(rest) => (true, rest.to_owned()),
        None => (false, path.clone()),
    };
    if let Some(rest) = rest.strip_prefix("/dl/") {
        let parts: Vec<&str> = rest.splitn(4, '/').collect();
        if let [owner, repo, tag, name] = parts[..] {
            let found = state
                .repos
                .get(&format!("{owner}/{repo}"))
                .and_then(|releases| releases.iter().find(|r| r.tag == tag))
                .and_then(|release| release.files.iter().find(|(n, _)| n == name));
            if let Some((name, bytes)) = found {
                if !cdn && state.redirected.contains(name) {
                    return respond(
                        &mut stream,
                        "302 Found",
                        &[(
                            "Location",
                            format!(
                                "http://127.0.0.1:{port}/cdn{rest_path}",
                                rest_path = path.trim_start_matches("")
                            ),
                        )],
                        b"",
                    );
                }
                return respond(&mut stream, "200 OK", &[], bytes);
            }
        }
    }
    respond(&mut stream, "404 Not Found", &[], b"not found");
}

struct Env {
    dir: tempfile::TempDir,
    server: Server,
}

impl Env {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        fs::create_dir_all(dir.path().join("user")).unwrap();
        Self {
            dir,
            server: Server::start(),
        }
    }

    fn user(&self) -> PathBuf {
        self.dir.path().join("user")
    }

    fn home(&self) -> PathBuf {
        self.user().join(".dryad")
    }

    fn command(&self, binary: &Path) -> Command {
        let mut command = Command::new(binary);
        command
            .env("HOME", self.user())
            .env("DRYAD_HOME", self.home())
            .env("DRYADUP_API", self.server.api())
            .env("SHELL", "/bin/bash")
            .env("PATH", "/usr/bin:/bin");
        command
    }

    fn up(&self, args: &[&str]) -> Output {
        self.command(Path::new(env!("CARGO_BIN_EXE_dryadup")))
            .args(args)
            .output()
            .unwrap()
    }
}

fn out(output: &Output) -> String {
    String::from_utf8_lossy(&output.stdout).into_owned()
}

fn err(output: &Output) -> String {
    String::from_utf8_lossy(&output.stderr).into_owned()
}

fn publish_both(env: &Env, dryad: &str, oak: &str) {
    env.server.publish("dryadlang/source", "dryad", dryad);
    env.server.publish("dryadlang/oak", "oak", oak);
}

#[test]
fn setup_installs_everything_and_the_programs_run() {
    let env = Env::new();
    publish_both(&env, "2.0.0", "0.1.0");
    let output = env.up(&["setup", "--yes"]);
    assert!(output.status.success(), "{}", err(&output));
    let text = out(&output);
    assert!(
        text.contains("Installing dryad 2.0.0") && text.contains("Installing oak 0.1.0"),
        "{text}"
    );

    let run = |tool: &str| {
        let output = env
            .command(&env.home().join("bin").join(tool))
            .output()
            .unwrap();
        String::from_utf8_lossy(&output.stdout).into_owned()
    };
    assert_eq!(run("dryad"), "dryad 2.0.0\n");
    assert_eq!(run("oak"), "oak 0.1.0\n");
    assert!(env.home().join("bin/dryadup").exists());
    assert!(fs::read_to_string(env.user().join(".bashrc"))
        .unwrap()
        .contains("dryadup"));
    assert!(env.home().join("env").is_file());
}

#[test]
fn versions_can_be_installed_listed_switched_updated_and_removed() {
    let env = Env::new();
    env.server.publish("dryadlang/oak", "oak", "0.1.0");
    env.server.publish("dryadlang/oak", "oak", "0.2.0");
    let up = |args: &[&str]| {
        let output = env.up(args);
        assert!(output.status.success(), "{args:?}: {}", err(&output));
        out(&output)
    };
    up(&["install", "oak@0.1.0"]);
    up(&["install", "oak@0.2.0", "--no-activate"]);
    assert_eq!(
        up(&["list", "oak"]),
        "oak (the package manager)\n    0.2.0\n  * 0.1.0\n"
    );
    assert!(up(&["list", "oak", "--remote"]).contains("  * 0.1.0  installed"));
    assert_eq!(up(&["use", "oak@0.2.0"]), "Now using oak 0.2.0\n");
    let which = up(&["which", "oak"]);
    assert!(
        which.trim().ends_with("versions/oak/0.2.0/bin/oak"),
        "{which}"
    );

    env.server.publish("dryadlang/oak", "oak", "0.3.0");
    assert!(up(&["update"]).contains("Updated oak 0.2.0 -> 0.3.0"));
    assert!(up(&["update"]).contains("oak 0.3.0 is up to date"));

    let refused = env.up(&["uninstall", "oak@0.3.0"]);
    assert_eq!(refused.status.code(), Some(1));
    assert!(
        err(&refused).contains("is the active version"),
        "{}",
        err(&refused)
    );
    up(&["uninstall", "oak@0.1.0"]);
    assert!(!env.home().join("versions/oak/0.1.0").exists());
}

#[test]
fn a_download_that_redirects_is_followed() {
    let env = Env::new();
    env.server.publish("dryadlang/oak", "oak", "0.1.0");
    let target = Target::current().unwrap().name();
    env.server.redirect(&format!("oak-0.1.0-{target}.tar.gz"));
    let output = env.up(&["install", "oak"]);
    assert!(output.status.success(), "{}", err(&output));
    assert!(env.home().join("versions/oak/0.1.0/bin/oak").is_file());
}

#[test]
fn a_tampered_archive_is_refused_and_nothing_is_installed() {
    let env = Env::new();
    env.server.publish("dryadlang/oak", "oak", "0.1.0");
    env.server.corrupt("dryadlang/oak", "oak-0.1.0");
    let output = env.up(&["install", "oak"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(
        err(&output).contains("does not match its checksum"),
        "{}",
        err(&output)
    );
    assert!(!env.home().join("versions/oak").exists());
    assert!(!env.home().join("bin/oak").exists());
}

#[test]
fn a_release_without_checksums_is_refused() {
    let env = Env::new();
    let target = Target::current().unwrap().name();
    let bytes = archive("oak", "0.1.0", target, "#!/bin/sh\n");
    env.server.publish_files(
        "dryadlang/oak",
        "0.1.0",
        vec![(format!("oak-0.1.0-{target}.tar.gz"), bytes)],
        false,
    );
    let output = env.up(&["install", "oak"]);
    assert_eq!(output.status.code(), Some(1));
    assert!(err(&output).contains("no checksum"), "{}", err(&output));
}

#[test]
fn errors_are_plain_and_set_the_exit_code() {
    let env = Env::new();
    let missing = env.up(&["install", "dryad"]);
    assert_eq!(missing.status.code(), Some(1));
    assert!(
        err(&missing).starts_with("error: cannot list the releases of dryad"),
        "{}",
        err(&missing)
    );

    env.server.publish("dryadlang/oak", "oak", "0.1.0");
    let unknown = env.up(&["install", "oak@9.9.9"]);
    assert!(
        err(&unknown).contains("oak 9.9.9 has no release for"),
        "{}",
        err(&unknown)
    );
    let bad = env.up(&["install", "ruby"]);
    assert!(
        err(&bad).starts_with("error: unknown tool \"ruby\""),
        "{}",
        err(&bad)
    );
    let shell = env.up(&["env", "--shell", "tcsh"]);
    assert!(
        err(&shell).contains("not a shell dryadup knows"),
        "{}",
        err(&shell)
    );

    let dead = env
        .command(Path::new(env!("CARGO_BIN_EXE_dryadup")))
        .env("DRYADUP_API", "http://127.0.0.1:1")
        .args(["install", "oak"])
        .output()
        .unwrap();
    assert!(
        err(&dead).starts_with("error: cannot list the releases of oak"),
        "{}",
        err(&dead)
    );
}

#[test]
fn doctor_and_env_work_without_a_network() {
    let env = Env::new();
    env.server.publish("dryadlang/oak", "oak", "0.1.0");
    assert!(env.up(&["install", "oak"]).status.success());
    let doctor = env.up(&["doctor"]);
    assert_eq!(doctor.status.code(), Some(1), "bin is not on this PATH");
    assert!(
        out(&doctor).contains("!!  ") && out(&doctor).contains("ok  oak 0.1.0"),
        "{}",
        out(&doctor)
    );
    let path = format!("/usr/bin:{}", env.home().join("bin").display());
    let healthy = env
        .command(Path::new(env!("CARGO_BIN_EXE_dryadup")))
        .env("PATH", path)
        .arg("doctor")
        .output()
        .unwrap();
    assert!(healthy.status.success(), "{}", out(&healthy));
    let script = out(&env.up(&["env", "--shell", "fish"]));
    assert!(script.contains("set -gx PATH"), "{script}");
}
