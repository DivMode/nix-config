//! How far each item of the checklist is, by the names it has in
//! ../setup-window/page.html (LEFT and PLACED).
//!
//! A tick is a promise, so each check looks for something that exists only once the
//! step is done. All of these signs were seen on macOS 27.3.1 on 2026-12-28, and few
//! are documented. A check that finds neither answer says so, and the page then
//! shows the item as a plain reminder.

use objc2::rc::autoreleasepool;
use objc2_app_kit::{NSRunningApplication, NSWorkspace};
use objc2_foundation::{NSBundle, NSString, NSURL};
use serde_json::Value;
use std::collections::HashMap;
use std::ffi::{c_char, c_int, CStr};
use std::fs;
use std::io::{BufRead, BufReader, ErrorKind, Read};
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Output, Stdio};
use std::sync::{mpsc, Arc, Mutex};
use std::time::{Duration, Instant};

/// What the page is told. `None`: the Mac gave no answer this time.
type Word = Option<&'static str>;
type Check = Box<dyn Fn() -> Word + Send>;

/// No command here needs a second. One that hangs is ended.
const LIMIT: Duration = Duration::from_secs(10);
/// This many tries without an answer, one after the other, are "unknown".
const TRIES: u32 = 5;
/// So is a check without news for this long: its longest pause and two commands that
/// reach their limit take less.
const SILENT: Duration = Duration::from_secs(45);

const FLUIDVOICE: &str = "com.FluidApp.app";

/// Each check has a thread of its own, so one that hangs holds up no other, and ends
/// with its tick.
pub fn start(tell: impl Fn(&'static str, &'static str) + Clone + Send + 'static) {
    let microphone = Arc::new(Mutex::new(Microphone::default()));
    let heard = microphone.clone();
    std::thread::spawn(move || listen(&heard));

    let checks: [(&str, Check); 15] = [
        ("shottr", Box::new(|| recording("cc.ffitch.shottr"))),
        ("microphone", Box::new(move || microphone_word(&microphone))),
        ("raycast", Box::new(raycast)),
        ("onepassword", Box::new(onepassword)),
        ("t3", Box::new(t3)),
        ("claude", Box::new(claude)),
        ("account", Box::new(account)),
        ("chrome", Box::new(chrome)),
        ("chatgpt", Box::new(chatgpt)),
        ("computer", Box::new(computer)),
        // What modules/home/passwords.nix sets.
        (
            "autofill",
            Box::new(|| switch("com.apple.Safari", "AutoFillPasswords", "1")),
        ),
        (
            "passwords",
            Box::new(|| switch("com.apple.Safari", "AutoFillFromiCloudKeychain", "0")),
        ),
        ("provider", Box::new(provider)),
        ("cleanup", Box::new(cleanup)),
        ("codes", Box::new(codes)),
    ];
    for (id, check) in checks {
        let tell = tell.clone();
        let (send, words) = mpsc::channel();
        std::thread::spawn(move || repeat(&check, &send));
        std::thread::spawn(move || follow(&words, |word| tell(id, word)));
    }
}

/// Asks until nobody listens any more.
fn repeat(check: &dyn Fn() -> Word, send: &mpsc::Sender<Word>) {
    let started = Instant::now();
    while send.send(autoreleasepool(|_| check())).is_ok() {
        // Somebody who leaves the list open for the day is not waiting for it.
        let busy = started.elapsed() < Duration::from_secs(30 * 60);
        std::thread::sleep(Duration::from_secs(if busy { 2 } else { 15 }));
    }
}

