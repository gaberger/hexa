//! The `landlock` adapter (ADR-2611291346 §3): Linux confinement with no
//! root, no daemon and no service.
//!
//! The command hexa starts is hexa itself, as a launcher
//! (`hexa __hexa-confine run <spec>`), which lives exactly as long as the
//! gate:
//!
//! 1. The launcher binds a unix socket in the run's control directory and
//!    answers it as an egress proxy: `CONNECT host:port` (or an absolute
//!    `http://` request) goes out only when `sandbox.allow_hosts` names the
//!    host; anything else is refused with 403.
//! 2. It starts the inside process in a new user and network namespace, with
//!    loopback up and nothing else: no route out but the socket.
//! 3. The inside process forwards `127.0.0.1:<port>` in its namespace to that
//!    socket, builds the Landlock rules (read everything but `deny_read`,
//!    write only the worktree, the caches, the run's `TMPDIR` and
//!    `write_allow`), and runs `bash -c` under them with `HTTP(S)_PROXY`
//!    pointing at the forwarder. Its exit is the gate's.

use std::path::{Path, PathBuf};
use std::sync::OnceLock;

use serde::{Deserialize, Serialize};

use crate::ports::{Availability, Confinement, ConfinementError, ConfinementPolicy, GateCommand};

/// The hidden verb the launcher answers to.
pub const VERB: &str = "__hexa-confine";

pub struct Landlock {
    /// The hexa binary the launcher is: the one running now.
    pub launcher: Option<PathBuf>,
}

/// What the launcher needs, written to the control directory by `wrap`.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Spec {
    pub shell: String,
    pub dir: PathBuf,
    pub tmp: PathBuf,
    pub writable: Vec<PathBuf>,
    pub deny_read: Vec<PathBuf>,
    pub allow_hosts: Vec<String>,
    pub sock: PathBuf,
    /// hexa's own proxy, if it reaches the network through one.
    pub upstream: Option<String>,
    /// The hosts hexa itself reaches without that proxy (its `NO_PROXY`).
    #[serde(default)]
    pub direct: Vec<String>,
}

/// The confined command's `NO_PROXY`. Loopback is always allowed inside
/// (the ADR's policy), so a test's own server on `127.0.0.1` or `::1` is
/// reached directly in the confinement's namespace, not handed to the egress
/// proxy, which dials from outside it. A loopback address the policy names
/// in `allow_hosts` means the launcher's loopback instead, so it stays on
/// the proxy.
fn inner_no_proxy(allow_hosts: &[String]) -> String {
    let named = |h: &str| {
        allow_hosts.iter().any(|a| {
            a.trim_matches(|c| c == '[' || c == ']')
                .eq_ignore_ascii_case(h)
        })
    };
    let mut v = vec!["localhost"];
    v.extend(["127.0.0.1", "::1"].into_iter().filter(|h| !named(h)));
    v.join(",")
}

/// hexa's own `NO_PROXY`, as hosts and `.suffix`es.
fn no_proxy() -> Vec<String> {
    ["NO_PROXY", "no_proxy"]
        .iter()
        .filter_map(|k| std::env::var(k).ok())
        .flat_map(|v| {
            v.split(',')
                .map(|h| h.trim().to_ascii_lowercase())
                .filter(|h| !h.is_empty())
                .collect::<Vec<_>>()
        })
        .collect()
}

fn err(code: &str, reason: String) -> ConfinementError {
    ConfinementError {
        code: code.into(),
        reason,
        setting: "sandbox.adapter".into(),
    }
}

/// The proxy hexa itself goes through, from its own environment: the
/// confined command never sees it, the launcher's egress proxy uses it.
///
/// A value whose scheme `dial` does not speak (`socks4://`, say) is passed
/// over for the next variable rather than handed on to fail every dial.
fn upstream_proxy() -> Option<String> {
    ["HTTPS_PROXY", "https_proxy", "ALL_PROXY", "all_proxy"]
        .iter()
        .find_map(|k| {
            std::env::var(k)
                .ok()
                .filter(|v| !v.trim().is_empty() && upstream_kind(v).is_some())
        })
}

impl Confinement for Landlock {
    fn name(&self) -> &'static str {
        "landlock"
    }

    fn probe(&self) -> Availability {
        static PROBE: OnceLock<Availability> = OnceLock::new();
        let Some(launcher) = &self.launcher else {
            return Availability::Unavailable(
                "this process is not the hexa binary, so nothing can launch the confinement".into(),
            );
        };
        if !launcher.is_file() {
            return Availability::Unavailable(format!("{} is not a file", launcher.display()));
        }
        PROBE.get_or_init(sys::probe).clone()
    }

    fn wrap(
        &self,
        cmd: GateCommand,
        policy: &ConfinementPolicy,
    ) -> Result<tokio::process::Command, ConfinementError> {
        let launcher = self
            .launcher
            .clone()
            .ok_or_else(|| err("confinement-unavailable", "no launcher binary".into()))?;
        let ctl = cmd.ctl();
        let mut writable = policy.writable.clone();
        writable.push(cmd.tmp.clone());
        let spec = Spec {
            shell: cmd.shell.clone(),
            dir: cmd.dir.clone(),
            tmp: cmd.tmp.clone(),
            writable,
            deny_read: policy.deny_read.clone(),
            allow_hosts: policy.allow_hosts.clone(),
            sock: ctl.join("proxy.sock"),
            upstream: upstream_proxy(),
            direct: no_proxy(),
        };
        let path = ctl.join("spec.json");
        let text =
            serde_json::to_string(&spec).map_err(|e| err("confinement-setup", e.to_string()))?;
        std::fs::write(&path, text)
            .map_err(|e| err("confinement-setup", format!("{}: {e}", path.display())))?;
        let mut c = tokio::process::Command::new(launcher);
        c.arg(VERB)
            .arg("run")
            .arg(&path)
            .current_dir(&cmd.dir)
            .env_clear();
        for (k, v) in &cmd.env {
            c.env(k, v);
        }
        Ok(c)
    }
}

/// The launcher's entry: `run <spec>` outside, `inside <spec>` in the namespaces.
/// Returns the exit code.
pub fn main(args: &[String]) -> i32 {
    let (mode, spec) = match args {
        [m, s, ..] => (m.as_str(), Path::new(s)),
        _ => {
            eprintln!("hexa: {VERB} needs a mode and a spec");
            return 125;
        }
    };
    let spec: Spec = match std::fs::read_to_string(spec)
        .map_err(|e| e.to_string())
        .and_then(|t| serde_json::from_str(&t).map_err(|e| e.to_string()))
    {
        Ok(s) => s,
        Err(e) => {
            eprintln!("hexa: confinement spec {}: {e}", spec.display());
            return 125;
        }
    };
    match mode {
        "run" => sys::run(&spec, &args[1]),
        "inside" => sys::inside(&spec),
        other => {
            eprintln!("hexa: {VERB}: unknown mode {other}");
            125
        }
    }
}

// ── the egress proxy (outside the namespace) ─────────────────────────────────

