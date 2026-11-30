use serde::Serialize;
use crate::model::{ProxyProfile, ProxyScheme, validate_profile};
use std::process::Command;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct EgressProbe {
    pub ip: String,
    pub country: String,
}

// Explicit user-triggered probe; fixed HTTPS endpoint, no redirects, no shell.
// curl validates TLS and performs HTTP CONNECT or SOCKS5 remote-DNS negotiation.
pub fn probe(profile: &ProxyProfile) -> Result<EgressProbe, String> {
    probe_with_endpoint(profile, "https://www.cloudflare.com/cdn-cgi/trace", None, "12")
}

// Production always calls the fixed HTTPS endpoint above. The test-only callers use
// a loopback TLS origin and an ephemeral CA; certificate verification stays enabled.
fn probe_with_endpoint(profile: &ProxyProfile, endpoint: &str, ca: Option<&std::path::Path>, timeout: &str) -> Result<EgressProbe, String> {
    validate_profile(profile)?;
    let host = profile.host.trim();
    let host = if host.contains(':') && !host.starts_with('[') {
        format!("[{host}]")
    } else { host.to_owned() };
    let scheme = match profile.scheme { ProxyScheme::Http => "http", ProxyScheme::Socks5 => "socks5h" };
    let proxy = format!("{scheme}://{host}:{}", profile.port);
    let mut command = Command::new("/usr/bin/curl");
    command.args(["-q", "--silent", "--show-error", "--fail", "--connect-timeout", "5",
            "--max-time", timeout, "--max-filesize", "16384", "--proxy", &proxy,
            "--noproxy", "", "--proto", "=https"]);
    if let Some(ca) = ca { command.arg("--cacert").arg(ca); }
    let output = command.arg(endpoint).output().map_err(|_| "Unable to run system curl.".to_string())?;
    if !output.status.success() {
        return Err(format!("Proxy TLS probe failed (curl exit {}). No direct fallback.", output.status.code().unwrap_or(-1)));
    }
    parse_trace(&String::from_utf8_lossy(&output.stdout))
}

fn parse_trace(trace: &str) -> Result<EgressProbe, String> {
    let ip = trace.lines().find_map(|l| l.strip_prefix("ip=")).ok_or("Missing egress IP")?;
    let country = trace.lines().find_map(|l| l.strip_prefix("loc=")).ok_or("Missing country")?;
    if ip.parse::<std::net::IpAddr>().is_err() || country.len() != 2 ||
        !country.bytes().all(|b| b.is_ascii_uppercase()) {
        return Err("Invalid probe response.".into());
    }
    Ok(EgressProbe { ip: ip.into(), country: country.into() })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn parses_only_expected_fields() {
        let result = parse_trace("ip=2001:db8::1\nloc=KR\nother=ignored\n").unwrap();
        assert_eq!(result.country, "KR");
        assert_eq!(result.ip, "2001:db8::1");
    }
    #[test]
    fn rejects_invalid_or_incomplete_response() {
        for sample in ["ip=not-ip\nloc=KR", "ip=127.0.0.1", "ip=192.0.2.1\nloc=KOREA"] {
            assert!(parse_trace(sample).is_err());
        }
    }
}


use std::collections::{BTreeMap, BTreeSet};
use crate::model::AppEntry;

#[derive(Clone, Debug, PartialEq, Eq)]
struct ProcessRow { pid: i32, ppid: i32, uid: u32, started: String }

fn parse_processes(text: &str) -> BTreeMap<i32, ProcessRow> {
    text.lines().filter_map(|line| {
        let mut fields = line.split_whitespace();
        let pid = fields.next()?.parse().ok()?;
        let ppid = fields.next()?.parse().ok()?;
        let uid = fields.next()?.parse().ok()?;
        let started = fields.collect::<Vec<_>>().join(" ");
        if started.split_whitespace().count() != 5 || pid <= 0 { return None; }
        Some((pid, ProcessRow { pid, ppid, uid, started }))
    }).collect()
}