/// Tells what is new. A check that hangs or breaks, also after an answer, is one that
/// says nothing.
fn follow(words: &mpsc::Receiver<Word>, tell: impl Fn(&'static str)) {
    let (mut said, mut misses) = ("", 0);
    while said != "done" {
        let word = words.recv_timeout(SILENT);
        let broken = word == Err(mpsc::RecvTimeoutError::Disconnected);
        misses = match word {
            Ok(Some(_)) => 0,
            Ok(None) => misses + 1,
            Err(_) => TRIES,
        };
        let word = word.ok().flatten();
        let word = word.or((misses >= TRIES).then_some("unknown"));
        if let Some(word) = word.filter(|word| *word != said) {
            said = word;
            tell(word);
        }
        if broken {
            return;
        }
    }
}

/// macOS's own list of permissions. Reading it takes Full Disk Access, which the
/// program that starts this one has (modules/darwin/agent-launcher.nix).
fn recording(client: &str) -> Word {
    let allowed = sqlite(
        Path::new("/Library/Application Support/com.apple.TCC/TCC.db"),
        &format!(
            "select auth_value from access where service = 'kTCCServiceScreenCapture' \
             and client = '{client}'"
        ),
    )?;
    Some(if allowed == "2" { "done" } else { "todo" })
}

/// ChatGPT may see the screen, and its settings "Any App" and "Locked use" are on. It
/// turns on the first by itself, and modules/darwin/computer-use.nix the second. ChatGPT
/// asks this installer too how that one stands.
fn computer() -> Word {
    let seeing = recording("com.openai.sky.CUAService")?;
    if seeing != "done" {
        return Some(seeing);
    }
    let codex = home()?.join(".codex");
    let settings = codex.join("config.toml");
    if !there(&settings)? || !plugin_on(&fs::read_to_string(settings).ok()?, "computer-use") {
        return Some("settings");
    }
    let installer = codex.join(
        "computer-use/Codex Computer Use.app/Contents/SharedSupport/Codex Computer Use Installer.app/Contents/Resources",
    );
    let tool = installer.join("CodexComputerUseAuthorizationPluginInstallerTool");
    let said = output(Command::new(tool).arg("status").arg(&installer))?;
    match said.stdout.trim_ascii() {
        b"OK: installed" => Some("done"),
        b"OK: not-installed" => Some("settings"),
        _ => None,
    }
}

/// Codex's configuration has a table for each plug-in of ChatGPT.
fn plugin_on(settings: &str, name: &str) -> bool {
    let table = format!("plugins.\"{name}@openai-bundled\"]");
    settings
        .split("\n[")
        .filter_map(|rest| rest.strip_prefix(&table))
        .flat_map(str::lines)
        .any(|line| line.replace(' ', "").split('#').next() == Some("enabled=true"))
}

/// The list with the microphone is closed even to root. But macOS logs each answer it
/// gives an app, also each time the app starts and asks how things stand.
#[derive(Default)]
struct Microphone {
    /// The open questions by their number.
    asked: HashMap<String, Question>,
    /// 0 is no, 1 not decided and 2 yes.
    answer: Option<u8>,
    /// When the log last said something. ALIVE is in it all the time.
    heard: Option<Instant>,
}

#[derive(Default)]
struct Question {
    microphone: bool,
    fluidvoice: bool,
    /// macOS asks the person, and does not only look up what they said before.
    shown: bool,
}

/// What this program writes to the log itself. If not even that comes back, the log is
/// no longer heard.
const ALIVE: &CStr = c"setup-checklist listens";

extern "C" {
    fn syslog(priority: c_int, format: *const c_char, ...);
}

impl Microphone {
    fn read(&mut self, line: &str) {
        self.heard = Some(Instant::now());
        let field = |name: &str| {
            let (_, rest) = line.split_once(name)?;
            Some(rest.split(',').next()?.trim())
        };
        let Some(number) = field("msgID=") else {
            return;
        };
        if line.contains("AUTHREQ_CTX:") {
            let question = Question {
                microphone: field(" service=") == Some("kTCCServiceMicrophone"),
                shown: field(" preflight=") == Some("no"),
                ..Question::default()
            };
            self.asked.insert(number.into(), question);
        } else if line.contains("AUTHREQ_SUBJECT:") {
            if let Some(question) = self.asked.get_mut(number) {
                question.fluidvoice = field(" subject=") == Some(FLUIDVOICE);
            }
        } else if line.contains("AUTHREQ_RESULT:") {
            let question = self.asked.remove(number);
            if question.is_some_and(|question| question.microphone && question.fluidvoice) {
                self.answer = field(" authValue=").and_then(|value| value.parse().ok());
            }
        }
    }

    fn asking(&self) -> bool {
        let mut questions = self.asked.values();
        questions.any(|question| question.microphone && question.fluidvoice && question.shown)
    }
}

/// Hears each answer as macOS gives it, and first what it said before the list opened.
fn listen(microphone: &Mutex<Microphone>) {
    let answers = format!(
        "eventMessage == '{}' OR process == 'tccd' AND (eventMessage BEGINSWITH 'AUTHREQ_CTX' \
        OR eventMessage BEGINSWITH 'AUTHREQ_SUBJECT' OR eventMessage BEGINSWITH 'AUTHREQ_RESULT')",
        ALIVE.to_string_lossy()
    );
    let log = |arguments: &[&str]| {
        let mut command = Command::new("/usr/bin/log");
        command
            .args(arguments)
            .args(["--style", "compact", "--predicate", &answers]);
        command
    };
    std::thread::scope(|scope| {
        scope.spawn(|| {
            let Some(before) = output(&mut log(&["show", "--last", "2h"])) else {
                return;
            };
            let mut earlier = Microphone::default();
            String::from_utf8_lossy(&before.stdout)
                .lines()
                .for_each(|line| earlier.read(line));
            if let Ok(mut now) = microphone.lock() {
                now.answer = now.answer.or(earlier.answer);
            }
        });
        let done = || microphone.lock().map_or(true, |now| now.answer == Some(2));
        while !done() {
            let stream = log(&["stream"])
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .spawn();
            if let Ok(mut child) = stream {
                let lines = child.stdout.take().map(BufReader::new);
                STREAM.lock().map(|mut stream| *stream = Some(child)).ok();
                for line in lines
                    .into_iter()
                    .flat_map(BufRead::lines)
                    .map_while(Result::ok)
                {
                    if let Ok(mut now) = microphone.lock() {
                        now.read(&line);
                    }
                    if done() {
                        break;
                    }
                }
                stop();
                let ended = STREAM.lock().ok().and_then(|mut stream| stream.take());
                if let Some(mut child) = ended {
                    let _ = child.wait();
                }
                // Until it runs again an answer can get lost, so the last one may be old.
                if !done() {
                    microphone
                        .lock()
                        .map(|mut now| *now = Microphone::default())
                        .ok();
                }
            }
            std::thread::sleep(Duration::from_secs(2));
        }
    });
}

static STREAM: Mutex<Option<Child>> = Mutex::new(None);

/// The one command that never ends by itself. This does not wait for its end, because
/// the window calls it when it closes.
pub fn stop() {
    if let Some(child) = STREAM
        .lock()
        .ok()
        .as_mut()
        .and_then(|stream| stream.as_mut())
    {
        let _ = child.kill();
    }
}

fn microphone_word(microphone: &Mutex<Microphone>) -> Word {
    // SAFETY: a C string without a format in it. 5 is a notice.
    unsafe { syslog(5, ALIVE.as_ptr()) };
    let microphone = microphone.lock().ok()?;
    match microphone.answer {
        Some(2) => Some("done"),
        _ if microphone.heard?.elapsed() > SILENT => None,
        _ if microphone.asking() => Some("asking"),
        Some(0) => Some("refused"),
        Some(_) => Some("todo"),
        // It asks as soon as it starts. If it runs and nothing was heard, macOS has
        // stopped logging this.
        None if running(FLUIDVOICE) => None,
        None => Some("todo"),
    }
}

/// Raycast's log says when it has imported a backup. That `pending-restore` is gone
/// says nothing: Raycast deletes it when it opens the page, before anybody clicks.
fn raycast() -> Word {
    let home = home()?;
    // Without a backup (restoreRaycast in modules/home/new-mac.nix) no page opens.
    let backups = home.join("Library/Application Support/.com.raycast.macos.backups/rayconfig");
    if !backups.join("backup.key").exists() {
        return None;
    }
    let mut word = Some("todo");
    for file in list(&home.join("Library/Logs/com.raycast.macos"))? {
        let name = file.file_name()?.to_string_lossy();
        if name.starts_with("raycast-x-") {
            match imported(&String::from_utf8_lossy(&fs::read(&file).ok()?)) {
                Some(true) => return Some("done"),
                Some(false) => {}
                None => word = None,
            }
        }
    }
    word
}

/// Its summary has a count for each kind of setting, and an error in the place of one
/// that failed. `None` is a summary that looks different.
fn imported(log: &str) -> Option<bool> {
    let mut found = Some(false);
    for rest in log.split("[exporter] Imported settings data {").skip(1) {
        let (summary, _) = rest.split_once("\n}")?;
        let mut words = summary.split(|c: char| c.is_whitespace() || "{},".contains(c));
        let counted =
            |word: &str| word.is_empty() || word.ends_with(':') || word.parse::<u64>().is_ok();
        if summary.contains(" settings: ") && words.all(counted) {
            return Some(true);
        } else if !summary.contains("error:") {
            found = None;
        }
    }
    found
}

/// How many accounts 1Password has, and nothing from inside them.
fn onepassword() -> Word {
    let accounts = home()?.join(
        "Library/Group Containers/2BUA8C4S2C.com.1password/Library/Application Support/1Password/Data/1password.sqlite",
    );
    if !there(&accounts)? {
        return Some("todo");
    }
    let count: u32 = sqlite(&accounts, "select count(*) from accounts")?
        .parse()
        .ok()?;
    Some(if count > 0 { "done" } else { "todo" })
}

/// T3 keeps the Macs it is connected to in its catalog, and the account in the other
/// files. An account from before a reset comes back with the ID as its last file
/// (restoreT3 in modules/home/new-mac.nix). Whether T3 is still signed in to that one
/// only shows in its window.
fn t3() -> Word {
    let data = home()?.join(".t3/userdata");
    let connected = there(&data.join("connection-catalog.json"))? && reached_studio()?;
    let changed = |name: &str| fs::metadata(data.join(name)).and_then(|file| file.modified());
    let linked = match changed("secrets/cloud-linked-user-id.bin") {
        Ok(_) if there(&data.join("secrets/cloud-link-revoked.bin"))? => false,
        Ok(linked) if linked > changed("environment-id").ok()? => true,
        Ok(_) => return None,
        Err(error) if error.kind() == ErrorKind::NotFound => false,
        Err(_) => return None,
    };
    Some(match (connected, linked) {
        (true, true) => "done",
        (true, false) => "account",
        (false, true) => "confirm",
        (false, false) => "todo",
    })
}

/// The catalog is encrypted, and another Mac could be the one in it. But T3's window
/// notes, up to a minute later, which servers it has talked to.
fn reached_studio() -> Option<bool> {
    // From the link that T3 asks about (firstLink in modules/home/new-mac.nix).
    let studio = fs::read_to_string(home()?.join(".local/state/nix-config/t3-studio")).ok()?;
    let window = home()?.join("Library/Application Support/t3code-v2/Network Persistent State");
    let state: Value = serde_json::from_slice(&fs::read(window).ok()?).ok()?;
    let mut servers = state["net"]["http_server_properties"]["servers"]
        .as_array()?
        .iter();
    Some(servers.any(|server| server["server"] == studio.trim()))
}

/// The program itself: the `claude` in PATH installs Claude when it is missing.
fn claude() -> Word {
    let program = home()?.join(".local/bin/claude");
    if !there(&program)? {
        return Some("todo");
    }
    let said = output(Command::new(program).args(["auth", "status", "--json"]))?;
    let status: Value = serde_json::from_slice(&said.stdout).ok()?;
    Some(if status["loggedIn"].as_bool()? {
        "done"
    } else {
        "todo"
    })
}

fn account() -> Word {
    let on = |domain, key| Some(setting(domain, key)?.as_deref() == Some("1"));
    if !on(
        "com.apple.appleaccount.informationcache",
        "AAIsAccountSignedIn",
    )? {
        return Some("todo");
    }
    let find_my = on("/Library/Preferences/com.apple.FindMyMac", "FMMEnabled")?;
    Some(if find_my { "done" } else { "findmy" })
}

fn chrome() -> Word {
    let state = home()?.join("Library/Application Support/Google/Chrome/Local State");
    if !there(&state)? {
        return Some("todo");
    }
    let state: Value = serde_json::from_slice(&fs::read(state).ok()?).ok()?;
    let signed_in = state["profile"]["info_cache"]
        .as_object()?
        .values()
        .any(|profile| profile["gaia_id"].as_str().is_some_and(|id| !id.is_empty()));
    Some(if signed_in { "done" } else { "todo" })
}

/// ChatGPT and its Codex share one login.
fn chatgpt() -> Word {
    let codex = "/Applications/ChatGPT.app/Contents/Resources/codex-cli/bin/codex";
    let said = output(Command::new(codex).args(["login", "status"]))?;
    let text = [said.stdout, said.stderr].concat();
    let text = String::from_utf8_lossy(&text);
    // It is also logged in with only an API key, and then ChatGPT is not.
    if text.contains("Logged in using ChatGPT") {
        Some("done")
    } else {
        text.contains("Not logged in").then_some("todo")
    }
}

/// One that is missing did not take either.
fn switch(domain: &str, key: &str, wanted: &str) -> Word {
    Some(if setting(domain, key)?.as_deref() == Some(wanted) {
        "done"
    } else {
        "off"
    })
}

fn cleanup() -> Word {
    let on = |domain| switch(domain, "DeleteVerificationCodes", "1");
    let (codes, messages) = (
        on("com.apple.onetimepasscodes")?,
        on("com.apple.MobileSMS")?,
    );
    Some(if codes == "done" { messages } else { codes })
}

fn provider() -> Word {
    let said = output(Command::new("/usr/bin/pluginkit").args([
        "-mA",
        "-i",
        "com.1password.1password.autofill-extension",
    ]))?;
    match said.stdout.first()? {
        b'+' => Some("done"),
        b'-' => Some("off"),
        _ => None,
    }
}

fn codes() -> Word {
    let link = NSURL::URLWithString(&NSString::from_str("otpauth://totp/a"))?;
    let app = NSWorkspace::sharedWorkspace().URLForApplicationToOpenURL(&link)?;
    let name = NSBundle::bundleWithURL(&app)?.bundleIdentifier()?;
    Some(if name.to_string() == "com.1password.1password" {
        "done"
    } else {
        "off"
    })
}

fn running(app: &str) -> bool {
    !NSRunningApplication::runningApplicationsWithBundleIdentifier(&NSString::from_str(app))
        .is_empty()
}

fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").map(PathBuf::from)
}

