#![cfg(unix)]

use serde_json::Value;
use std::fs;
use std::io::{Read, Write};
use std::net::TcpStream;
use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

struct DevelopmentProcess(Child);

impl Drop for DevelopmentProcess {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn await_condition(mut condition: impl FnMut() -> bool, log: &Path) {
    let deadline = Instant::now() + Duration::from_secs(20);
    while !condition() {
        assert!(Instant::now() < deadline, "development API timed out: {}", fs::read_to_string(log).unwrap());
        std::thread::sleep(Duration::from_millis(20));
    }
}

fn api_version(address: &str) -> Value {
    let mut connection = TcpStream::connect(address).unwrap();
    connection.set_read_timeout(Some(Duration::from_secs(5))).unwrap();
    write!(connection, "GET /v1/version HTTP/1.0\r\nHost: {address}\r\n\r\n").unwrap();
    let mut response = String::new();
    connection.read_to_string(&mut response).unwrap();
    let (headers, body) = response.split_once("\r\n\r\n").unwrap();
    assert!(headers.contains("200 OK"), "{response}");
    assert!(headers.to_lowercase().contains("cache-control: no-store"));
    serde_json::from_str(body).unwrap()
}

#[test]
fn data_edits_keep_the_api_available_and_interrupts_survive_rebuilds() {
    let directory = tempfile::tempdir().unwrap();
    let source = directory.path().join("data");
    let fixture = xtask::workspace_root().join("crates/ddo-etl/tests/fixtures/data");
    for entry in walkdir::WalkDir::new(&fixture) {
        let entry = entry.unwrap();
        let destination = source.join(entry.path().strip_prefix(&fixture).unwrap());
        if entry.file_type().is_dir() {
            fs::create_dir_all(destination).unwrap();
        } else {
            fs::copy(entry.path(), destination).unwrap();
        }
    }
    let log = directory.path().join("server.log");
    let output = fs::File::create(&log).unwrap();
    let mut process = DevelopmentProcess(
        Command::new(env!("CARGO_BIN_EXE_xtask"))
            .args(["dev", "--data"])
            .arg(&source)
            .stdin(Stdio::null())
            .stdout(output.try_clone().unwrap())
            .stderr(output)
            .spawn()
            .unwrap(),
    );
    await_condition(|| fs::read_to_string(&log).unwrap().contains("API ready: http://"), &log);
    let text = fs::read_to_string(&log).unwrap();
    let address = text.split("API ready: http://").nth(1).unwrap().split_whitespace().next().unwrap();
    let before = api_version(address);
    let edited = fs::read_dir(source.join("effects"))
        .unwrap()
        .map(|entry| entry.unwrap().path())
        .find(|path| path.extension().is_some_and(|extension| extension == "toml"))
        .unwrap();
    let original = fs::read_to_string(&edited).unwrap();
    fs::write(&edited, format!("{original}\ninvalid = [\n")).unwrap();
    await_condition(|| fs::read_to_string(&log).unwrap().contains("Build failed; keeping the previous API"), &log);
    assert_eq!(api_version(address)["api_commit"], before["api_commit"]);
    fs::write(&edited, format!("{original}\n")).unwrap();
    await_condition(|| fs::read_to_string(&log).unwrap().contains("API reloaded:"), &log);
    assert_ne!(api_version(address)["api_commit"], before["api_commit"]);
    fs::write(&edited, format!("{original}\n\n")).unwrap();
    await_condition(|| fs::read_to_string(&log).unwrap().matches("Rebuilding changed data").count() >= 3, &log);
    assert!(Command::new("kill").args(["-INT", &process.0.id().to_string()]).status().unwrap().success());
    await_condition(|| process.0.try_wait().unwrap().is_some(), &log);
    assert!(process.0.wait().unwrap().success());
}