/// The request line and headers of one proxied request, as read.
struct Head {
    raw: Vec<u8>,
    method: String,
    target: String,
}

fn read_head<R: std::io::Read>(r: &mut R) -> std::io::Result<Head> {
    let mut raw = Vec::new();
    let mut byte = [0u8; 1];
    while !raw.ends_with(b"\r\n\r\n") {
        if r.read(&mut byte)? == 0 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::UnexpectedEof,
                "closed before the request ended",
            ));
        }
        raw.push(byte[0]);
        if raw.len() > 64 * 1024 {
            return Err(std::io::Error::new(
                std::io::ErrorKind::InvalidData,
                "request head too large",
            ));
        }
    }
    let first = String::from_utf8_lossy(&raw)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    let mut parts = first.split_whitespace();
    let method = parts.next().unwrap_or_default().to_string();
    let target = parts.next().unwrap_or_default().to_string();
    Ok(Head {
        raw,
        method,
        target,
    })
}

/// `host` and `port` of a CONNECT target or an absolute `http://` URL.
fn host_port(method: &str, target: &str) -> Option<(String, u16)> {
    let authority = if method.eq_ignore_ascii_case("CONNECT") {
        target.to_string()
    } else {
        let rest = target.strip_prefix("http://")?;
        rest.split('/').next()?.to_string()
    };
    let default = if method.eq_ignore_ascii_case("CONNECT") {
        443
    } else {
        80
    };
    // An IPv6 literal is bracketed and holds colons of its own: its port, if
    // any, follows the `]`. Splitting at the last `:` would cut inside it.
    let (host, port) = if let Some(rest) = authority.strip_prefix('[') {
        let (h, after) = rest.split_once(']')?;
        let port = match after {
            "" => default,
            a => a.strip_prefix(':')?.parse::<u16>().ok()?,
        };
        (h.to_string(), port)
    } else {
        // A port that does not parse makes the target malformed: it is
        // refused, never dialled on the default port under a `host:junk` name.
        // An unbracketed host with a colon left in it (a bare IPv6 literal) is
        // malformed too.
        let (h, port) = match authority.rsplit_once(':') {
            Some((h, p)) => (h, p.parse::<u16>().ok()?),
            None => (authority.as_str(), default),
        };
        if h.contains(':') {
            return None;
        }
        (h.to_string(), port)
    };
    (!host.is_empty()).then_some((host, port))
}

fn allowed(spec: &Spec, host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    spec.allow_hosts.iter().any(|a| a.eq_ignore_ascii_case(&h))
}

/// Whether hexa reaches `host` without its own proxy: loopback always, and
/// what its `NO_PROXY` names (`*`, or a domain). As curl and reqwest read
/// it, a domain matches itself and every host under it, with or without a
/// leading dot: `corp.example` and `.corp.example` both cover `a.corp.example`.
fn goes_direct(spec: &Spec, host: &str) -> bool {
    let h = host.trim_end_matches('.').to_ascii_lowercase();
    if h == "localhost" || h == "::1" || h.starts_with("127.") {
        return true;
    }
    spec.direct.iter().any(|d| {
        let d = d.trim().to_ascii_lowercase();
        let d = d
            .trim_start_matches('*')
            .trim_start_matches('.')
            .trim_end_matches('.');
        d.is_empty() || h == d || h.strip_suffix(d).is_some_and(|rest| rest.ends_with('.'))
    })
}

/// How hexa's own proxy is spoken to, from its URL's scheme: HTTP `CONNECT`
/// (`http://`, `https://`, or no scheme) or SOCKS5 (`socks5://`, `socks5h://`,
/// `socks://`, as `ALL_PROXY` often holds). `None` for a scheme `dial` cannot speak.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum UpstreamKind {
    Http,
    Socks5,
}

fn upstream_kind(up: &str) -> Option<UpstreamKind> {
    match up.trim().split_once("://") {
        None => Some(UpstreamKind::Http),
        Some((scheme, _)) => match scheme.to_ascii_lowercase().as_str() {
            "http" | "https" => Some(UpstreamKind::Http),
            "socks5" | "socks5h" | "socks" => Some(UpstreamKind::Socks5),
            _ => None,
        },
    }
}

/// The `host:port` to dial for hexa's own proxy URL, with the port its scheme
/// implies when the URL names none (80 for `http://`, 443 for `https://`,
/// 1080 for `socks*://`), and the base64 `user:pass` for
/// `Proxy-Authorization` when it carries one.
fn upstream_parts(up: &str) -> (String, Option<String>) {
    let (addr, userinfo) = upstream_split(up);
    (addr, userinfo.map(|u| base64(&percent_decode(u))))
}

/// The `host:port` to dial and the raw (still percent-encoded) userinfo.
fn upstream_split(up: &str) -> (String, Option<&str>) {
    let up = up.trim();
    let (rest, default_port) = match up.split_once("://") {
        Some((scheme, rest)) if scheme.eq_ignore_ascii_case("https") => (rest, 443),
        Some((scheme, rest)) if scheme.to_ascii_lowercase().starts_with("socks") => (rest, 1080),
        Some((_, rest)) => (rest, 80),
        None => (up, 80),
    };
    let authority = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (userinfo, hostport) = match authority.rsplit_once('@') {
        Some((u, h)) => (Some(u), h),
        None => (None, authority),
    };
    let has_port = match hostport.rsplit_once(':') {
        Some((h, p)) => {
            (!h.starts_with('[') || h.ends_with(']')) && !p.is_empty() && p.parse::<u16>().is_ok()
        }
        None => false,
    };
    let addr = if has_port {
        hostport.to_string()
    } else {
        format!("{}:{default_port}", hostport.trim_end_matches(':'))
    };
    (addr, userinfo.filter(|u| !u.is_empty()))
}