/// Whether a file is there. A refusal is no answer.
fn there(path: &Path) -> Option<bool> {
    path.try_exists().ok()
}

/// The files of a directory, none if it does not exist yet.
fn list(directory: &Path) -> Option<Vec<PathBuf>> {
    match fs::read_dir(directory) {
        Ok(files) => Some(files.flatten().map(|file| file.path()).collect()),
        Err(error) if error.kind() == ErrorKind::NotFound => Some(Vec::new()),
        Err(_) => None,
    }
}

/// The value of a preference, or `Some(None)` when it is not set.
fn setting(domain: &str, key: &str) -> Option<Option<String>> {
    let said = output(Command::new("/usr/bin/defaults").args(["read", domain, key]))?;
    if said.status.success() {
        return Some(Some(String::from_utf8_lossy(&said.stdout).trim().into()));
    }
    String::from_utf8_lossy(&said.stderr)
        .contains("does not exist")
        .then_some(None)
}

fn sqlite(file: &Path, question: &str) -> Option<String> {
    let said = output(
        Command::new("/usr/bin/sqlite3")
            .arg("-readonly")
            .arg(file)
            .arg(question),
    )?;
    said.status
        .success()
        .then(|| String::from_utf8_lossy(&said.stdout).trim().into())
}

/// What a command printed, unless it does not start or takes too long.
fn output(command: &mut Command) -> Option<Output> {
    command
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped());
    let started = Instant::now();
    let mut child = command.spawn().ok()?;
    let (stdout, stderr) = (drain(child.stdout.take()?), drain(child.stderr.take()?));
    let status = loop {
        match child.try_wait() {
            Ok(Some(status)) => break status,
            Ok(None) if started.elapsed() < LIMIT => std::thread::sleep(Duration::from_millis(20)),
            _ => {
                let _ = child.kill();
                std::thread::spawn(move || child.wait());
                return None;
            }
        }
    };
    // Something that it started may still hold them open.
    let (stdout, stderr) = (stdout.recv_timeout(LIMIT), stderr.recv_timeout(LIMIT));
    Some(Output {
        status,
        stdout: stdout.ok()?,
        stderr: stderr.ok()?,
    })
}

