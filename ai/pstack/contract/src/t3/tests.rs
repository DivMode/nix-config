use super::*;
use std::path::PathBuf;
use std::{env, process};

struct Fixture {
    dir: PathBuf,
    tree: PathBuf,
    cursor: PathBuf,
    pins: PathBuf,
    drift: PathBuf,
    reviewed: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!(
            "pstack-t3-{}-{:?}",
            process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let f = Self {
            tree: dir.join("tree"),
            cursor: dir.join("cursor"),
            pins: dir.join("pins.json"),
            drift: dir.join("drift.json"),
            reviewed: dir.join("reviewed.json"),
            dir,
        };
        for (path, body) in [
            ("pstack/skills/tdd/SKILL.md", "tdd"),
            ("cursor-team-kit/skills/deslop/SKILL.md", "deslop"),
            ("cursor-team-kit/LICENSE", "team kit"),
        ] {
            put(&f.cursor, path, body);
        }
        for (path, body) in [
            ("skills/tdd/SKILL.md", "tdd"),
            ("skills/deslop/SKILL.md", "deslop"),
            ("LICENSE-cursor-team-kit", "team kit"),
            (ADAPTER, "adapter\n"),
            ("skills/tdd/agents/openai.yaml", "policy"),
            ("skills/deslop/agents/openai.yaml", "policy"),
        ] {
            put(&f.tree, path, body);
        }
        fs::write(
            &f.pins,
            r#"{"upstream":{"commit":"pin","map":{
                "pstack/skills":"skills",
                "cursor-team-kit/skills/deslop":"skills/deslop",
                "cursor-team-kit/LICENSE":"LICENSE-cursor-team-kit"}}}"#,
        )
        .unwrap();
        fs::write(
            &f.drift,
            format!(r#"{{"{ADAPTER}":"T3 mapping","hooks/hooks.json":"hooks"}}"#),
        )
        .unwrap();
        f.run(true).unwrap();
        f.check().unwrap();
        f
    }

    fn put(&self, path: &str, body: &str) {
        put(&self.tree, path, body);
    }

    fn run(&self, refresh: bool) -> Result<()> {
        run(
            &self.tree,
            &self.cursor,
            &self.pins,
            &self.drift,
            &self.reviewed,
            "pin",
            refresh,
        )
    }

    fn check(&self) -> Result<()> {
        self.run(false)
    }

    fn errors(&self) -> String {
        self.check().unwrap_err().to_string()
    }
}

