//! Asking for a star on GitHub, the way T3 Code asks: once, after real use,
//! never again once answered, and never of someone who already starred.
//!
//! Real use is the 10th container start Kiri saw, or the 3rd day Kiri was
//! used on, whichever comes first. The counts and the answer live in the
//! window's settings file (`ui.json`, beside the other one-time notices):
//! `starStarts`, `starDays` (the first days, as days since 1970, UTC) and
//! `starAsked`, which ends it for good: Dismiss, the close button, Escape, a
//! star, a star found already there, or `kiri ui --star-prompt off`. A file
//! that cannot be read or written never asks, since its answer could not be
//! kept.
//!
//! Starring is done here, not by the page: with the GitHub CLI (`gh`), when
//! it is installed and signed in. It is looked for in the places its
//! installers put it, since an app opened from Finder or a start menu has a
//! short PATH. `gh api -i /user/starred/libracoder/kiri` answers 204 when
//! the account starred Kiri and 404 when it did not; anything else (no gh,
//! not signed in, offline) is unknown, and the page then opens GitHub in the
//! browser instead. gh runs with a time limit, no console window on
//! Windows, and its output is read only for the status line: nothing it
//! prints is logged.
//!
//! Shared with kiri-win (`#[path]`), so it uses std and serde_json only.

use std::io::{self, Read};
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, MutexGuard, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{json, Value};

/// GitHub's API path for "this account starred Kiri" (the page opens
/// https://github.com/libracoder/kiri when gh can't star).
const API_PATH: &str = "/user/starred/libracoder/kiri";
/// Container starts before asking.
pub const STARTS: u64 = 10;
/// Days Kiri was used on before asking.
pub const DAYS: usize = 3;
/// How long gh may take for one call.
const LIMIT: Duration = Duration::from_secs(15);

/// The settings' names.
pub const ASKED: &str = "starAsked";
const STARTS_KEY: &str = "starStarts";
const DAYS_KEY: &str = "starDays";

/// What counts as use.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Use {
    /// A container started.
    Start,
    /// Kiri was opened or brought to the front.
    Day,
}

/// Whether the GitHub account starred Kiri.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Starred {
    Yes,
    No,
    Unknown,
}

/// Which system's places to look for gh in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Os {
    Mac,
    Linux,
    Windows,
}

impl Os {
    pub const HERE: Os = if cfg!(windows) {
        Os::Windows
    } else if cfg!(target_os = "macos") {
        Os::Mac
    } else {
        Os::Linux
    };
}

/// Today, as days since 1970 (UTC).
pub fn today() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() / 86_400)
}

fn starts(p: &Value) -> u64 {
    p[STARTS_KEY].as_u64().unwrap_or(0)
}

fn days(p: &Value) -> Vec<u64> {
    p[DAYS_KEY].as_array().map(|a| a.iter().filter_map(Value::as_u64).collect()).unwrap_or_default()
}

/// Answered already: never ask again.
pub fn asked(p: &Value) -> bool {
    p[ASKED] == true
}

/// Whether it is time to ask.
pub fn due(p: &Value) -> bool {
    !asked(p) && (starts(p) >= STARTS || days(p).len() >= DAYS)
}

/// Counts `what` on `today` in the settings `p`. Returns whether anything
/// changed (so the file needs writing): nothing is counted once it is
/// answered, or once it is due.
pub fn record(p: &mut Value, what: Use, today: u64) -> bool {
    if !p.is_object() {
        *p = json!({});
    }
    if asked(p) || due(p) {
        return false;
    }
    let mut changed = false;
    if what == Use::Start {
        p[STARTS_KEY] = (starts(p) + 1).into();
        changed = true;
    }
    let mut d = days(p);
    if !d.contains(&today) {
        d.push(today);
        d.sort_unstable();
        d.dedup();
        d.truncate(DAYS);
        p[DAYS_KEY] = d.into();
        changed = true;
    }
    changed
}

/// Held while the settings file is read and written again, here and by the
/// window's own settings writes, so that neither loses the other's change.
static SETTINGS: Mutex<()> = Mutex::new(());