fn drain(mut pipe: impl Read + Send + 'static) -> mpsc::Receiver<Vec<u8>> {
    let (send, all) = mpsc::channel();
    std::thread::spawn(move || {
        let mut bytes = Vec::new();
        if pipe.read_to_end(&mut bytes).is_ok() {
            let _ = send.send(bytes);
        }
    });
    all
}

#[cfg(test)]
mod tests {
    use super::{follow, imported, plugin_on, Microphone};
    use std::sync::mpsc;

    /// Lines of macOS 27.3.1, as `log` prints them.
    fn answer(app: &str, service: &str, value: u8) -> [String; 3] {
        let line = |text: &str| {
            format!("2026-12-28 07:31:08.475 Df tccd[1405:6758d] [com.apple.TCC:access] {text}")
        };
        [
            line(&format!("AUTHREQ_CTX: msgID=61549.6, function=<private>, service={service}, preflight=yes, query=1, client_dict=(null), daemon_dict=<private>")),
            line(&format!("AUTHREQ_SUBJECT: msgID=61549.6, subject={app},")),
            line(&format!("AUTHREQ_RESULT: msgID=61549.6, authValue={value}, authReason=0, authVersion=1, desired_auth=0, error=(null),")),
        ]
    }

    #[test]
    fn only_an_answer_about_the_microphone_to_fluidvoice_counts() {
        let mut microphone = Microphone::default();
        let mut hear = |app, service, value| {
            answer(app, service, value)
                .iter()
                .for_each(|line| microphone.read(line));
            microphone.answer
        };
        assert_eq!(hear("com.google.Chrome", "kTCCServiceMicrophone", 2), None);
        assert_eq!(hear("com.FluidApp.app", "kTCCServiceListenEvent", 2), None);
        assert_eq!(
            hear("com.FluidApp.app", "kTCCServiceMicrophone", 1),
            Some(1)
        );
        assert_eq!(
            hear("com.google.Chrome", "kTCCServiceMicrophone", 2),
            Some(1)
        );
        assert_eq!(
            hear("com.FluidApp.app", "kTCCServiceMicrophone", 2),
            Some(2)
        );
    }

