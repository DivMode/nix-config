//! Lets an administrator's programs pass the macOS boxes that only ask for an
//! administrator's password. ../../authorization-rights.nix has the reasons
//! and the evidence. `--dry-run` prints the decision for every right.

use serde_json::{json, Map, Value};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::Write;
use std::process::{Command, ExitCode, Stdio};
use std::thread;

const APPLE_RIGHTS: &str = "/System/Library/Security/authorization.plist";
/// authd's own copy, with the rights that apps added. Only root can read it.
const DATABASE: &str = "/var/db/auth.db";
const SECURITY: &str = "/usr/bin/security";
const SQLITE: &str = "/usr/bin/sqlite3";
const PLUTIL: &str = "/usr/bin/plutil";

/// Groups every administrator belongs to: `dscl . -read /Groups/<group>
/// NestedGroups` lists `admin` directly or through `_lpadmin` (macOS 27.0.1).
const ADMIN_GROUPS: [&str; 5] = [
    "admin",
    "_appstore",
    "_developer",
    "_lpadmin",
    "_lpoperator",
];

/// Rights with one of these words in their name keep Apple's rule whatever it
/// says: login, unlock, FileVault, keychains, management profiles and
/// certificate trust. A word also covers a right a later macOS adds.
const LOCKED_WORDS: [&str; 10] = [
    "login",
    "unlock",
    "screensaver",
    "filevault",
    "csfde",
    "kek",
    "keychain",
    "platformsso",
    "configurationprofiles",
    "trust-settings",
];

fn locked(right: &str) -> bool {
    let right = right.to_lowercase();
    // `config.` rights guard the authorization database itself.
    right.starts_with("config.") || LOCKED_WORDS.iter().any(|word| right.contains(word))
}

/// authd refuses to change a name that is empty or ends in a dot.
fn changeable(right: &str) -> bool {
    !right.is_empty() && !right.ends_with('.') && !locked(right)
}

/// What a right does when an administrator's ordinary program asks for it.
#[derive(Debug, PartialEq)]
enum Outcome {
    Passes,
    Refused,
    AsksAdministrator,
    /// Asks for something else: the real password, the session's owner, or a
    /// mechanism of its own.
    AsksOther,
}

/// Every right, Apple's and those apps added, and every definition they reach
/// in the live database.
struct Database {
    rights: Vec<String>,
    definitions: BTreeMap<String, Value>,
}

impl Database {
    fn load() -> Result<Self, String> {
        let apple = fs::read(APPLE_RIGHTS).map_err(|error| format!("{APPLE_RIGHTS}: {error}"))?;
        let apple = to_json(&apple)?;
        let mut seen: BTreeSet<String> = apple["rights"]
            .as_object()
            .ok_or("Apple's list of rights has no rights in it")?
            .keys()
            .cloned()
            .collect();
        seen.extend(added_rights());
        let rights: Vec<String> = seen.iter().cloned().collect();
        let mut definitions = BTreeMap::new();
        let mut unread = rights.clone();
        while !unread.is_empty() {
            let found = read_all(&unread)?;
            unread = found
                .values()
                .flat_map(delegates)
                .filter(|name| seen.insert((*name).to_owned()))
                .map(str::to_owned)
                .collect();
            definitions.extend(found);
        }
        Ok(Self {
            rights,
            definitions,
        })
    }