pub fn settings_lock() -> MutexGuard<'static, ()> {
    SETTINGS.lock().unwrap_or_else(PoisonError::into_inner)
}

/// The settings file as it is: an empty object when there is none yet. A
/// file that is there but cannot be read, or is not a JSON object, is an
/// error, so nothing overwrites it and nothing asks.
fn read(path: &Path) -> io::Result<Value> {
    match std::fs::read(path) {
        Ok(b) => match serde_json::from_slice::<Value>(&b) {
            Ok(v) if v.is_object() => Ok(v),
            _ => Err(io::Error::new(io::ErrorKind::InvalidData, "the settings file is not a JSON object")),
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(json!({})),
        Err(e) => Err(e),
    }
}

/// Written whole, through a file beside it, as the window writes it.
fn write(path: &Path, p: &Value) -> io::Result<()> {
    if let Some(dir) = path.parent() {
        std::fs::create_dir_all(dir)?;
    }
    let tmp = path.with_extension("json.tmp");
    std::fs::write(&tmp, p.to_string())?;
    std::fs::rename(&tmp, path)
}

/// Counts `what` in the settings file at `path`. `Ok(true)`: time to ask.
/// When the count can't be saved, it is an error and nothing asks.
pub fn record_in(path: &Path, what: Use, today: u64) -> io::Result<bool> {
    let _held = settings_lock();
    let mut p = read(path)?;
    if record(&mut p, what, today) {
        write(path, &p)?;
    }
    Ok(due(&p))
}

/// Never ask again (`true`), or ask again when it is due (`false`, for
/// `kiri ui --star-prompt on`).
pub fn set_asked(path: &Path, done: bool) -> io::Result<()> {
    let _held = settings_lock();
    let mut p = read(path)?;
    if done {
        p[ASKED] = true.into();
    } else if let Some(o) = p.as_object_mut() {
        o.remove(ASKED);
    }
    write(path, &p)
}

/// The test hook, `KIRI_STAR_PROMPT`: set, the window asks now, whatever
/// the counts say. `browser` shows the ask without gh (the button opens
/// GitHub); `dry` checks with gh but never stars (the star is reported done).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Hook {
    Now,
    Browser,
    Dry,
}

pub fn hook() -> Option<Hook> {
    hook_from(std::env::var("KIRI_STAR_PROMPT").ok().as_deref())
}

fn hook_from(v: Option<&str>) -> Option<Hook> {
    match v?.trim() {
        "" | "0" => None,
        "browser" => Some(Hook::Browser),
        "dry" => Some(Hook::Dry),
        _ => Some(Hook::Now),
    }
}

/// gh is asked at most once per run.
static CHECKED: AtomicBool = AtomicBool::new(false);

/// Claims this run's one check. False when it was made already.
pub fn claim_check() -> bool {
    !CHECKED.swap(true, Ordering::SeqCst)
}

/// What the page is told when it is time: ask, and whether the button can
/// star in the app (`gh`). None when the account starred Kiri already:
/// then it is remembered as answered (the settings at `path`) and nothing
/// asks.
pub fn ask_event(path: Option<&Path>, hook: Option<Hook>) -> Option<String> {
    let gh = if hook == Some(Hook::Browser) { None } else { find_gh() };
    let starred = gh.as_deref().map_or(Starred::Unknown, check);
    if starred == Starred::Yes && hook.is_none() {
        if let Some(path) = path {
            let _ = set_asked(path, true);
        }
        return None;
    }
    Some(json!({"type": "star", "ask": true, "gh": starred == Starred::No, "now": hook.is_some()}).to_string())
}

/// The page's Star on GitHub, with gh: the event saying whether it worked
/// (when it didn't, the page opens GitHub instead). It is answered either way.
pub fn star_event(path: Option<&Path>) -> String {
    let done = match hook() {
        Some(Hook::Dry) => {
            std::thread::sleep(Duration::from_millis(900));
            true
        }
        Some(Hook::Browser) => false,
        _ => find_gh().is_some_and(|gh| star(&gh)),
    };
    if let Some(path) = path {
        let _ = set_asked(path, true);
    }
    json!({"type": "star", "starred": done}).to_string()
}

