// The T3 Code tree is pmwoz's port of pstack (`plugins/pstack`). Its own
// pins.json maps each installed path back to cursor/plugins, and drift.json
// names the files the port changed. Everything else must be upstream's bytes,
// so only the declared drift needs a human review.
use super::{inspect, read_json, Paths, Result};
use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::fs;
use std::path::Path;

#[cfg(test)]
mod tests;

/// Plugin registration and hooks: never installed, so never reviewed.
pub const EXCLUDED: [&str; 3] = ["hooks", ".claude-plugin", ".codex-plugin"];

/// Codex truncates one `cat` of the adapter (54.6 KB measured), but reads
/// `sed -n` windows of 60 lines intact; the largest such window measured
/// 30,545 bytes. The route reads it in those windows, so each must fit.
pub const ADAPTER: &str = "skills/poteto-mode/references/t3-adapter.md";
pub const WINDOW_LINES: usize = 60;
pub const WINDOW_BYTES: usize = 32 * 1024;

/// The port generates one Codex policy file per skill, with no upstream
/// counterpart. All copies must be identical, and that one text is reviewed
/// like drift, under this key.
pub const GENERATED: &str = "skills/*/agents/openai.yaml";

fn generated(rel: &str) -> bool {
    rel.strip_prefix("skills/")
        .and_then(|r| r.strip_suffix("/agents/openai.yaml"))
        .is_some_and(|skill| !skill.is_empty() && !skill.contains('/'))
}

fn largest_window(text: &[u8]) -> usize {
    let lines: Vec<usize> = text
        .split_inclusive(|b| *b == b'\n')
        .map(<[u8]>::len)
        .collect();
    lines
        .windows(WINDOW_LINES.min(lines.len()).max(1))
        .map(|w| w.iter().sum())
        .max()
        .unwrap_or(0)
}

fn files(root: &Path, dir: &Path, skip: &[&str], out: &mut Paths) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let path = entry?.path();
        let rel = path.strip_prefix(root)?.to_string_lossy().into_owned();
        if skip.contains(&rel.as_str()) {
            continue;
        }
        if path.is_dir() {
            files(root, &path, skip, out)?;
        } else {
            out.insert(rel);
        }
    }
    Ok(())
}

/// The upstream path for `rel`, through the longest map entry that covers it.
fn upstream(map: &Map<String, Value>, rel: &str) -> Option<String> {
    map.iter()
        .filter_map(|(from, to)| {
            let to = to.as_str()?;
            let rest = if rel == to {
                ""
            } else {
                rel.strip_prefix(to)?.strip_prefix('/')?
            };
            Some((
                to.len(),
                format!("{from}{}{rest}", if rest.is_empty() { "" } else { "/" }),
            ))
        })
        .max_by_key(|(len, _)| *len)
        .map(|(_, path)| path)
}