fn put(root: &Path, path: &str, body: &str) {
    let path = root.join(path);
    fs::create_dir_all(path.parent().unwrap()).unwrap();
    fs::write(path, body).unwrap();
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

#[test]
fn rejects_a_port_of_another_cursor_revision() {
    let f = Fixture::new();
    let err = run(
        &f.tree,
        &f.cursor,
        &f.pins,
        &f.drift,
        &f.reviewed,
        "next",
        false,
    )
    .unwrap_err();
    assert!(err.to_string().contains("upstream.commit"), "{err}");
}

#[test]
fn undeclared_changes_must_match_upstream_bytes() {
    let f = Fixture::new();
    f.put("skills/tdd/SKILL.md", "edited");
    f.put("skills/deslop/SKILL.md", "edited");
    f.put("LICENSE-cursor-team-kit", "edited");
    f.put("skills/tdd/extra.md", "new");
    f.put("notes.md", "port-only");
    let errors = f.errors();
    for problem in [
        "skills/tdd/SKILL.md: differs from upstream pstack/skills/tdd/SKILL.md",
        "skills/deslop/SKILL.md: differs from upstream cursor-team-kit/skills/deslop/SKILL.md",
        "LICENSE-cursor-team-kit: differs from upstream cursor-team-kit/LICENSE",
        "skills/tdd/extra.md: upstream pstack/skills/tdd/extra.md missing",
        "notes.md: neither mapped upstream nor declared drift",
    ] {
        assert!(errors.contains(problem), "{errors}");
    }
}

#[test]
fn drift_is_pinned_by_reviewed_hashes() {
    let f = Fixture::new();
    f.put(ADAPTER, "changed\n");
    f.put("skills/poteto-help/SKILL.md", "port");
    let mut drift = read_json(&f.drift).unwrap();
    drift["skills/poteto-help/SKILL.md"] = json!("T3 install");
    fs::write(&f.drift, drift.to_string()).unwrap();
    let errors = f.errors();
    assert!(
        errors.contains(&format!("{ADAPTER}: drift changed")),
        "{errors}"
    );
    assert!(
        errors.contains("skills/poteto-help/SKILL.md: unreviewed drift"),
        "{errors}"
    );
    f.run(true).unwrap();
    f.check().unwrap();
}

#[test]
fn excluded_paths_must_be_absent() {
    let f = Fixture::new();
    f.put("hooks/hooks.json", "{}");
    f.put(".claude-plugin/plugin.json", "{}");
    f.put(".codex-plugin/plugin.json", "{}");
    let errors = f.errors();
    for name in EXCLUDED {
        assert!(
            errors.contains(&format!("{name}: excluded path installed")),
            "{errors}"
        );
    }
}

#[test]
fn adapter_windows_stay_readable_in_codex() {
    let f = Fixture::new();
    let line = format!("{}\n", "x".repeat(WINDOW_BYTES / WINDOW_LINES));
    f.put(
        ADAPTER,
        &format!("{}{}", "short\n".repeat(100), line.repeat(WINDOW_LINES)),
    );
    f.run(true).unwrap_err();
    assert!(f.errors().contains("60-line window"), "{}", f.errors());
    f.put(
        ADAPTER,
        &format!("{}{}", line.repeat(WINDOW_LINES - 1), "short\n".repeat(100)),
    );
    f.run(true).unwrap();
    f.check().unwrap();
}

#[test]
fn a_dropped_upstream_file_is_missing() {
    let f = Fixture::new();
    fs::remove_file(f.tree.join("skills/tdd/SKILL.md")).unwrap();
    fs::remove_file(f.tree.join("LICENSE-cursor-team-kit")).unwrap();
    let errors = f.errors();
    for rel in ["skills/tdd/SKILL.md", "LICENSE-cursor-team-kit"] {
        assert!(
            errors.contains(&format!("{rel}: upstream file missing from the port")),
            "{errors}"
        );
    }
}

#[test]
fn generated_policy_files_share_one_reviewed_text() {
    let f = Fixture::new();
    f.put("skills/tdd/agents/openai.yaml", "implicit");
    assert!(
        f.errors().contains("differs from the other"),
        "{}",
        f.errors()
    );
    f.put("skills/deslop/agents/openai.yaml", "implicit");
    assert!(
        f.errors().contains(&format!("{GENERATED}: drift changed")),
        "{}",
        f.errors()
    );
    f.put("skills/tdd/nested/agents/openai.yaml", "implicit");
    assert!(
        f.errors()
            .contains("skills/tdd/nested/agents/openai.yaml: upstream"),
        "{}",
        f.errors()
    );
}

#[test]
fn a_dropped_file_declared_as_drift_still_fails() {
    let f = Fixture::new();
    fs::remove_file(f.tree.join("skills/tdd/SKILL.md")).unwrap();
    let mut drift = read_json(&f.drift).unwrap();
    drift["skills/tdd/SKILL.md"] = json!("removed in the port");
    fs::write(&f.drift, drift.to_string()).unwrap();
    let errors = f.errors();
    for problem in [
        "skills/tdd/SKILL.md: upstream file missing from the port",
        "skills/tdd/SKILL.md: declared drift not installed",
    ] {
        assert!(errors.contains(problem), "{errors}");
    }
}

#[test]
fn dropping_a_mapping_is_a_reviewed_change() {
    let f = Fixture::new();
    fs::remove_dir_all(f.tree.join("skills/deslop")).unwrap();
    fs::remove_file(f.tree.join("LICENSE-cursor-team-kit")).unwrap();
    fs::write(
        &f.pins,
        r#"{"upstream":{"commit":"pin","map":{"pstack/skills":"skills"}}}"#,
    )
    .unwrap();
    let errors = f.errors();
    assert!(
        errors.contains("pins.json: upstream.map differs from the reviewed map"),
        "{errors}"
    );
    f.run(true).unwrap();
    f.check().unwrap();
}