/// A SOCKS5 `CONNECT` (RFC 1928) to `host:port` over `s`, already connected to
/// the proxy, with username/password auth (RFC 1929) when the URL carries it.
/// The host goes by name, so the proxy resolves it (as `socks5h` asks; a
/// `socks5` proxy accepts a name as well).
fn socks5_connect(
    s: &mut std::net::TcpStream,
    userinfo: Option<&str>,
    host: &str,
    port: u16,
) -> std::io::Result<()> {
    use std::io::{Read, Write};
    let refused =
        |what: String| std::io::Error::other(format!("upstream socks proxy refused: {what}"));
    let creds = userinfo.map(|u| {
        let (user, pass) = u.split_once(':').unwrap_or((u, ""));
        (percent_decode(user), percent_decode(pass))
    });
    s.write_all(if creds.is_some() {
        &[5, 2, 0, 2]
    } else {
        &[5, 1, 0]
    })?;
    let mut pick = [0u8; 2];
    s.read_exact(&mut pick)?;
    match (pick, &creds) {
        ([5, 0], _) => {}
        ([5, 2], Some((user, pass))) => {
            if user.len() > 255 || pass.len() > 255 {
                return Err(refused("credentials longer than 255 bytes".into()));
            }
            let mut m = vec![1, user.len() as u8];
            m.extend_from_slice(user);
            m.push(pass.len() as u8);
            m.extend_from_slice(pass);
            s.write_all(&m)?;
            let mut r = [0u8; 2];
            s.read_exact(&mut r)?;
            if r[1] != 0 {
                return Err(refused("authentication failed".into()));
            }
        }
        (p, _) => return Err(refused(format!("no acceptable auth method ({p:?})"))),
    }
    let mut req = vec![5, 1, 0];
    if let Ok(ip) = host.parse::<std::net::IpAddr>() {
        match ip {
            std::net::IpAddr::V4(v4) => {
                req.push(1);
                req.extend_from_slice(&v4.octets());
            }
            std::net::IpAddr::V6(v6) => {
                req.push(4);
                req.extend_from_slice(&v6.octets());
            }
        }
    } else {
        if host.len() > 255 {
            return Err(refused("host name longer than 255 bytes".into()));
        }
        req.push(3);
        req.push(host.len() as u8);
        req.extend_from_slice(host.as_bytes());
    }
    req.extend_from_slice(&port.to_be_bytes());
    s.write_all(&req)?;
    let mut rep = [0u8; 4];
    s.read_exact(&mut rep)?;
    if rep[0] != 5 || rep[1] != 0 {
        return Err(refused(format!("reply code {}", rep[1])));
    }
    let bound = match rep[3] {
        1 => 4,
        4 => 16,
        3 => {
            let mut n = [0u8; 1];
            s.read_exact(&mut n)?;
            n[0] as usize
        }
        t => return Err(refused(format!("address type {t}"))),
    };
    let mut rest = vec![0u8; bound + 2];
    s.read_exact(&mut rest)?;
    Ok(())
}

/// `%XX` escapes in a URL's userinfo, decoded to the bytes they stand for.
fn percent_decode(s: &str) -> Vec<u8> {
    let b = s.as_bytes();
    let mut out = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let hex = |c: u8| (c as char).to_digit(16);
        if b[i] == b'%' && i + 2 < b.len() {
            if let (Some(h), Some(l)) = (hex(b[i + 1]), hex(b[i + 2])) {
                out.push((h * 16 + l) as u8);
                i += 3;
                continue;
            }
        }
        out.push(b[i]);
        i += 1;
    }
    out
}

/// Standard base64 with padding, for an HTTP Basic credential.
fn base64(bytes: &[u8]) -> String {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut out = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for c in bytes.chunks(3) {
        let n = (c[0] as u32) << 16
            | (*c.get(1).unwrap_or(&0) as u32) << 8
            | *c.get(2).unwrap_or(&0) as u32;
        for (k, shift) in [18, 12, 6, 0].into_iter().enumerate() {
            if k <= c.len() {
                out.push(T[(n >> shift & 63) as usize] as char);
            } else {
                out.push('=');
            }
        }
    }
    out
}

/// A TCP connection to `host:port`, through hexa's own proxy when it has one.
fn dial(spec: &Spec, host: &str, port: u16) -> std::io::Result<std::net::TcpStream> {
    use std::io::Write;
    let Some(up) = spec.upstream.as_ref().filter(|_| !goes_direct(spec, host)) else {
        return std::net::TcpStream::connect((host, port));
    };
    if upstream_kind(up) == Some(UpstreamKind::Socks5) {
        let (addr, userinfo) = upstream_split(up);
        let mut s = std::net::TcpStream::connect(addr.as_str())?;
        socks5_connect(&mut s, userinfo, host, port)?;
        return Ok(s);
    }
    let (addr, auth) = upstream_parts(up);
    let mut s = std::net::TcpStream::connect(addr.as_str())?;
    let auth = auth
        .map(|a| format!("Proxy-Authorization: Basic {a}\r\n"))
        .unwrap_or_default();
    // `host_port` strips an IPv6 literal's brackets; the authority needs them back.
    let target = if host.contains(':') {
        format!("[{host}]:{port}")
    } else {
        format!("{host}:{port}")
    };
    write!(
        s,
        "CONNECT {target} HTTP/1.1\r\nHost: {target}\r\n{auth}\r\n"
    )?;
    let head = read_head(&mut s)?;
    let status = String::from_utf8_lossy(&head.raw)
        .lines()
        .next()
        .unwrap_or_default()
        .to_string();
    if status.split_whitespace().nth(1) != Some("200") {
        return Err(std::io::Error::other(format!(
            "upstream proxy refused: {status}"
        )));
    }
    Ok(s)
}

fn splice<A, B>(a: A, b: B)
where
    A: std::io::Read + std::io::Write + Send + 'static + TryCloneStream,
    B: std::io::Read + std::io::Write + Send + 'static + TryCloneStream,
{
    let (Ok(mut a2), Ok(mut b2)) = (a.try_clone_stream(), b.try_clone_stream()) else {
        return;
    };
    let (mut a, mut b) = (a, b);
    let t = std::thread::spawn(move || {
        let _ = std::io::copy(&mut a2, &mut b2);
        b2.shutdown_write();
    });
    let _ = std::io::copy(&mut b, &mut a);
    a.shutdown_write();
    let _ = t.join();
}

/// A stream that can be cloned and half-closed, so a splice can run both ways.
pub trait TryCloneStream: Sized {
    fn try_clone_stream(&self) -> std::io::Result<Self>;
    fn shutdown_write(&self);
}

impl TryCloneStream for std::net::TcpStream {
    fn try_clone_stream(&self) -> std::io::Result<Self> {
        self.try_clone()
    }
    fn shutdown_write(&self) {
        let _ = self.shutdown(std::net::Shutdown::Write);
    }
}

#[cfg(unix)]
impl TryCloneStream for std::os::unix::net::UnixStream {
    fn try_clone_stream(&self) -> std::io::Result<Self> {
        self.try_clone()
    }
    fn shutdown_write(&self) {
        let _ = self.shutdown(std::net::Shutdown::Write);
    }
}