    #[test]
    fn a_check_that_breaks_after_an_answer_is_no_longer_waited_for() {
        let (send, words) = mpsc::channel();
        send.send(Some("todo")).unwrap();
        drop(send);
        let (tell, told) = mpsc::channel();
        follow(&words, |word| tell.send(word).unwrap());
        assert_eq!(told.try_iter().collect::<Vec<_>>(), ["todo", "unknown"]);
    }

    #[test]
    fn a_plugin_is_on_only_in_its_own_table() {
        let settings = |ours: &str, other: &str| {
            format!("model = \"x\"\n\n[plugins.\"computer-use@openai-bundled\"]\nenabled = {ours}\n\n[plugins.\"unified-computer-use@openai-bundled\"]\nenabled = {other}\n")
        };
        assert!(plugin_on(&settings("true # on", "false"), "computer-use"));
        assert!(!plugin_on(&settings("false", "true"), "computer-use"));
        assert!(!plugin_on("", "computer-use"));
    }

    #[test]
    fn a_restore_with_a_failed_part_is_not_done() {
        let log = |settings: &str| {
            format!("[info 07:31:27.899] macos-node [exporter] Imported settings data {{\n  summary: {{\n    notes: 1,\n    settings: {settings},\n  }}\n}}\n[error 07:31:28.100] error: later\n")
        };
        assert_eq!(imported(&log("73")), Some(true));
        assert_eq!(
            imported(&log("{\n      error: \"broken\"\n    }")),
            Some(false)
        );
        assert_eq!(imported(&log("'failed'")), None);
        assert_eq!(
            imported("[info 07:31:27.899] macos-node [exporter] Imported settings data {\n}\n"),
            None
        );
        assert_eq!(
            imported("[info 07:31:20.000] macos-node [exporter] Exported settings data {\n}\n"),
            Some(false)
        );
    }
}