    /// Follows authd's own evaluation (engine.m, `_evaluate_rule`).
    fn outcome(&self, definition: &Value) -> Outcome {
        let is = |key: &str| definition[key] == true;
        match definition["class"].as_str() {
            Some("allow") => Outcome::Passes,
            Some("deny") => Outcome::Refused,
            Some("user") => {
                let member = definition["group"]
                    .as_str()
                    .is_some_and(|group| ADMIN_GROUPS.contains(&group));
                let owner = is("session-owner");
                if !is("authenticate-user") {
                    if member || owner {
                        Outcome::Passes
                    } else {
                        Outcome::Refused
                    }
                } else if member
                    && !owner
                    && !is("extract-password")
                    && !is("password-only")
                    && !is("secure-token-only")
                {
                    Outcome::AsksAdministrator
                } else {
                    Outcome::AsksOther
                }
            }
            Some("rule") => {
                let rules = delegates(definition);
                // Without k-of-n, every rule must pass.
                let needed = definition["k-of-n"]
                    .as_u64()
                    .map_or(rules.len(), |k| k as usize);
                let mut passed = 0;
                for (index, name) in rules.iter().enumerate() {
                    let outcome = self
                        .definitions
                        .get(*name)
                        .map_or(Outcome::AsksOther, |rule| self.outcome(rule));
                    match outcome {
                        Outcome::Passes => passed += 1,
                        Outcome::Refused if rules.len() - index > needed - passed => {}
                        // More than the administrator's word is needed.
                        Outcome::AsksAdministrator if needed > 1 => return Outcome::AsksOther,
                        outcome => return outcome,
                    }
                    if passed == needed {
                        return Outcome::Passes;
                    }
                }
                Outcome::Refused
            }
            Some("evaluate-mechanisms") => match definition["mechanisms"][0].as_str() {
                Some("builtin:on-console") => Outcome::Passes,
                Some("builtin:entitled,privileged") => Outcome::Refused,
                _ => Outcome::AsksOther,
            },
            _ => Outcome::AsksOther,
        }
    }

    /// A locked right that reaches one this program would open or has opened, if
    /// any. An app can rewrite a login right: ChatGPT puts a right of its own,
    /// which asks its plug-in, in front of the screen unlock. If one ever names
    /// an opened right, whoever stands at the locked screen could pass without a
    /// password.
    fn exposed(&self) -> Option<(&str, &str)> {
        self.rights
            .iter()
            .filter(|right| locked(right))
            .find_map(|right| {
                let mut seen = BTreeSet::new();
                let mut unvisited = vec![right.as_str()];
                while let Some(name) = unvisited.pop() {
                    if !seen.insert(name) {
                        continue;
                    }
                    let Some(definition) = self.definitions.get(name) else {
                        continue;
                    };
                    if changeable(name)
                        && self.rights.iter().any(|right| right == name)
                        && matches!(
                            self.outcome(definition),
                            Outcome::AsksAdministrator | Outcome::Passes
                        )
                    {
                        return Some((right.as_str(), name));
                    }
                    unvisited.extend(delegates(definition));
                }
                None
            })
    }

    fn plan(&self) -> Result<BTreeMap<&str, Value>, String> {
        if let Some((locked, open)) = self.exposed() {
            return Err(format!(
                "{locked} depends on {open}, which an administrator passes without a password, now \
                 or after this change; no right was changed, and docs/operations/mdm.md says how \
                 to go back to Apple's"
            ));
        }
        Ok(self
            .rights
            .iter()
            .filter(|right| changeable(right))
            .filter_map(|right| {
                let definition = self.definitions.get(right)?;
                (self.outcome(definition) == Outcome::AsksAdministrator)
                    .then(|| (right.as_str(), opened(definition)))
            })
            .collect())
    }
}

/// Without these, the rights in Apple's list still open.
fn added_rights() -> Vec<String> {
    // 1 is authd's RT_RIGHT (rule.h). Shared rules cannot change.
    let query = "SELECT name FROM rules WHERE type = 1";
    match run(SQLITE, &["-readonly", DATABASE, query], b"") {
        Ok(names) => String::from_utf8_lossy(&names)
            .lines()
            .map(str::to_owned)
            .collect(),
        Err(error) => {
            eprintln!("warning: boxes that apps added stay, because {DATABASE} cannot be read: {error}");
            Vec::new()
        }
    }
}