fn descendants(rows: &BTreeMap<i32, ProcessRow>, root: i32) -> Vec<i32> {
    let Some(base) = rows.get(&root) else { return vec![]; };
    let mut seen = BTreeSet::from([root]);
    loop {
        let next: Vec<_> = rows.values().filter(|r| r.uid == base.uid &&
            seen.contains(&r.ppid) && !seen.contains(&r.pid)).map(|r| r.pid).collect();
        if next.is_empty() { break; }
        seen.extend(next);
    }
    let mut result = vec![root];
    result.extend(seen.into_iter().filter(|pid| *pid != root));
    result
}

#[derive(Clone, Debug)]
pub struct LaunchIdentity { pid: i32, started: String, uid: u32, path: String, profile: String, mode: crate::model::LaunchMode }
#[derive(Default)]
pub struct LaunchRegistry(pub std::sync::Mutex<BTreeMap<String, LaunchIdentity>>);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ProcessObservation {
    pub environment_status: &'static str,
    pub observed_connections: Vec<ConnectionObservation>,
    pub inspected_pids: Vec<i32>,
    pub suspected_bypass: bool,
    pub coverage_limited: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ConnectionObservation { pid: i32, remote: String, classification: &'static str }

fn classify_remote(remote: &str, profile: &ProxyProfile) -> &'static str {
    let Ok(addr) = remote.parse::<std::net::SocketAddr>() else { return "unknown"; };
    let host = profile.host.trim().trim_matches(['[', ']']);
    if host.parse::<std::net::IpAddr>().ok() == Some(addr.ip()) && addr.port() == profile.port {
        return "configuredProxy";
    }
    if host.eq_ignore_ascii_case("localhost") && addr.ip().is_loopback() && addr.port() == profile.port {
        return "configuredProxy";
    }
    if addr.ip().is_loopback() { return "otherLoopback"; }
    if host.parse::<std::net::IpAddr>().is_err() && !host.eq_ignore_ascii_case("localhost") {
        return "unknown"; // do not resolve hostnames or assume a remote proxy is bypass
    }
    "possibleBypass"
}

fn parse_sockets(text: &str, allowed: &BTreeSet<i32>, profile: &ProxyProfile) -> Vec<ConnectionObservation> {
    let mut pid = None;
    let mut seen = BTreeSet::new();
    let mut result = Vec::new();
    for line in text.lines() {
        if let Some(p) = line.strip_prefix('p') { pid = p.parse::<i32>().ok(); }
        else if let Some(remote) = line.strip_prefix('n').and_then(|s| s.split_once("->").map(|(_, r)| r)) {
            if let Some(p) = pid.filter(|p| allowed.contains(p)) {
                if seen.insert((p, remote.to_owned())) {
                    result.push(ConnectionObservation { pid: p, remote: remote.into(), classification: classify_remote(remote, profile) });
                }
            }
        }
    }
    result
}

#[cfg(target_os = "macos")]
fn process_table() -> Result<BTreeMap<i32, ProcessRow>, String> {
    let out = Command::new("/bin/ps").env("LC_ALL", "C").args(["-ax", "-o", "pid=", "-o", "ppid=", "-o", "uid=", "-o", "lstart="])
        .output().map_err(|_| "Process table unavailable.")?;
    if !out.status.success() { return Err("Process table unavailable.".into()); }
    Ok(parse_processes(&String::from_utf8_lossy(&out.stdout)))
}

#[cfg(target_os = "macos")]
fn verify_bundle(pid: i32, entry: &AppEntry) -> Result<String, String> {
    let out = Command::new("/bin/ps").args(["-p", &pid.to_string(), "-o", "comm="])
        .output().map_err(|_| "Process inspection unavailable.")?;
    let path = std::fs::canonicalize(&entry.app_path).map_err(|_| "Application missing.")?;
    let exe = String::from_utf8_lossy(&out.stdout);
    if !out.status.success() || !exe.trim().starts_with(&format!("{}/Contents/", path.display())) {
        return Err("Process no longer matches selected app. Relaunch to inspect.".into());
    }
    Ok(path.to_string_lossy().into_owned())
}

#[cfg(target_os = "macos")]
pub fn capture(pid: i32, entry: &AppEntry, profile: &ProxyProfile) -> Result<LaunchIdentity, String> {
    let path = verify_bundle(pid, entry)?;
    let rows = process_table()?;
    let row = rows.get(&pid).ok_or("Launched process has exited.")?;
    Ok(LaunchIdentity { pid, started: row.started.clone(), uid: row.uid, path,
        profile: serde_json::to_string(profile).map_err(|_| "Invalid profile.")?, mode: entry.mode.clone() })
}
#[cfg(not(target_os = "macos"))]
pub fn capture(_: i32, _: &AppEntry, _: &ProxyProfile) -> Result<LaunchIdentity, String> { Err("Requires macOS.".into()) }

#[cfg(target_os = "macos")]
pub fn observe(identity: &LaunchIdentity, entry: &AppEntry, profile: &ProxyProfile) -> Result<ProcessObservation, String> {
    let pid = identity.pid;
    if verify_bundle(pid, entry)? != identity.path || entry.mode != identity.mode ||
        serde_json::to_string(profile).map_err(|_| "Invalid profile.")? != identity.profile {
        return Err("App or proxy settings changed. Relaunch to inspect.".into());
    }
    let before = process_table()?;
    let root = before.get(&pid).ok_or("App exited. Relaunch to inspect.")?;
    if root.started != identity.started || root.uid != identity.uid { return Err("Process identity changed. Relaunch to inspect.".into()); }
    let plan = crate::proxy::build_launch_plan(profile, &entry.mode)?;
    let environment_status = if plan.environment.is_empty() { "notApplicable" } else {
        let env = Command::new("/bin/ps").args(["eww", "-p", &pid.to_string(), "-o", "command="]).output();
        match env {
            Ok(out) if out.status.success() => {
                let text = String::from_utf8_lossy(&out.stdout);
                if plan.environment.iter().all(|(k,v)| text.split_whitespace().any(|part| part == format!("{k}={v}"))) {
                    "matches"
                } else { "unverified" }
            },
            _ => "unverified",
        }
    };
    let mut pids = descendants(&before, pid);
    let capped = pids.len() > 64;
    pids.truncate(64);
    let list = pids.iter().map(i32::to_string).collect::<Vec<_>>().join(",");
    let sockets = Command::new("/usr/sbin/lsof").args(["-b", "-nP", "-a", "-p", &list, "-iTCP", "-sTCP:ESTABLISHED", "-Fpn"])
        .output().map_err(|_| "Socket inspection unavailable.")?;
    if !sockets.status.success() && sockets.status.code() != Some(1) { return Err("Socket inspection failed.".into()); }
    let after = process_table()?;
    if after.get(&pid) != Some(root) || verify_bundle(pid, entry)? != identity.path {
        return Err("Process changed during inspection. Relaunch to inspect.".into());
    }
    let allowed: BTreeSet<_> = pids.iter().copied().filter(|p| before.get(p) == after.get(p) && after.contains_key(p)).collect();
    let observed_connections = parse_sockets(&String::from_utf8_lossy(&sockets.stdout), &allowed, profile);
    let suspected_bypass = observed_connections.iter().any(|c| c.classification == "possibleBypass");
    let coverage_limited = capped || allowed.len() != pids.len() || !sockets.stderr.is_empty() || !sockets.status.success();
    Ok(ProcessObservation { environment_status, observed_connections, inspected_pids: allowed.into_iter().collect(), suspected_bypass, coverage_limited })
}
#[cfg(not(target_os = "macos"))]
pub fn observe(_: &LaunchIdentity, _: &AppEntry, _: &ProxyProfile) -> Result<ProcessObservation, String> { Err("Requires macOS.".into()) }

#[cfg(test)]
mod observation_tests {
    use super::*;
    #[test]
    fn descendants_exclude_other_users_and_unrelated_processes() {
        let rows = parse_processes("10 1 501 Sun Nov 29 12:00:00 2026\n11 10 501 Sun Nov 29 12:00:01 2026\n12 11 501 Sun Nov 29 12:00:02 2026\n13 10 0 Sun Nov 29 12:00:03 2026\n14 1 501 Sun Nov 29 12:00:04 2026\nbad");
        assert_eq!(descendants(&rows, 10), vec![10,11,12]);
        assert!(descendants(&rows, 99).is_empty());
    }
    #[test]
    fn classifies_only_exact_proxy_endpoint_and_scopes_socket_records() {
        let mut profile = crate::model::AppState::default().profiles.remove(0);
        let allowed = BTreeSet::from([10,11]);
        let rows = parse_sockets("p10\nn127.0.0.1:10000->127.0.0.1:7890\nn127.0.0.1:10000->127.0.0.1:7890\np11\nn[::1]:4000->[::1]:9000\nn10.0.0.1:3000->192.0.2.1:443\np99\nn10.0.0.1:3000->192.0.2.2:443", &allowed, &profile);
        assert_eq!(rows.len(), 3);
        assert_eq!(rows[0].classification, "configuredProxy");
        assert_eq!(rows[1].classification, "otherLoopback");
        assert_eq!(rows[2].classification, "possibleBypass");
        profile.host = "proxy.example".into();
        assert_eq!(classify_remote("192.0.2.1:443", &profile), "unknown");
        assert_eq!(classify_remote("invalid", &profile), "unknown");
    }
}


// Local fake proxies exercise negotiation failure without reaching the public probe endpoint.
#[cfg(all(test, target_os = "macos"))]
mod negotiation_tests {
    use super::*;
    use std::{io::{Read, Write}, net::{TcpListener, TcpStream}, time::Duration};