/// Where gh may be, in the order looked: its installers' places, then each
/// absolute folder on PATH (a relative one would be the current folder's).
pub fn gh_candidates(os: Os, home: Option<&Path>, program_files: Option<&Path>, local_app_data: Option<&Path>, path_var: Option<&str>) -> Vec<PathBuf> {
    let mut out: Vec<PathBuf> = Vec::new();
    let exe = if os == Os::Windows { "gh.exe" } else { "gh" };
    match os {
        Os::Mac => {
            out.extend(["/opt/homebrew/bin/gh", "/usr/local/bin/gh", "/opt/local/bin/gh"].map(PathBuf::from));
            out.extend(home.map(|h| h.join(".local/bin/gh")));
        }
        Os::Linux => {
            out.extend(["/usr/bin/gh", "/usr/local/bin/gh"].map(PathBuf::from));
            out.extend(home.map(|h| h.join(".local/bin/gh")));
            out.extend(["/snap/bin/gh", "/home/linuxbrew/.linuxbrew/bin/gh"].map(PathBuf::from));
        }
        Os::Windows => {
            out.extend(program_files.map(|p| p.join("GitHub CLI").join(exe)));
            out.extend(local_app_data.map(|p| p.join("Programs").join("GitHub CLI").join(exe)));
        }
    }
    let sep = if os == Os::Windows { ';' } else { ':' };
    for dir in path_var.unwrap_or("").split(sep) {
        let dir = dir.trim().trim_matches('"');
        let absolute = if os == Os::Windows { is_windows_absolute(dir) } else { dir.starts_with('/') };
        if !absolute {
            continue;
        }
        let p = Path::new(dir).join(exe);
        if !out.contains(&p) {
            out.push(p);
        }
    }
    out
}

/// `C:\…` or `\\server\…`: a Windows path that doesn't depend on the current folder.
fn is_windows_absolute(dir: &str) -> bool {
    let b = dir.as_bytes();
    (b.len() >= 3 && b[0].is_ascii_alphabetic() && b[1] == b':' && (b[2] == b'\\' || b[2] == b'/')) || dir.starts_with("\\\\")
}

/// The first gh there is on this computer.
pub fn find_gh() -> Option<PathBuf> {
    let env = |k: &str| std::env::var_os(k).map(PathBuf::from);
    let home = if cfg!(windows) { env("USERPROFILE") } else { env("HOME") };
    let path = std::env::var("PATH").ok();
    gh_candidates(Os::HERE, home.as_deref(), env("ProgramFiles").as_deref(), env("LOCALAPPDATA").as_deref(), path.as_deref()).into_iter().find(|p| p.is_file())
}

/// The HTTP status gh got: the first line of `gh api -i` (`HTTP/2.0 404 Not
/// Found`), else the `(HTTP 404)` it ends an error with.
pub fn status_of(stdout: &str, stderr: &str) -> Option<u16> {
    let line = stdout.lines().next().unwrap_or("");
    if line.starts_with("HTTP/")
        && let Some(code) = line.split_whitespace().nth(1).and_then(|c| c.parse().ok())
    {
        return Some(code);
    }
    let at = stderr.rfind("(HTTP ")?;
    stderr[at + 6..].split(')').next()?.trim().parse().ok()
}

/// 204: starred. 404: not. Anything else: unknown.
pub fn starred_from(status: Option<u16>) -> Starred {
    match status {
        Some(204) => Starred::Yes,
        Some(404) => Starred::No,
        _ => Starred::Unknown,
    }
}

/// Whether the account gh is signed in to starred Kiri.
pub fn check(gh: &Path) -> Starred {
    starred_from(run(gh, &["api", "--hostname", "github.com", "-i", API_PATH]).map(|(out, err)| status_of(&out, &err)).unwrap_or(None))
}

/// Stars Kiri with gh. True when GitHub said it was done (204).
pub fn star(gh: &Path) -> bool {
    run(gh, &["api", "--hostname", "github.com", "-i", "-X", "PUT", API_PATH]).and_then(|(out, err)| status_of(&out, &err)) == Some(204)
}