/// Answer one connection from inside: let it out to an allowed host, or refuse it.
#[cfg(unix)]
fn proxy_one(spec: &Spec, mut client: std::os::unix::net::UnixStream) {
    use std::io::Write;
    let Ok(head) = read_head(&mut client) else {
        return;
    };
    let Some((host, port)) = host_port(&head.method, &head.target) else {
        let _ = client.write_all(b"HTTP/1.1 400 Bad Request\r\nConnection: close\r\n\r\n");
        return;
    };
    if !allowed(spec, &host) {
        let body = format!("hexa: {host} is not in sandbox.allow_hosts (ADR-2611291346)\n");
        let _ = write!(
            client,
            "HTTP/1.1 403 Forbidden\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        return;
    }
    let mut upstream = match dial(spec, &host, port) {
        Ok(s) => s,
        Err(e) => {
            let body = format!("hexa: cannot reach {host}:{port}: {e}\n");
            let _ = write!(
                client,
                "HTTP/1.1 502 Bad Gateway\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            return;
        }
    };
    if head.method.eq_ignore_ascii_case("CONNECT") {
        if client
            .write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
            .is_err()
        {
            return;
        }
    } else if upstream.write_all(&head.raw).is_err() {
        return;
    }
    splice(client, upstream);
}

// ── the kernel parts ─────────────────────────────────────────────────────────

#[cfg(target_os = "linux")]
mod sys {
    use super::*;
    use std::ffi::CString;
    use std::os::unix::ffi::OsStrExt;
    use std::os::unix::process::{CommandExt, ExitStatusExt};

    const SYS_CREATE_RULESET: libc::c_long = 444;
    const SYS_ADD_RULE: libc::c_long = 445;
    const SYS_RESTRICT_SELF: libc::c_long = 446;
    const CREATE_RULESET_VERSION: u32 = 1;
    const RULE_PATH_BENEATH: u32 = 1;

    const EXECUTE: u64 = 1 << 0;
    const WRITE_FILE: u64 = 1 << 1;
    const READ_FILE: u64 = 1 << 2;
    const READ_DIR: u64 = 1 << 3;
    const REMOVE_DIR: u64 = 1 << 4;
    const REMOVE_FILE: u64 = 1 << 5;
    const MAKE_CHAR: u64 = 1 << 6;
    const MAKE_DIR: u64 = 1 << 7;
    const MAKE_REG: u64 = 1 << 8;
    const MAKE_SOCK: u64 = 1 << 9;
    const MAKE_FIFO: u64 = 1 << 10;
    const MAKE_BLOCK: u64 = 1 << 11;
    const MAKE_SYM: u64 = 1 << 12;
    const REFER: u64 = 1 << 13;
    const TRUNCATE: u64 = 1 << 14;
    const IOCTL_DEV: u64 = 1 << 15;
    const FILE_ONLY: u64 = EXECUTE | WRITE_FILE | READ_FILE | TRUNCATE | IOCTL_DEV;
    const SCOPE_ABSTRACT_UNIX: u64 = 1 << 0;
    const SCOPE_SIGNAL: u64 = 1 << 1;

    #[repr(C)]
    struct RulesetAttr {
        handled_access_fs: u64,
        handled_access_net: u64,
        scoped: u64,
    }

    #[repr(C, packed)]
    struct PathBeneath {
        allowed_access: u64,
        parent_fd: i32,
    }

    fn abi() -> i64 {
        // SAFETY: the version query takes no attribute and no size.
        unsafe {
            libc::syscall(
                SYS_CREATE_RULESET,
                std::ptr::null::<RulesetAttr>(),
                0usize,
                CREATE_RULESET_VERSION,
            ) as i64
        }
    }

    fn handled(abi: i64) -> u64 {
        let mut fs = EXECUTE
            | WRITE_FILE
            | READ_FILE
            | READ_DIR
            | REMOVE_DIR
            | REMOVE_FILE
            | MAKE_CHAR
            | MAKE_DIR
            | MAKE_REG
            | MAKE_SOCK
            | MAKE_FIFO
            | MAKE_BLOCK
            | MAKE_SYM;
        if abi >= 2 {
            fs |= REFER;
        }
        if abi >= 3 {
            fs |= TRUNCATE;
        }
        if abi >= 5 {
            fs |= IOCTL_DEV;
        }
        fs
    }

    /// Whether this kernel has Landlock and lets an unprivileged process make
    /// a user and network namespace.
    pub fn probe() -> Availability {
        let v = abi();
        if v < 1 {
            return Availability::Unavailable(format!(
                "no Landlock in the kernel ({})",
                std::io::Error::last_os_error()
            ));
        }
        // The probe takes every step the run takes, map writes included: a
        // gate already inside a confinement can unshare but not write its
        // maps, and a probe that stopped at unshare called that available.
        let mut c = std::process::Command::new("true");
        c.stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null());
        in_new_namespaces(&mut c);
        match c.status() {
            Ok(s) if s.success() => Availability::Available,
            Ok(s) => Availability::Unavailable(format!("a probe in new namespaces exited {s}")),
            Err(e) => {
                Availability::Unavailable(format!("cannot start a process in new namespaces: {e}"))
            }
        }
    }

    fn code_of(s: std::process::ExitStatus) -> i32 {
        s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0))
    }

    /// The address to bind or connect `sock` at. A unix socket's address
    /// holds at most 107 bytes, and each confinement a gate starts inside
    /// another puts its run directory under the outer one's TMPDIR, so a
    /// nested run's socket outgrows it. A longer path is reached through
    /// its directory, held open: `/proc/self/fd/<n>/proxy.sock`. Keep the
    /// returned directory open while the address is in use.
    pub(super) fn short_sock(sock: &Path) -> std::io::Result<(Option<std::fs::File>, PathBuf)> {
        use std::os::unix::io::AsRawFd;
        if sock.as_os_str().len() < 100 {
            return Ok((None, sock.to_path_buf()));
        }
        let (Some(parent), Some(name)) = (sock.parent(), sock.file_name()) else {
            return Ok((None, sock.to_path_buf()));
        };
        let dir = std::fs::File::open(parent)?;
        let at = PathBuf::from(format!("/proc/self/fd/{}", dir.as_raw_fd())).join(name);
        Ok((Some(dir), at))
    }

    /// Outside: serve the egress proxy, start the inside process in new
    /// namespaces, and exit as it does.
    pub fn run(spec: &Spec, spec_path: &str) -> i32 {
        let _ = std::fs::remove_file(&spec.sock);
        let bound = short_sock(&spec.sock)
            .and_then(|(_dir, at)| std::os::unix::net::UnixListener::bind(at));
        let listener = match bound {
            Ok(l) => l,
            Err(e) => {
                eprintln!("hexa: confinement proxy {}: {e}", spec.sock.display());
                return 125;
            }
        };
        let served = spec.clone();
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let spec = served.clone();
                std::thread::spawn(move || proxy_one(&spec, conn));
            }
        });
        let exe = match std::env::current_exe() {
            Ok(e) => e,
            Err(e) => {
                eprintln!("hexa: confinement launcher: {e}");
                return 125;
            }
        };
        let mut c = std::process::Command::new(exe);
        c.arg(VERB).arg("inside").arg(spec_path);
        in_new_namespaces(&mut c);
        match c.status() {
            Ok(s) => code_of(s),
            Err(e) => {
                eprintln!("hexa: confinement: cannot start the gate in new namespaces: {e}");
                125
            }
        }
    }

    /// Start `c` in a new user and network namespace, mapped to this user,
    /// with loopback up.
    fn in_new_namespaces(c: &mut std::process::Command) {
        // Built before the fork: the child writes them with raw syscalls only.
        let (uid, gid) = unsafe { (libc::getuid(), libc::getgid()) };
        let uid_map = format!("{uid} {uid} 1\n").into_bytes();
        let gid_map = format!("{gid} {gid} 1\n").into_bytes();
        let paths = [
            c"/proc/self/setgroups",
            c"/proc/self/uid_map",
            c"/proc/self/gid_map",
        ];
        // SAFETY: only async-signal-safe calls (prctl, unshare, open, write,
        // close, socket, ioctl) run between fork and exec.
        unsafe {
            c.pre_exec(move || {
                libc::prctl(
                    libc::PR_SET_PDEATHSIG,
                    libc::SIGKILL as libc::c_ulong,
                    0,
                    0,
                    0,
                );
                if libc::unshare(libc::CLONE_NEWUSER | libc::CLONE_NEWNET) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                for (p, body) in
                    paths
                        .iter()
                        .zip([b"deny".as_slice(), uid_map.as_slice(), gid_map.as_slice()])
                {
                    let fd = libc::open(p.as_ptr(), libc::O_WRONLY | libc::O_CLOEXEC);
                    if fd < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                    let n = libc::write(fd, body.as_ptr() as *const libc::c_void, body.len());
                    libc::close(fd);
                    if n < 0 {
                        return Err(std::io::Error::last_os_error());
                    }
                }
                lo_up()
            });
        }
    }

    /// Bring loopback up in this network namespace.
    unsafe fn lo_up() -> std::io::Result<()> {
        let s = libc::socket(libc::AF_INET, libc::SOCK_DGRAM | libc::SOCK_CLOEXEC, 0);
        if s < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let mut req: libc::ifreq = std::mem::zeroed();
        for (i, b) in b"lo".iter().enumerate() {
            req.ifr_name[i] = *b as libc::c_char;
        }
        req.ifr_ifru.ifru_flags =
            (libc::IFF_UP | libc::IFF_LOOPBACK | libc::IFF_RUNNING) as libc::c_short;
        let r = libc::ioctl(s, libc::SIOCSIFFLAGS as _, &req);
        libc::close(s);
        if r != 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    }

    fn open_path(p: &Path, follow: bool) -> Option<i32> {
        let c = CString::new(p.as_os_str().as_bytes()).ok()?;
        let flags = libc::O_PATH | libc::O_CLOEXEC | if follow { 0 } else { libc::O_NOFOLLOW };
        // SAFETY: a valid NUL-terminated path.
        let fd = unsafe { libc::open(c.as_ptr(), flags) };
        (fd >= 0).then_some(fd)
    }

    fn add_rule(ruleset: i32, path: &Path, access: u64, follow: bool) {
        let Ok(meta) = (if follow {
            std::fs::metadata(path)
        } else {
            std::fs::symlink_metadata(path)
        }) else {
            return;
        };
        if meta.file_type().is_symlink() {
            return;
        }
        let access = if meta.is_dir() {
            access
        } else {
            access & FILE_ONLY
        };
        if access == 0 {
            return;
        }
        let Some(fd) = open_path(path, follow) else {
            return;
        };
        let rule = PathBeneath {
            allowed_access: access,
            parent_fd: fd,
        };
        // SAFETY: the rule outlives the call; the fd is ours.
        unsafe {
            libc::syscall(
                SYS_ADD_RULE,
                ruleset,
                RULE_PATH_BENEATH,
                &rule as *const PathBeneath,
                0u32,
            );
            libc::close(fd);
        }
    }

    /// Rules granting `access` to everything under `dir` except the denied
    /// paths: where nothing below is denied, one rule; otherwise one per
    /// entry, leaving the denied ones out, and `dir` itself gets only
    /// `split`. Landlock rules add up and an ancestor's rule covers all
    /// beneath it, so a rule on any ancestor of a denied path would grant it
    /// back: `split` must hold only rights that touch no existing file's
    /// contents. Symlinks get no rule of their own: what they point to is
    /// governed by its own. `rule` receives (path, access, follow).
    fn add_beneath(
        rule: &mut dyn FnMut(&Path, u64, bool),
        dir: &Path,
        deny: &[PathBuf],
        access: u64,
        split: u64,
        follow: bool,
    ) {
        if deny.iter().any(|d| dir.starts_with(d)) {
            return;
        }
        let below: Vec<PathBuf> = deny
            .iter()
            .filter(|d| d.starts_with(dir) && *d != dir)
            .cloned()
            .collect();
        if below.is_empty() {
            rule(dir, access, follow);
            return;
        }
        if split & access != 0 {
            rule(dir, split & access, follow);
        }
        let Ok(rd) = std::fs::read_dir(dir) else {
            return;
        };
        for e in rd.flatten() {
            let p = e.path();
            let Ok(ft) = e.file_type() else { continue };
            if ft.is_symlink() {
                continue;
            }
            if ft.is_dir() {
                add_beneath(rule, &p, &below, access, split, false);
            } else if !below.contains(&p) {
                rule(&p, access, false);
            }
        }
    }

    /// What an ancestor of a denied path keeps of a writable rule: listing
    /// it and making new entries, never reading, writing, truncating or
    /// removing what is already there.
    const SPLIT_WRITE: u64 = READ_DIR | MAKE_DIR | MAKE_REG | MAKE_SOCK | MAKE_FIFO | MAKE_SYM;

    /// What an ancestor of a denied path keeps of the read rule: listing it.
    /// Without it `/`, `/home` and `$HOME` cannot be opened as directories
    /// (`ls ~`, `find /`), since a rule on a child never covers its parent.
    /// It lists the denied path's names too, never their contents.
    const SPLIT_READ: u64 = READ_DIR;

    /// The rules for a spec, before any is added: reads everywhere and full
    /// access under the writable paths, denied paths excepted from both.
    fn rules(spec: &Spec, read: u64, fs: u64, rule: &mut dyn FnMut(&Path, u64, bool)) {
        let deny: Vec<PathBuf> = spec
            .deny_read
            .iter()
            .filter_map(|d| std::fs::canonicalize(d).ok())
            .collect();
        add_beneath(rule, Path::new("/"), &deny, read, SPLIT_READ, true);
        for w in &spec.writable {
            let Some(w) = existing(w) else {
                continue;
            };
            add_beneath(rule, &w, &deny, fs, SPLIT_WRITE, true);
        }
    }

    /// `w`, canonical, made first when it does not exist yet: a rule attaches
    /// only to a path that exists, and its parent is not writable inside, so
    /// a first-run cache (`~/.cargo`, `~/go`) or a `write_allow` entry left
    /// out here could never be made at all. A name with an extension
    /// (`~/.claude.json`) is made as an empty file, anything else as a
    /// directory. One that cannot be made is said, not dropped silently.
    fn existing(w: &Path) -> Option<PathBuf> {
        if let Ok(c) = std::fs::canonicalize(w) {
            return Some(c);
        }
        let made = if w.extension().is_some() {
            w.parent()
                .map_or(Ok(()), std::fs::create_dir_all)
                .and_then(|()| {
                    std::fs::OpenOptions::new()
                        .write(true)
                        .create_new(true)
                        .open(w)
                        .map(drop)
                })
        } else {
            std::fs::create_dir_all(w)
        };
        match made.and_then(|()| std::fs::canonicalize(w)) {
            Ok(c) => Some(c),
            Err(e) => {
                eprintln!(
                    "hexa: confinement: writable path {} does not exist and cannot be made: {e}",
                    w.display()
                );
                None
            }
        }
    }

    fn ruleset(spec: &Spec) -> std::io::Result<i32> {
        let v = abi();
        let fs = handled(v);
        let attr = RulesetAttr {
            handled_access_fs: fs,
            handled_access_net: 0,
            scoped: if v >= 6 {
                SCOPE_ABSTRACT_UNIX | SCOPE_SIGNAL
            } else {
                0
            },
        };
        let size: usize = if v >= 6 {
            24
        } else if v >= 4 {
            16
        } else {
            8
        };
        // SAFETY: attr is valid for `size` bytes.
        let raw =
            unsafe { libc::syscall(SYS_CREATE_RULESET, &attr as *const RulesetAttr, size, 0u32) };
        if raw < 0 {
            return Err(std::io::Error::last_os_error());
        }
        let rs = i32::try_from(raw).map_err(|_| {
            std::io::Error::other(format!(
                "Landlock returned {raw}, which is not a descriptor"
            ))
        })?;
        let read = (EXECUTE | READ_FILE | READ_DIR) & fs;
        rules(spec, read, fs, &mut |p, access, follow| {
            add_rule(rs, p, access, follow)
        });
        for dev in [
            "/dev/null",
            "/dev/zero",
            "/dev/full",
            "/dev/random",
            "/dev/urandom",
            "/dev/tty",
            "/dev/ptmx",
            "/dev/pts",
        ] {
            add_rule(
                rs,
                Path::new(dev),
                (READ_FILE | WRITE_FILE | TRUNCATE | IOCTL_DEV | READ_DIR) & fs,
                true,
            );
        }
        Ok(rs)
    }

    /// Inside the namespaces: forward loopback to the proxy socket, then run
    /// the gate under Landlock.
    pub fn inside(spec: &Spec) -> i32 {
        let listener = match std::net::TcpListener::bind("127.0.0.1:0") {
            Ok(l) => l,
            Err(e) => {
                eprintln!("hexa: confinement forwarder: {e}");
                return 125;
            }
        };
        let port = listener.local_addr().map(|a| a.port()).unwrap_or(0);
        let (dir, sock) = match short_sock(&spec.sock) {
            Ok(s) => s,
            Err(e) => {
                eprintln!("hexa: confinement forwarder {}: {e}", spec.sock.display());
                return 125;
            }
        };
        let dir = std::sync::Arc::new(dir);
        std::thread::spawn(move || {
            for conn in listener.incoming() {
                let Ok(conn) = conn else { continue };
                let sock = sock.clone();
                let _dir = dir.clone();
                std::thread::spawn(move || {
                    if let Ok(up) = std::os::unix::net::UnixStream::connect(&sock) {
                        splice(conn, up);
                    }
                });
            }
        });
        let rs = match ruleset(spec) {
            Ok(rs) => rs,
            Err(e) => {
                eprintln!("hexa: confinement: Landlock rules: {e}");
                return 125;
            }
        };
        let proxy = format!("http://127.0.0.1:{port}");
        let mut c = std::process::Command::new("bash");
        c.arg("-c")
            .arg(format!("set -o pipefail; {}", spec.shell))
            .current_dir(&spec.dir);
        for k in [
            "HTTP_PROXY",
            "HTTPS_PROXY",
            "http_proxy",
            "https_proxy",
            "ALL_PROXY",
            "all_proxy",
        ] {
            c.env(k, &proxy);
        }
        let direct = super::inner_no_proxy(&spec.allow_hosts);
        c.env("NO_PROXY", &direct).env("no_proxy", &direct);
        // SAFETY: prctl and landlock_restrict_self are async-signal-safe syscalls.
        unsafe {
            c.pre_exec(move || {
                libc::prctl(
                    libc::PR_SET_PDEATHSIG,
                    libc::SIGKILL as libc::c_ulong,
                    0,
                    0,
                    0,
                );
                if libc::prctl(libc::PR_SET_NO_NEW_PRIVS, 1, 0, 0, 0) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                if libc::syscall(SYS_RESTRICT_SELF, rs, 0u32) != 0 {
                    return Err(std::io::Error::last_os_error());
                }
                Ok(())
            });
        }
        let status = c.status();
        // SAFETY: our own descriptor.
        unsafe { libc::close(rs) };
        match status {
            Ok(s) => code_of(s),
            Err(e) => {
                eprintln!("hexa: confinement: cannot start bash under Landlock: {e}");
                126
            }
        }
    }

    #[cfg(test)]
    mod tests {
        use super::*;

        #[test]
        fn a_socket_too_long_to_address_is_bound_and_reached_through_its_directory() {
            let mut d = std::env::temp_dir().join(format!("hexa-sock-{}", std::process::id()));
            while d.as_os_str().len() < 120 {
                d = d.join("nested-run-directory");
            }
            std::fs::create_dir_all(&d).unwrap();
            let sock = d.join("proxy.sock");
            assert!(
                std::os::unix::net::UnixListener::bind(&sock).is_err(),
                "the long path itself is refused"
            );
            let (_held, at) = short_sock(&sock).unwrap();
            assert!(at.as_os_str().len() < 100, "{}", at.display());
            let listener = std::os::unix::net::UnixListener::bind(&at).unwrap();
            assert!(sock.exists(), "the socket is made at its real path");
            let (_held2, at2) = short_sock(&sock).unwrap();
            let _c = std::os::unix::net::UnixStream::connect(&at2).unwrap();
            let (_conn, _) = listener.accept().unwrap();
            let short = std::env::temp_dir().join("s.sock");
            assert_eq!(
                short_sock(&short).unwrap().1,
                short,
                "a short path is used as it is"
            );
            let _ = std::fs::remove_dir_all(
                std::env::temp_dir().join(format!("hexa-sock-{}", std::process::id())),
            );
        }

        const FULL: u64 = (1 << 16) - 1;
        const READ: u64 = EXECUTE | READ_FILE | READ_DIR;

        fn spec(writable: Vec<PathBuf>, deny_read: Vec<PathBuf>) -> Spec {
            Spec {
                shell: String::new(),
                dir: PathBuf::new(),
                tmp: PathBuf::new(),
                writable,
                deny_read,
                allow_hosts: vec![],
                sock: PathBuf::new(),
                upstream: None,
                direct: vec![],
            }
        }

        /// The access the rules grant `target`: Landlock adds up every rule
        /// on the path itself or any ancestor.
        fn granted(rules: &[(PathBuf, u64)], target: &Path) -> u64 {
            rules
                .iter()
                .filter(|(p, _)| target.starts_with(p))
                .fold(0, |a, (_, r)| a | r)
        }

        fn collect(s: &Spec) -> Vec<(PathBuf, u64)> {
            let mut out = vec![];
            rules(s, READ, FULL, &mut |p, a, _| out.push((p.to_path_buf(), a)));
            out
        }

        #[test]
        fn a_denied_path_inside_a_writable_one_is_neither_read_nor_written() {
            let t = tempfile::tempdir().unwrap();
            let w = std::fs::canonicalize(t.path()).unwrap();
            std::fs::create_dir_all(w.join("src")).unwrap();
            std::fs::create_dir_all(w.join(".ssh")).unwrap();
            std::fs::write(w.join("src/a.rs"), "").unwrap();
            std::fs::write(w.join(".env"), "TOKEN=x").unwrap();
            std::fs::write(w.join(".ssh/id"), "key").unwrap();
            let s = spec(vec![w.clone()], vec![w.join(".env"), w.join(".ssh")]);
            let r = collect(&s);
            for denied in [w.join(".env"), w.join(".ssh"), w.join(".ssh/id")] {
                let g = granted(&r, &denied);
                assert_eq!(
                    g & (READ_FILE | WRITE_FILE | TRUNCATE | REMOVE_FILE | REMOVE_DIR | REFER),
                    0,
                    "{} is denied but granted {g:#x}",
                    denied.display()
                );
            }
            assert_eq!(granted(&r, &w.join("src/a.rs")) & FULL, FULL);
            let root = granted(&r, &w);
            assert!(root & MAKE_REG != 0 && root & READ_FILE == 0, "{root:#x}");
        }

        #[test]
        fn a_writable_path_inside_a_denied_one_gets_nothing() {
            let t = tempfile::tempdir().unwrap();
            let d = std::fs::canonicalize(t.path()).unwrap();
            std::fs::create_dir_all(d.join("w")).unwrap();
            std::fs::write(d.join("w/f"), "").unwrap();
            let r = collect(&spec(vec![d.join("w")], vec![d.clone()]));
            // A file can only be granted file rights; READ_DIR on it is inert.
            assert_eq!(granted(&r, &d.join("w/f")) & FILE_ONLY, 0);
        }

        #[test]
        fn a_writable_path_that_does_not_exist_yet_is_made_and_granted() {
            let t = tempfile::tempdir().unwrap();
            let h = std::fs::canonicalize(t.path()).unwrap();
            let cache = h.join(".cache/go-build");
            let file = h.join(".claude.json");
            let r = collect(&spec(
                vec![h.join(".cargo"), cache.clone(), file.clone()],
                vec![],
            ));
            for dir in [h.join(".cargo"), cache] {
                assert!(dir.is_dir(), "{} was not made", dir.display());
                assert_eq!(
                    granted(&r, &dir.join("registry")) & FULL,
                    FULL,
                    "{}",
                    dir.display()
                );
            }
            assert!(file.is_file(), "{} was not made", file.display());
            let g = granted(&r, &file);
            assert!(g & WRITE_FILE != 0 && g & READ_FILE != 0, "{g:#x}");
            // Only the named paths: their parent stays read-only.
            assert_eq!(granted(&r, &h) & (MAKE_REG | MAKE_DIR | WRITE_FILE), 0);
        }

        #[test]
        fn every_ancestor_of_a_denied_path_can_still_be_listed() {
            let t = tempfile::tempdir().unwrap();
            let h = std::fs::canonicalize(t.path()).unwrap();
            std::fs::create_dir_all(h.join(".ssh")).unwrap();
            std::fs::write(h.join(".ssh/id"), "key").unwrap();
            let r = collect(&spec(vec![], vec![h.join(".ssh")]));
            let mut a = Some(h.as_path());
            while let Some(dir) = a {
                assert!(
                    granted(&r, dir) & READ_DIR != 0,
                    "{} is an ancestor of a denied path and cannot be listed",
                    dir.display()
                );
                a = dir.parent();
            }
            for denied in [h.join(".ssh"), h.join(".ssh/id")] {
                assert_eq!(granted(&r, &denied) & READ_FILE, 0, "{}", denied.display());
            }
        }
    }
}