    fn fixture(scheme: ProxyScheme, handler: impl FnOnce(TcpStream) + Send + 'static) {
        let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let mut profile = crate::model::AppState::default().profiles.remove(0);
        profile.port = listener.local_addr().unwrap().port();
        profile.scheme = scheme;
        let worker = std::thread::spawn(move || {
            listener.set_nonblocking(true).unwrap();
            let deadline = std::time::Instant::now() + Duration::from_secs(8);
            let stream = loop {
                match listener.accept() {
                    Ok((stream, _)) => break stream,
                    Err(e) if e.kind() == std::io::ErrorKind::WouldBlock && std::time::Instant::now() < deadline =>
                        std::thread::sleep(Duration::from_millis(10)),
                    Err(e) => panic!("Expected local proxy connection: {e}"),
                }
            };
            stream.set_read_timeout(Some(Duration::from_secs(3))).unwrap();
            stream.set_write_timeout(Some(Duration::from_secs(3))).unwrap();
            handler(stream);
        });
        let result = probe(&profile);
        worker.join().unwrap();
        assert!(matches!(result, Err(ref e) if e.contains("No direct fallback")));
    }

    #[test]
    fn http_connect_rejection_never_falls_back() {
        fixture(ProxyScheme::Http, |mut stream| {
            let mut request = Vec::new();
            let mut byte = [0u8; 1];
            while !request.ends_with(b"\r\n\r\n") && request.len() < 8192 {
                stream.read_exact(&mut byte).unwrap();
                request.push(byte[0]);
            }
            assert!(String::from_utf8_lossy(&request).starts_with("CONNECT www.cloudflare.com:443 HTTP/"));
            stream.write_all(b"HTTP/1.1 407 Proxy Authentication Required\r\nContent-Length: 0\r\nConnection: close\r\n\r\n").unwrap();
        });
    }