/// Runs gh with `args`: its output and errors, or None when it couldn't
/// start or ran past the time limit (then it is ended). Never shown or logged.
fn run(gh: &Path, args: &[&str]) -> Option<(String, String)> {
    run_within(gh, args, LIMIT)
}

fn run_within(program: &Path, args: &[&str], limit: Duration) -> Option<(String, String)> {
    let mut cmd = Command::new(program);
    cmd.args(args)
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        // No update notice, no prompt, no colours, no pager.
        .env("GH_NO_UPDATE_NOTIFIER", "1")
        .env("GH_PROMPT_DISABLED", "1")
        .env("GH_SPINNER_DISABLED", "1")
        .env("NO_COLOR", "1")
        .env("GH_PAGER", "");
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        // CREATE_NO_WINDOW: gh is a console program, and the window is not one.
        cmd.creation_flags(0x0800_0000);
    }
    let mut child = cmd.spawn().ok()?;
    let reader = |pipe: Option<Box<dyn Read + Send>>| {
        std::thread::spawn(move || {
            let mut buf = Vec::new();
            if let Some(p) = pipe {
                let _ = p.take(1 << 20).read_to_end(&mut buf);
            }
            String::from_utf8_lossy(&buf).into_owned()
        })
    };
    let out = reader(child.stdout.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let err = reader(child.stderr.take().map(|p| Box::new(p) as Box<dyn Read + Send>));
    let deadline = Instant::now() + limit;
    loop {
        match child.try_wait() {
            Ok(Some(_)) => break,
            Ok(None) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(25)),
            _ => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
    Some((out.join().ok()?, err.join().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tmp(name: &str) -> PathBuf {
        let d = std::env::temp_dir().join(format!("kiri-star-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&d);
        std::fs::create_dir_all(&d).unwrap();
        d.join("ui.json")
    }

    #[test]
    fn the_tenth_start_asks() {
        let mut p = json!({});
        for i in 1..STARTS {
            assert!(record(&mut p, Use::Start, 100));
            assert!(!due(&p), "asked after {i} starts");
        }
        assert!(record(&mut p, Use::Start, 100));
        assert!(due(&p));
        assert_eq!(p["starStarts"], 10);
        // Due: nothing more is counted, so nothing more is written.
        assert!(!record(&mut p, Use::Start, 100));
        assert_eq!(p["starStarts"], 10);
    }

    #[test]
    fn the_third_distinct_day_asks() {
        let mut p = json!({});
        assert!(record(&mut p, Use::Day, 100));
        assert!(!record(&mut p, Use::Day, 100), "the same day again changes nothing");
        assert!(record(&mut p, Use::Start, 100), "a start is counted on a day already seen");
        assert!(record(&mut p, Use::Day, 101));
        assert!(!due(&p));
        assert!(record(&mut p, Use::Day, 105));
        assert!(due(&p));
        assert_eq!(p["starDays"], json!([100, 101, 105]));
        assert_eq!(p["starStarts"], 1);
    }

    #[test]
    fn answered_is_never_asked_or_counted_again() {
        let mut p = json!({"starAsked": true, "starStarts": 40, "starDays": [1, 2, 3]});
        assert!(!due(&p));
        assert!(!record(&mut p, Use::Start, 9));
        assert_eq!(p["starStarts"], 40);
        // A broken value is a fresh start, not an ask.
        let mut q = json!({"starStarts": "lots", "starDays": "x"});
        assert!(!due(&q));
        assert!(record(&mut q, Use::Start, 9));
        assert_eq!(q["starStarts"], 1);
    }

    #[test]
    fn the_counts_and_the_answer_are_kept_in_the_settings_file() {
        let path = tmp("keep");
        std::fs::write(&path, r#"{"theme":"light","font":"Inter"}"#).unwrap();
        for _ in 0..STARTS - 1 {
            assert!(!record_in(&path, Use::Start, 7).unwrap());
        }
        assert!(record_in(&path, Use::Start, 7).unwrap());
        let p: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!((p["theme"].as_str(), p["font"].as_str(), p["starStarts"].as_u64()), (Some("light"), Some("Inter"), Some(10)), "other settings kept");
        set_asked(&path, true).unwrap();
        assert!(!record_in(&path, Use::Start, 8).unwrap(), "never again once answered");
        assert!(!record_in(&path, Use::Day, 9).unwrap());
        let p: Value = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        assert_eq!(p["starAsked"], true);
        assert_eq!(p["theme"], "light");
        // `kiri ui --star-prompt on` takes the answer back: due again.
        set_asked(&path, false).unwrap();
        assert!(record_in(&path, Use::Day, 9).unwrap());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn a_file_that_cannot_be_kept_never_asks() {
        let path = tmp("broken");
        std::fs::write(&path, "not json").unwrap();
        assert!(record_in(&path, Use::Start, 1).is_err());
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "not json", "left as it was");
        // A settings "file" that is a folder can't be written either.
        let dir = path.with_file_name("dir.json");
        std::fs::create_dir_all(&dir).unwrap();
        assert!(record_in(&dir, Use::Start, 1).is_err());
        // A missing file is a first start.
        let fresh = path.with_file_name("fresh.json");
        assert!(!record_in(&fresh, Use::Day, 1).unwrap());
        assert!(fresh.is_file());
        let _ = std::fs::remove_dir_all(path.parent().unwrap());
    }

    #[test]
    fn gh_is_looked_for_where_each_system_puts_it() {
        let home = Path::new("/home/ann");
        let mac = gh_candidates(Os::Mac, Some(Path::new("/Users/ann")), None, None, Some("/usr/bin:/bin:/usr/sbin:/sbin"));
        assert_eq!(&mac[..4], &["/opt/homebrew/bin/gh", "/usr/local/bin/gh", "/opt/local/bin/gh", "/Users/ann/.local/bin/gh"].map(PathBuf::from));
        assert!(mac.contains(&PathBuf::from("/usr/bin/gh")), "the app's short PATH too");
        let linux = gh_candidates(Os::Linux, Some(home), None, None, Some("relative/bin::/opt/tools/bin:/usr/local/bin"));
        assert_eq!(
            linux,
            ["/usr/bin/gh", "/usr/local/bin/gh", "/home/ann/.local/bin/gh", "/snap/bin/gh", "/home/linuxbrew/.linuxbrew/bin/gh", "/opt/tools/bin/gh"].map(PathBuf::from),
            "PATH's relative and empty folders are skipped, and none twice"
        );
        let win = gh_candidates(
            Os::Windows,
            Some(Path::new(r"C:\Users\ann")),
            Some(Path::new(r"C:\Program Files")),
            Some(Path::new(r"C:\Users\ann\AppData\Local")),
            Some(r#"C:\Windows\system32;.;"D:\tools";bin;\\srv\share\bin"#),
        );
        let win: Vec<String> = win.iter().map(|p| p.to_string_lossy().replace('/', "\\")).collect();
        assert_eq!(win[0], r"C:\Program Files\GitHub CLI\gh.exe");
        assert_eq!(win[1], r"C:\Users\ann\AppData\Local\Programs\GitHub CLI\gh.exe");
        assert!(win.iter().any(|p| p == r"C:\Windows\system32\gh.exe"));
        assert!(win.iter().any(|p| p == r"D:\tools\gh.exe"), "quoted PATH folders: {win:?}");
        assert!(win.iter().any(|p| p == r"\\srv\share\bin\gh.exe"));
        assert_eq!(win.len(), 5, "`.` and `bin` are relative: {win:?}");
    }

    #[test]
    fn statuses_map_to_starred_not_or_unknown() {
        let s = |out: &str, err: &str| starred_from(status_of(out, err));
        assert_eq!(s("HTTP/2.0 204 No Content\r\nServer: GitHub.com\r\n\r\n", ""), Starred::Yes);
        assert_eq!(s("HTTP/2.0 404 Not Found\nAccess-Control-Allow-Origin: *\n\n{\"message\":\"Not Found\"}", "gh: Not Found (HTTP 404)"), Starred::No);
        assert_eq!(s("", "gh: Not Found (HTTP 404)\n"), Starred::No, "the error line alone");
        assert_eq!(s("HTTP/2.0 401 Unauthorized\n", "gh: Bad credentials (HTTP 401)"), Starred::Unknown);
        assert_eq!(s("", "To get started with GitHub CLI, please run:  gh auth login"), Starred::Unknown, "not signed in");
        assert_eq!(s("HTTP/1.1 403 Forbidden", ""), Starred::Unknown);
        assert_eq!(s("garbage", "nothing"), Starred::Unknown);
        assert_eq!(starred_from(None), Starred::Unknown, "gh missing or too slow");
    }

    #[test]
    fn the_hook_reads_its_modes() {
        assert_eq!(hook_from(None), None);
        assert_eq!(hook_from(Some("")), None);
        assert_eq!(hook_from(Some("0")), None);
        assert_eq!(hook_from(Some("1")), Some(Hook::Now));
        assert_eq!(hook_from(Some("browser")), Some(Hook::Browser));
        assert_eq!(hook_from(Some(" dry ")), Some(Hook::Dry));
    }

    /// A stand-in gh: answers the check, and records a star without
    /// reaching GitHub.
    #[cfg(unix)]
    fn fake_gh(dir: &Path, script: &str) -> PathBuf {
        use std::os::unix::fs::PermissionsExt;
        let gh = dir.join("gh");
        std::fs::write(&gh, format!("#!/bin/sh\n{script}\n")).unwrap();
        std::fs::set_permissions(&gh, std::fs::Permissions::from_mode(0o755)).unwrap();
        gh
    }

    #[cfg(unix)]
    #[test]
    fn checks_and_stars_through_gh() {
        let path = tmp("gh");
        let dir = path.parent().unwrap();
        let log = dir.join("calls");
        let gh = fake_gh(
            dir,
            &format!(
                "echo \"$GH_PROMPT_DISABLED $*\" >> '{}'\ncase \"$*\" in *PUT*) printf 'HTTP/2.0 204 No Content\\r\\n\\r\\n';; *) printf 'HTTP/2.0 404 Not Found\\r\\n\\r\\n'; echo 'gh: Not Found (HTTP 404)' >&2; exit 1;; esac",
                log.display()
            ),
        );
        assert_eq!(check(&gh), Starred::No);
        assert!(star(&gh));
        let calls = std::fs::read_to_string(&log).unwrap();
        assert_eq!(
            calls.lines().collect::<Vec<_>>(),
            ["1 api --hostname github.com -i /user/starred/libracoder/kiri", "1 api --hostname github.com -i -X PUT /user/starred/libracoder/kiri"]
        );
        let starred = fake_gh(dir, "printf 'HTTP/2.0 204 No Content\\r\\n\\r\\n'");
        assert_eq!(check(&starred), Starred::Yes);
        let failing = fake_gh(dir, "echo 'gh: Resource not accessible (HTTP 403)' >&2; exit 1");
        assert!(!star(&failing));
        assert_eq!(check(&failing), Starred::Unknown);
        assert_eq!(check(&dir.join("no-such-gh")), Starred::Unknown);
        let _ = std::fs::remove_dir_all(dir);
    }

    #[cfg(unix)]
    #[test]
    fn a_gh_that_hangs_is_ended() {
        let path = tmp("slow");
        let dir = path.parent().unwrap();
        let slow = fake_gh(dir, "exec sleep 30");
        let t = Instant::now();
        assert_eq!(run_within(&slow, &[], Duration::from_millis(300)), None);
        assert!(t.elapsed() < Duration::from_secs(5), "{:?}", t.elapsed());
        let _ = std::fs::remove_dir_all(dir);
    }

    /// On a real computer (`KIRI_STAR_LIVE=1 cargo test star::tests::live -- --ignored --nocapture`):
    /// finds gh as the app would and asks GitHub whether Kiri is starred. Never stars.
    #[test]
    #[ignore]
    fn live_check() {
        if std::env::var_os("KIRI_STAR_LIVE").is_none() {
            return;
        }
        match find_gh() {
            Some(gh) => println!("gh: {} -> {:?}", gh.display(), check(&gh)),
            None => println!("gh: not found -> the button opens GitHub in the browser"),
        }
    }
}
