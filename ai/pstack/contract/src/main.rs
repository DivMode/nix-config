use serde_json::{json, Map, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;
use std::error::Error;
use std::path::Path;
use std::{env, fs, process};

mod t3;
#[cfg(test)]
mod tests;

const ROOT: &str = "~/.config/nix-config/ai/pstack/";
const BOOKS: &str = "skills/poteto-mode/playbooks";
const ALWAYS: [&str; 3] = [
    "skills/poteto-mode/SKILL.md",
    "skills/poteto-mode/worker.md",
    "docs/harness/claude-code.md",
];

type Result<T> = std::result::Result<T, Box<dyn Error>>;
type Paths = BTreeSet<String>;

fn read_json(path: &Path) -> Result<Value> {
    let bytes = fs::read(path).map_err(|e| format!("{}: {e}", path.display()))?;
    Ok(serde_json::from_slice(&bytes).map_err(|e| format!("{}: {e}", path.display()))?)
}

fn inspect(dir: &Path, problems: &mut Paths) -> Result<()> {
    for entry in fs::read_dir(dir)? {
        let entry = entry?;
        let path = entry.path();
        let name = entry.file_name();
        let kind = entry.file_type()?;
        if kind.is_symlink() {
            problems.insert(format!("{}: symlink in reference tree", path.display()));
        } else if kind.is_dir() {
            if name == "hooks" {
                problems.insert(format!("{}: hooks directory", path.display()));
            }
            inspect(&path, problems)?;
        } else if name == "hooks.json" {
            problems.insert(format!("{}: hooks file", path.display()));
        } else if name == "plugin.json" {
            let manifest = read_json(&path)?;
            for key in ["hooks", "mcpServers"] {
                if manifest.get(key).is_some() {
                    problems.insert(format!("{}: forbidden key {key}", path.display()));
                }
            }
        }
    }
    Ok(())
}

fn routes(route: &str) -> Paths {
    // Expand the route table's shorthand only when its literal base is present.
    let books = format!("{ROOT}{BOOKS}");
    let expanded = if route.contains(&format!("{books}`")) {
        route.replace("<p>/", &format!("{books}/"))
    } else {
        route.to_owned()
    };
    expanded
        .split(ROOT)
        .skip(1)
        .filter_map(|tail| {
            let end = tail.find(".md")? + 3;
            let path = &tail[..end];
            (!path.contains(['<', '`']) && !path.contains(char::is_whitespace))
                .then(|| path.to_owned())
        })
        .collect()
}

fn classify(
    tree: &Path,
    routed: &Paths,
    excluded: &Map<String, Value>,
    problems: &mut Paths,
) -> Result<()> {
    for entry in fs::read_dir(tree.join(BOOKS))? {
        let path = entry?.path();
        if path.extension().is_some_and(|ext| ext == "md") {
            let name = path.file_stem().unwrap().to_string_lossy();
            if !routed.contains(&format!("{BOOKS}/{name}.md"))
                && !excluded.contains_key(name.as_ref())
            {
                problems.insert(format!("{name}.md: neither routed nor excluded"));
            }
        }
    }
    for (name, reason) in excluded {
        let path = format!("{BOOKS}/{name}.md");
        if name.contains('/') || !tree.join(&path).is_file() {
            problems.insert(format!("{name}: excluded playbook missing"));
        }
        if routed.contains(&path) {
            problems.insert(format!("{name}: both routed and excluded"));
        }
        if !reason.as_str().is_some_and(|s| !s.trim().is_empty()) {
            problems.insert(format!("{name}: missing exclusion reason"));
        }
    }
    Ok(())
}

// poteto-mode/SKILL.md names principles by bold title, in kebab case with
// punctuation dropped, or gives the literal principle-... directory name.
fn skill_names(text: &str) -> Paths {
    let mut names = Paths::new();
    for line in text.lines() {
        let mut parts = line.split("**").skip(1);
        while let (Some(title), Some(_)) = (parts.next(), parts.next()) {
            let slug: String = title
                .to_ascii_lowercase()
                .chars()
                .filter(|c| c.is_ascii_alphanumeric() || matches!(c, '-' | ' '))
                .collect();
            let slug = slug.trim().replace(' ', "-");
            if !slug.is_empty() {
                names.insert(format!("principle-{slug}"));
                names.insert(slug);
            }
        }
    }
    for word in text.split(|c: char| !c.is_ascii_alphanumeric() && c != '-') {
        if word.starts_with("principle-") {
            names.insert(word.to_owned());
        }
    }
    names
}

fn reachable(tree: &Path, mut pending: Paths, problems: &mut Paths) -> Result<Map<String, Value>> {
    let mut files = Map::new();
    pending.extend(ALWAYS.map(String::from));
    while let Some(path) = pending.pop_first() {
        if files.contains_key(&path) {
            continue;
        }
        let file = tree.join(&path);
        if !file.is_file() || !file.canonicalize()?.starts_with(tree) {
            problems.insert(format!("{path}: missing or outside tree"));
            continue;
        }
        let bytes = fs::read(&file)?;
        files.insert(path.clone(), json!(format!("{:x}", Sha256::digest(&bytes))));
        if !path.ends_with(".md") {
            continue;
        }
        let text = std::str::from_utf8(&bytes)?;
        for name in skill_names(text) {
            let skill = format!("skills/{name}/SKILL.md");
            if tree.join("skills").join(&name).is_dir() {
                pending.insert(skill);
            }
        }
        // Skills also cite support files as inline code
        // (`references/patterns.md`). Follow every span that resolves to a
        // file inside the tree; other spans are commands or examples.
        for span in text.split('`').skip(1).step_by(2) {
            if span.contains('/') && !span.contains(char::is_whitespace) {
                if let Ok(p) = file.parent().unwrap().join(span).canonicalize() {
                    if p.starts_with(tree) && p.is_file() {
                        pending.insert(p.strip_prefix(tree)?.to_string_lossy().into_owned());
                    }
                }
            }
        }
        for tail in text.split("](").skip(1) {
            let Some((target, _)) = tail.split_once(')') else {
                continue;
            };
            let target = target.split('#').next().unwrap();
            if target.is_empty()
                || ["http:", "https:", "mailto:"]
                    .iter()
                    .any(|s| target.starts_with(s))
            {
                continue;
            }
            let link = file.parent().unwrap().join(target);
            match link.canonicalize() {
                Ok(p) if p.starts_with(tree) && p.is_file() => {
                    pending.insert(p.strip_prefix(tree)?.to_string_lossy().into_owned());
                }
                _ => {
                    problems.insert(format!(
                        "{path}: link {target} does not resolve to a file inside the tree"
                    ));
                }
            }
        }
    }
    Ok(files)
}

fn run(tree: &Path, route: &Path, reviewed: &Path, rev: &str, version: Option<&str>) -> Result<()> {
    let tree = tree.canonicalize()?;
    let old = read_json(reviewed)?;
    let excluded = old["excluded"]
        .as_object()
        .ok_or("reviewed.json: expected excluded object")?;
    let mut problems = Paths::new();
    inspect(&tree, &mut problems)?;
    let routed = routes(&fs::read_to_string(route)?);
    classify(&tree, &routed, excluded, &mut problems)?;
    let files = reachable(&tree, routed, &mut problems)?;
    let mut changes = Paths::new();
    for (path, hash) in &files {
        match old["files"].get(path) {
            None => {
                changes.insert(format!("{path}: added"));
            }
            Some(old_hash) if old_hash != hash => {
                changes.insert(format!("{path}: changed"));
            }
            _ => {}
        }
    }
    if let Some(previous) = old["files"].as_object() {
        for path in previous.keys().filter(|p| !files.contains_key(*p)) {
            changes.insert(format!("{path}: removed"));
        }
    }
    if version.is_none() {
        if old["upstream"]["rev"] != rev {
            problems.insert(format!(
                "reviewed.json: upstream.rev is {}, expected {rev}",
                old["upstream"]["rev"]
            ));
        }
        problems.append(&mut changes);
    }
    if !problems.is_empty() {
        return Err(problems.into_iter().collect::<Vec<_>>().join("\n").into());
    }
    if let Some(version) = version {
        let next = json!({
            "excluded": excluded,
            "upstream": {"repo":"cursor/plugins", "path":"harness/pstack/claude-code", "rev":rev, "version":version},
            "files": files,
        });
        fs::write(reviewed, format!("{next:#}\n"))?;
        for change in changes {
            println!("{change}");
        }
    }
    Ok(())
}

fn t3_main(args: &[String]) -> process::ExitCode {
    let refresh = args[1] == "t3-refresh";
    let [tree, cursor, pins, drift, reviewed, rev] = &args[2..] else {
        unreachable!()
    };
    let path = Path::new;
    if let Err(e) = t3::run(
        path(tree),
        path(cursor),
        path(pins),
        path(drift),
        path(reviewed),
        rev,
        refresh,
    ) {
        eprintln!("{e}");
        if !refresh {
            let source = Path::new(pins).parent().unwrap_or(Path::new(""));
            eprintln!(
                "After reviewing the drift diff, run from the repository root:\n\
                 {} t3-refresh {}/plugins/pstack {cursor} {pins} {drift} ai/pstack/t3-reviewed.json {rev}",
                args[0],
                source.display()
            );
        }
        return process::ExitCode::FAILURE;
    }
    process::ExitCode::SUCCESS
}

fn main() -> process::ExitCode {
    let args: Vec<_> = env::args().collect();
    if matches!(&args[1..], [cmd, _, _, _, _, _, _] if cmd == "t3-check" || cmd == "t3-refresh") {
        return t3_main(&args);
    }
    let version = match &args[1..] {
        [cmd, _, _, _, _] if cmd == "check" => None,
        [cmd, _, _, _, _, version] if cmd == "refresh" => Some(version.as_str()),
        _ => {
            eprintln!("usage: pstack-contract check <tree> <route.md> <reviewed.json> <rev>\n       pstack-contract refresh <tree> <route.md> <reviewed.json> <rev> <version>\n       pstack-contract t3-check|t3-refresh <tree> <cursor> <pins.json> <drift.json> <t3-reviewed.json> <rev>");
            return process::ExitCode::FAILURE;
        }
    };
    let tree = Path::new(&args[2]);
    if let Err(e) = run(
        tree,
        Path::new(&args[3]),
        Path::new(&args[4]),
        &args[5],
        version,
    ) {
        eprintln!("{e}");
        eprintln!(
            "After reviewing the diff, run from the repository root:\n\
             {} refresh {} ai/skills/pstack/SKILL.md ai/pstack/reviewed.json {} \"$(jq -r .version {}/plugin.json)\"",
            args[0], tree.display(), args[5], tree.display()
        );
        return process::ExitCode::FAILURE;
    }
    process::ExitCode::SUCCESS
}