/// `check` gates the installed tree; `refresh` rewrites the reviewed drift
/// hashes from pmwoz's source plugin directory after a human read the diff.
pub fn run(
    tree: &Path,
    cursor: &Path,
    pins: &Path,
    drift: &Path,
    reviewed: &Path,
    rev: &str,
    refresh: bool,
) -> Result<()> {
    let pins = read_json(pins)?;
    let drift = read_json(drift)?;
    let drift = drift.as_object().ok_or("drift.json: expected object")?;
    let map = pins["upstream"]["map"]
        .as_object()
        .ok_or("pins.json: expected upstream.map object")?;
    let mut problems = Paths::new();
    if pins["upstream"]["commit"] != rev {
        problems.insert(format!(
            "pins.json: upstream.commit is {}, expected pstack-src {rev}",
            pins["upstream"]["commit"]
        ));
    }
    if !refresh {
        for name in EXCLUDED {
            if tree.join(name).symlink_metadata().is_ok() {
                problems.insert(format!("{name}: excluded path installed"));
            }
        }
        inspect(tree, &mut problems)?;
    }
    match fs::read(tree.join(ADAPTER)) {
        Ok(text) => {
            let size = largest_window(&text);
            if size > WINDOW_BYTES {
                problems.insert(format!(
                    "{ADAPTER}: a {WINDOW_LINES}-line window is {size} bytes, over {WINDOW_BYTES}"
                ));
            }
        }
        Err(_) => {
            problems.insert(format!("{ADAPTER}: missing"));
        }
    }
    let mut paths = Paths::new();
    files(tree, tree, &EXCLUDED, &mut paths)?;
    let mut hashes = Map::new();
    for rel in &paths {
        let bytes = fs::read(tree.join(rel))?;
        if drift.contains_key(rel) {
            hashes.insert(rel.clone(), json!(format!("{:x}", Sha256::digest(&bytes))));
            continue;
        }
        match upstream(map, rel) {
            None => {
                problems.insert(format!("{rel}: neither mapped upstream nor declared drift"));
            }
            Some(source) => match fs::read(cursor.join(&source)) {
                Ok(original) if original == bytes => {}
                Ok(_) => {
                    problems.insert(format!("{rel}: differs from upstream {source}"));
                }
                Err(_) if generated(rel) => {
                    let hash = json!(format!("{:x}", Sha256::digest(&bytes)));
                    if hashes.get(GENERATED).is_some_and(|h| *h != hash) {
                        problems.insert(format!("{rel}: differs from the other {GENERATED}"));
                    }
                    hashes.insert(GENERATED.into(), hash);
                }
                Err(_) => {
                    problems.insert(format!("{rel}: upstream {source} missing"));
                }
            },
        }
    }
    // Upstream files the port dropped: a missing mapped playbook or worker
    // must not pass because nothing is left to compare.
    for (from, to) in map {
        let Some(to) = to.as_str() else { continue };
        let source = cursor.join(from);
        let mut upstream_files = Paths::new();
        if source.is_dir() {
            files(&source, &source, &[], &mut upstream_files)?;
        } else {
            upstream_files.insert(String::new());
        }
        for rest in upstream_files {
            let rel = if rest.is_empty() {
                to.to_owned()
            } else {
                format!("{to}/{rest}")
            };
            // Presence, not a drift declaration: declaring a deleted file as
            // drift must not excuse it.
            let installed = paths.contains(&rel);
            let excluded = EXCLUDED
                .iter()
                .any(|e| rel == *e || rel.starts_with(&format!("{e}/")));
            if !installed
                && !excluded
                && upstream(map, &rel).as_deref()
                    == Some(&format!(
                        "{from}{}{rest}",
                        if rest.is_empty() { "" } else { "/" }
                    ))
            {
                problems.insert(format!("{rel}: upstream file missing from the port"));
            }
        }
    }
    // Declared drift outside the excluded paths must be installed, so a
    // deletion declared as drift is not a change that escapes review.
    for rel in drift.keys() {
        let excluded = EXCLUDED
            .iter()
            .any(|e| rel == e || rel.starts_with(&format!("{e}/")));
        if !excluded && !paths.contains(rel) {
            problems.insert(format!("{rel}: declared drift not installed"));
        }
    }
    let old = if refresh {
        Value::Null
    } else {
        read_json(reviewed)?
    };
    // The map decides which upstream files the port must carry, so it is
    // pinned too: dropping a mapping (the team kit, say) is a reviewed change.
    if !refresh && old["map"] != Value::Object(map.clone()) {
        problems.insert("pins.json: upstream.map differs from the reviewed map".into());
    }
    for (rel, hash) in &hashes {
        match old["drift"].get(rel) {
            None if !refresh => {
                problems.insert(format!("{rel}: unreviewed drift"));
            }
            Some(h) if h != hash => {
                problems.insert(format!("{rel}: drift changed"));
            }
            _ => {}
        }
    }
    if let Some(previous) = old["drift"].as_object() {
        for rel in previous.keys().filter(|p| !hashes.contains_key(*p)) {
            problems.insert(format!("{rel}: reviewed drift removed"));
        }
    }
    if !problems.is_empty() {
        return Err(problems.into_iter().collect::<Vec<_>>().join("\n").into());
    }
    if refresh {
        fs::write(
            reviewed,
            format!("{:#}\n", json!({ "drift": hashes, "map": map })),
        )?;
    }
    Ok(())
}