    #[test]
    fn socks5_rejection_never_falls_back() {
        fixture(ProxyScheme::Socks5, |mut stream| {
            let mut hello = [0u8; 2];
            stream.read_exact(&mut hello).unwrap();
            assert_eq!(hello[0], 5);
            let mut methods = vec![0u8; hello[1] as usize];
            stream.read_exact(&mut methods).unwrap();
            assert!(methods.contains(&0));
            stream.write_all(&[5, 255]).unwrap();
        });
    }
}


#[cfg(all(test, target_os = "macos"))]
mod preview_tls_tests {
    use super::*;
    use std::{io::{BufRead, BufReader}, net::TcpListener, process::{Child, Stdio}, time::Duration};
    struct Fixture { child: Child, dir: std::path::PathBuf, endpoint: String, http: u16, socks: u16 }
    impl Drop for Fixture {
        fn drop(&mut self) {
            let _ = self.child.kill();
            let _ = self.child.wait();
            let _ = std::fs::remove_dir_all(&self.dir);
        }
    }
    impl Fixture {
        fn start() -> Self {
            let dir = std::env::temp_dir().join(format!("launchanything-tls-{}-{}", std::process::id(),
                std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()));
            std::fs::create_dir(&dir).unwrap();
            let script = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../scripts/proxy-tls-fixture.mjs");
            let child = Command::new("node").arg(script).arg(&dir).stdout(Stdio::piped()).spawn().unwrap();
            let mut fixture = Self { child, dir, endpoint: String::new(), http: 0, socks: 0 };
            let mut ready = String::new();
            BufReader::new(fixture.child.stdout.take().unwrap()).read_line(&mut ready).unwrap();
            let data: serde_json::Value = serde_json::from_str(&ready).expect("TLS fixture ready");
            let origin = data["origin"].as_u64().unwrap();
            fixture.endpoint = format!("https://localhost:{origin}/trace");
            fixture.http = data["http"].as_u64().unwrap() as u16;
            fixture.socks = data["socks"].as_u64().unwrap() as u16;
            fixture
        }
    }
    #[test]
    fn trusted_tls_trace_through_both_proxy_protocols() {
        let fixture = Fixture::start();
        let mut profile = crate::model::AppState::default().profiles.remove(0);
        for (scheme, port) in [(ProxyScheme::Http, fixture.http), (ProxyScheme::Socks5, fixture.socks)] {
            profile.scheme = scheme;
            profile.port = port;
            let result = probe_with_endpoint(&profile, &fixture.endpoint, Some(&fixture.dir.join("cert.pem")), "5").unwrap();
            assert_eq!(result.ip, "192.0.2.44");
            assert_eq!(result.country, "US");
        }
        // The origin is reachable, so a direct fallback would falsely succeed.
        // A dead proxy must instead fail explicitly, even with a trusted origin.
        let closed = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        profile.port = closed.local_addr().unwrap().port();
        drop(closed);
        let err = probe_with_endpoint(&profile, &fixture.endpoint, Some(&fixture.dir.join("cert.pem")), "3").err().unwrap();
        assert!(err.contains("No direct fallback"));
        // A listening proxy that never responds must time out rather than bypass.
        let stalled = TcpListener::bind(("127.0.0.1", 0)).unwrap();
        profile.port = stalled.local_addr().unwrap().port();
        let worker = std::thread::spawn(move || {
            let (stream, _) = stalled.accept().unwrap();
            std::thread::sleep(Duration::from_millis(2600));
            drop(stream);
        });
        let result = probe_with_endpoint(&profile, &fixture.endpoint, Some(&fixture.dir.join("cert.pem")), "2");
        worker.join().unwrap();
        assert!(matches!(result, Err(ref e) if e.contains("curl exit 28") && e.contains("No direct fallback")));
    }
}