#[cfg(not(target_os = "linux"))]
mod sys {
    use super::*;

    pub fn probe() -> Availability {
        Availability::Unavailable("Landlock is Linux's".into())
    }

    pub fn run(_spec: &Spec, _spec_path: &str) -> i32 {
        eprintln!("hexa: the landlock adapter runs only on Linux");
        125
    }

    pub fn inside(_spec: &Spec) -> i32 {
        125
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_connect_target_and_an_absolute_url_name_their_host_and_port() {
        assert_eq!(
            host_port("CONNECT", "crates.io:443"),
            Some(("crates.io".into(), 443))
        );
        assert_eq!(
            host_port("GET", "http://127.0.0.1:8080/x"),
            Some(("127.0.0.1".into(), 8080))
        );
        assert_eq!(
            host_port("GET", "http://example.org/x"),
            Some(("example.org".into(), 80))
        );
        assert_eq!(host_port("CONNECT", "[::1]:443"), Some(("::1".into(), 443)));
        assert_eq!(host_port("GET", "/relative"), None);
    }

    #[test]
    fn a_bracketed_ipv6_target_without_a_port_takes_the_method_default() {
        assert_eq!(
            host_port("CONNECT", "[2001:db8::1]"),
            Some(("2001:db8::1".into(), 443))
        );
        assert_eq!(host_port("CONNECT", "[::1]"), Some(("::1".into(), 443)));
        assert_eq!(
            host_port("GET", "http://[2001:db8::1]/x"),
            Some(("2001:db8::1".into(), 80))
        );
        assert_eq!(
            host_port("GET", "http://[2001:db8::1]:8080/x"),
            Some(("2001:db8::1".into(), 8080))
        );
        assert_eq!(host_port("CONNECT", "[::1]:nope"), None);
        assert_eq!(host_port("CONNECT", "[::1"), None);
    }

    #[test]
    fn a_target_whose_port_does_not_parse_is_refused() {
        assert_eq!(host_port("CONNECT", "crates.io:junk"), None);
        assert_eq!(host_port("CONNECT", "crates.io:"), None);
        assert_eq!(host_port("CONNECT", "crates.io:99999"), None);
        assert_eq!(host_port("GET", "http://example.org:junk/x"), None);
        // An unbracketed IPv6 literal is not an authority.
        assert_eq!(host_port("CONNECT", "::1"), None);
        assert_eq!(host_port("CONNECT", "2001:db8::1:443"), None);
        assert_eq!(
            host_port("CONNECT", "crates.io"),
            Some(("crates.io".into(), 443))
        );
    }

    #[test]
    fn only_a_named_host_goes_out() {
        let spec = Spec {
            shell: String::new(),
            dir: PathBuf::new(),
            tmp: PathBuf::new(),
            writable: vec![],
            deny_read: vec![],
            allow_hosts: vec!["crates.io".into()],
            sock: PathBuf::new(),
            upstream: None,
            direct: vec![".internal".into()],
        };
        assert!(allowed(&spec, "crates.io"));
        assert!(allowed(&spec, "CRATES.IO."));
        assert!(!allowed(&spec, "static.crates.io"));
        assert!(
            !allowed(&spec, "127.0.0.1"),
            "the host's loopback is not the confinement's"
        );
        assert!(
            goes_direct(&spec, "127.0.0.1")
                && goes_direct(&spec, "a.internal")
                && !goes_direct(&spec, "crates.io")
        );
    }

    #[test]
    fn loopback_goes_direct_inside_unless_the_policy_names_it() {
        assert_eq!(inner_no_proxy(&[]), "localhost,127.0.0.1,::1");
        let named = vec!["127.0.0.1".to_string(), "[::1]".to_string()];
        assert_eq!(inner_no_proxy(&named), "localhost");
    }

    #[test]
    fn a_no_proxy_domain_without_a_dot_covers_its_subdomains_as_curl_does() {
        let spec = |d: &str| Spec {
            shell: String::new(),
            dir: PathBuf::new(),
            tmp: PathBuf::new(),
            writable: vec![],
            deny_read: vec![],
            allow_hosts: vec![],
            sock: PathBuf::new(),
            upstream: None,
            direct: vec![d.into()],
        };
        for d in [
            "corp.example",
            ".corp.example",
            "*.corp.example",
            "Corp.Example.",
        ] {
            let s = spec(d);
            assert!(goes_direct(&s, "corp.example"), "{d} covers itself");
            assert!(goes_direct(&s, "a.corp.example"), "{d} covers a subdomain");
            assert!(
                goes_direct(&s, "b.a.CORP.example."),
                "{d} covers a deep subdomain"
            );
            assert!(
                !goes_direct(&s, "evilcorp.example"),
                "{d} matches on a label boundary only"
            );
            assert!(!goes_direct(&s, "corp.example.net"));
        }
    }

    #[test]
    fn an_upstream_proxy_keeps_its_credentials_and_gets_its_schemes_port() {
        assert_eq!(
            upstream_parts("http://proxy"),
            ("proxy:80".into(), None),
            "a socket address needs a port"
        );
        assert_eq!(upstream_parts("https://proxy/"), ("proxy:443".into(), None));
        assert_eq!(upstream_parts("proxy:3128"), ("proxy:3128".into(), None));
        assert_eq!(upstream_parts("http://[::1]"), ("[::1]:80".into(), None));
        assert_eq!(
            upstream_parts("http://[::1]:3128"),
            ("[::1]:3128".into(), None)
        );
        assert_eq!(
            upstream_parts("http://u:p@proxy:3128"),
            ("proxy:3128".into(), Some("dTpw".into()))
        );
        assert_eq!(
            upstream_parts("http://us%40er:p%3Ass@proxy"),
            ("proxy:80".into(), Some(base64(b"us@er:p:ss")))
        );
        assert_eq!(
            base64(b"Aladdin:open sesame"),
            "QWxhZGRpbjpvcGVuIHNlc2FtZQ=="
        );
        assert_eq!(base64(b"ab"), "YWI=");
    }

    #[test]
    fn the_connect_to_an_authenticated_upstream_carries_its_credentials() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let head = read_head(&mut s).unwrap();
            let text = String::from_utf8_lossy(&head.raw).to_string();
            let ok = text
                .lines()
                .any(|l| l.eq_ignore_ascii_case("Proxy-Authorization: Basic dTpw"));
            let reply: &[u8] = if ok {
                b"HTTP/1.1 200 Connection established\r\n\r\n"
            } else {
                b"HTTP/1.1 407 Proxy Authentication Required\r\n\r\n"
            };
            s.write_all(reply).unwrap();
            text
        });
        let spec = Spec {
            shell: String::new(),
            dir: PathBuf::new(),
            tmp: PathBuf::new(),
            writable: vec![],
            deny_read: vec![],
            allow_hosts: vec!["crates.io".into()],
            sock: PathBuf::new(),
            upstream: Some(format!("http://u:p@127.0.0.1:{port}")),
            direct: vec![],
        };
        let r = dial(&spec, "crates.io", 443);
        let sent = server.join().unwrap();
        assert!(
            sent.starts_with("CONNECT crates.io:443 HTTP/1.1\r\n"),
            "{sent}"
        );
        assert!(r.is_ok(), "upstream answered: {:?}\nsent: {sent}", r.err());
    }

    #[test]
    fn a_socks5_upstream_is_spoken_to_as_socks5_with_its_credentials() {
        use std::io::{Read, Write};
        assert_eq!(upstream_kind("socks5h://proxy"), Some(UpstreamKind::Socks5));
        assert_eq!(upstream_kind("SOCKS5://proxy"), Some(UpstreamKind::Socks5));
        assert_eq!(upstream_kind("http://proxy"), Some(UpstreamKind::Http));
        assert_eq!(upstream_kind("socks4://proxy"), None);
        assert_eq!(upstream_split("socks5h://proxy").0, "proxy:1080");
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let mut greet = [0u8; 4];
            s.read_exact(&mut greet).unwrap();
            assert_eq!(greet, [5, 2, 0, 2], "offers no-auth and user/pass");
            s.write_all(&[5, 2]).unwrap();
            let mut auth = [0u8; 7];
            s.read_exact(&mut auth).unwrap();
            assert_eq!(&auth, b"\x01\x01u\x03p@s");
            s.write_all(&[1, 0]).unwrap();
            let mut req = [0u8; 4 + 1 + 9 + 2];
            s.read_exact(&mut req).unwrap();
            s.write_all(&[5, 0, 0, 1, 0, 0, 0, 0, 0, 0]).unwrap();
            req.to_vec()
        });
        let spec = Spec {
            shell: String::new(),
            dir: PathBuf::new(),
            tmp: PathBuf::new(),
            writable: vec![],
            deny_read: vec![],
            allow_hosts: vec!["crates.io".into()],
            sock: PathBuf::new(),
            upstream: Some(format!("socks5h://u:p%40s@127.0.0.1:{port}")),
            direct: vec![],
        };
        let r = dial(&spec, "crates.io", 443);
        let req = server.join().unwrap();
        assert!(r.is_ok(), "{:?}", r.err());
        assert_eq!(req, b"\x05\x01\x00\x03\x09crates.io\x01\xbb");
    }

    #[test]
    fn an_ipv6_literal_reaches_the_upstream_in_brackets() {
        use std::io::Write;
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut s, _) = listener.accept().unwrap();
            let head = read_head(&mut s).unwrap();
            s.write_all(b"HTTP/1.1 200 Connection established\r\n\r\n")
                .unwrap();
            String::from_utf8_lossy(&head.raw).to_string()
        });
        let spec = Spec {
            shell: String::new(),
            dir: PathBuf::new(),
            tmp: PathBuf::new(),
            writable: vec![],
            deny_read: vec![],
            allow_hosts: vec!["2001:db8::1".into()],
            sock: PathBuf::new(),
            upstream: Some(format!("http://127.0.0.1:{port}")),
            direct: vec![],
        };
        let (host, p) = host_port("CONNECT", "[2001:db8::1]:443").unwrap();
        let r = dial(&spec, &host, p);
        let sent = server.join().unwrap();
        assert!(
            sent.starts_with("CONNECT [2001:db8::1]:443 HTTP/1.1\r\nHost: [2001:db8::1]:443\r\n"),
            "{sent}"
        );
        assert!(r.is_ok(), "{:?}", r.err());
    }
}