fn delegates(definition: &Value) -> Vec<&str> {
    definition["rule"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(Value::as_str)
        .collect()
}

/// Apple's definition with `is-admin` in front. Everyone else still meets the
/// box: an account that is not an administrator, or no login session at all.
fn opened(definition: &Value) -> Value {
    let mut rules = vec!["is-admin"];
    if definition["class"] == "user" {
        if definition["allow-root"] == true {
            rules.push("is-root");
        }
        rules.push(if definition["group"] == "_developer" {
            "authenticate-developer"
        } else {
            "app-specific-admin"
        });
    } else {
        rules.extend(delegates(definition));
    }
    // Keeping Apple's version number means an update replaces this only when
    // Apple changed the right (authdb.c, `_import_rules`).
    let mut opened = Map::new();
    for key in [
        "version",
        "comment",
        "default-prompt",
        "default-button",
        "entitled",
        "require-apple-signed",
    ] {
        if let Some(value) = definition.get(key) {
            opened.insert(key.to_owned(), value.clone());
        }
    }
    opened.insert("class".to_owned(), json!("rule"));
    opened.insert("k-of-n".to_owned(), json!(1));
    opened.insert("rule".to_owned(), json!(rules));
    Value::Object(opened)
}

fn run(tool: &str, args: &[&str], input: &[u8]) -> Result<Vec<u8>, String> {
    let output = Command::new(tool)
        .args(args)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .and_then(|mut child| {
            // A tool that stops reading early says why itself.
            let _ = child.stdin.take().map(|mut stdin| stdin.write_all(input));
            child.wait_with_output()
        })
        .map_err(|error| format!("{tool}: {error}"))?;
    if output.status.success() {
        Ok(output.stdout)
    } else {
        Err(String::from_utf8_lossy(&output.stderr).trim().to_owned())
    }
}

fn to_json(plist: &[u8]) -> Result<Value, String> {
    let json = run(PLUTIL, &["-convert", "json", "-o", "-", "-"], plist)?;
    serde_json::from_slice(&json).map_err(|error| error.to_string())
}

/// `None` when authd has no right or rule of that name.
fn read(name: &str) -> Result<Option<Value>, String> {
    match run(SECURITY, &["authorizationdb", "read", name], b"") {
        Ok(plist) => to_json(&plist).map(Some),
        Err(error) if error.contains("(-60005)") => Ok(None),
        Err(error) => Err(format!("cannot read {name}: {error}")),
    }
}

/// Each read waits about 25 ms on authd, so ask for several at once.
fn read_all(names: &[String]) -> Result<BTreeMap<String, Value>, String> {
    let read_some = |names: &[String]| -> Result<Vec<(String, Value)>, String> {
        let mut found = Vec::new();
        for name in names {
            if let Some(definition) = read(name)? {
                found.push((name.clone(), definition));
            }
        }
        Ok(found)
    };
    thread::scope(|scope| {
        let readers: Vec<_> = names
            .chunks(names.len().div_ceil(8))
            .map(|names| scope.spawn(move || read_some(names)))
            .collect();
        let mut all = BTreeMap::new();
        for reader in readers {
            all.extend(reader.join().expect("a reader panicked")?);
        }
        Ok(all)
    })
}

fn write(right: &str, definition: &Value) -> Result<(), String> {
    let json = definition.to_string();
    let plist = run(
        PLUTIL,
        &["-convert", "xml1", "-o", "-", "-"],
        json.as_bytes(),
    )?;
    run(SECURITY, &["authorizationdb", "write", right], &plist).map(drop)
}

fn apply(changes: &BTreeMap<&str, Value>) -> Result<(), String> {
    // SAFETY: geteuid has no preconditions.
    if !changes.is_empty() && unsafe { libc::geteuid() } != 0 {
        return Err(
            "only root may change rights; macOS would ask anyone else for a password".into(),
        );
    }
    let mut refused = Vec::new();
    for (right, definition) in changes {
        match write(right, definition) {
            Ok(()) => eprintln!("administrators no longer need a password for {right}"),
            Err(error) => refused.push(format!("{right} ({error})")),
        }
    }
    if refused.is_empty() {
        Ok(())
    } else {
        Err(format!("macOS refused to change {}", refused.join(", ")))
    }
}

fn dry_run(database: &Database, changes: &BTreeMap<&str, Value>) {
    for right in &database.rights {
        match (changes.get(right.as_str()), database.definitions.get(right)) {
            (Some(change), _) => println!("change\t{right:?}\t{}", change["rule"]),
            (None, Some(kept)) => println!("keep\t{right:?}\t{:?}", database.outcome(kept)),
            (None, None) => println!("keep\t{right:?}\tnot in the database"),
        }
    }
}

fn main() -> ExitCode {
    let arguments: Vec<String> = std::env::args().skip(1).collect();
    let result = Database::load().and_then(|database| {
        let changes = database.plan()?;
        match arguments.iter().map(String::as_str).collect::<Vec<_>>()[..] {
            [] => apply(&changes),
            ["--dry-run"] => {
                dry_run(&database, &changes);
                Ok(())
            }
            _ => Err("usage: nix-config-authorization-rights [--dry-run]".into()),
        }
    });
    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("warning: macOS may still ask administrators for a password: {error}");
            ExitCode::FAILURE
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Apple's own definitions, trimmed, plus the screen unlock as an app
    /// rewrote it on a real Mac.
    fn database(unlock: Value) -> Database {
        let definitions = [
            ("is-admin", json!({"class": "user", "group": "admin", "authenticate-user": false})),
            ("entitled", json!({"class": "evaluate-mechanisms", "mechanisms": ["builtin:entitled,privileged"]})),
            ("authenticate-admin", json!({"class": "user", "group": "admin", "authenticate-user": true})),
            ("on-console", json!({"class": "evaluate-mechanisms", "mechanisms": ["builtin:on-console"]})),
            ("use-login-window-ui", json!({"class": "user", "group": "admin", "authenticate-user": true, "session-owner": true})),
            ("system.privilege.admin", json!({"class": "user", "group": "admin", "authenticate-user": true, "allow-root": true, "version": 3})),
            ("com.apple.trust", json!({"class": "rule", "k-of-n": 1, "rule": ["entitled", "authenticate-admin"]})),
            ("com.apple.both", json!({"class": "rule", "rule": ["on-console", "authenticate-admin"]})),
            ("com.apple.real-password", json!({"class": "user", "group": "admin", "authenticate-user": true, "password-only": true})),
            ("com.apple.owner", json!({"class": "rule", "rule": ["use-login-window-ui"]})),
            ("com.apple.DiskManagement.reserveKEK", json!({"class": "user", "group": "admin", "authenticate-user": true})),
            ("system.", json!({"class": "rule", "rule": ["authenticate-admin"]})),
            ("system.login.screensaver", unlock),
            ("com.example.helper", json!({"class": "rule", "k-of-n": 1, "rule": ["system.privilege.admin"]})),
            ("com.example.plug-in", json!({"class": "evaluate-mechanisms", "mechanisms": ["Example:allow"]})),
        ]
        .map(|(name, definition)| (name.to_owned(), definition));
        Database {
            rights: definitions[5..]
                .iter()
                .map(|(name, _)| name.clone())
                .collect(),
            definitions: definitions.into(),
        }
    }

    // Catches the worst outcome: a screen that unlocks without a password,
    // because an app made the unlock depend on a right this program opens.
    #[test]
    fn nothing_changes_when_the_screen_unlock_reaches_an_opened_right() {
        let through_an_app = database(
            json!({"class": "rule", "k-of-n": 1, "rule": ["com.example.helper", "use-login-window-ui"]}),
        );
        let error = through_an_app.plan().unwrap_err();
        assert!(error.contains("system.login.screensaver depends on com.example.helper"));
    }

    // Catches a box opened that asks for more than an administrator's word, and
    // every box staying because an app's plug-in may unlock the screen, as
    // ChatGPT's does on a real Mac.
    #[test]
    fn only_plain_administrator_boxes_open() {
        let mac = database(
            json!({"class": "rule", "k-of-n": 1, "rule": ["com.example.plug-in", "use-login-window-ui"]}),
        );
        assert_eq!(
            mac.plan().unwrap(),
            BTreeMap::from([
                (
                    "com.apple.trust",
                    json!({"class": "rule", "k-of-n": 1, "rule": ["is-admin", "entitled", "authenticate-admin"]}),
                ),
                (
                    "system.privilege.admin",
                    json!({"class": "rule", "k-of-n": 1, "version": 3, "rule": ["is-admin", "is-root", "app-specific-admin"]}),
                ),
                (
                    "com.example.helper",
                    json!({"class": "rule", "k-of-n": 1, "rule": ["is-admin", "system.privilege.admin"]}),
                ),
            ])
        );
    }

    // Catches an activation that writes every right again each time.
    #[test]
    fn a_second_activation_changes_nothing() {
        let mut mac = database(json!({"class": "rule", "rule": ["use-login-window-ui"]}));
        let changes: Vec<_> = mac
            .plan()
            .unwrap()
            .into_iter()
            .map(|(right, definition)| (right.to_owned(), definition))
            .collect();
        mac.definitions.extend(changes);
        assert_eq!(mac.plan().unwrap(), BTreeMap::new());
    }
}
