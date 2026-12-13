use super::*;
use std::path::PathBuf;

struct Fixture {
    dir: PathBuf,
    tree: PathBuf,
    route: PathBuf,
    reviewed: PathBuf,
}

impl Fixture {
    fn new() -> Self {
        let dir = env::temp_dir().join(format!(
            "pstack-{}-{:?}",
            process::id(),
            std::thread::current().id()
        ));
        fs::create_dir(&dir).unwrap();
        let f = Self {
            tree: dir.join("tree"),
            route: dir.join("route.md"),
            reviewed: dir.join("reviewed.json"),
            dir,
        };
        for path in ALWAYS {
            f.put(path, "");
        }
        f.put(&format!("{BOOKS}/bug.md"), "**architect**");
        f.put(&format!("{BOOKS}/skip.md"), "");
        f.put(
            "skills/architect/SKILL.md",
            "[guide](guide.md#start) [here](#here) [web](https://example.org) [email](mailto:test)",
        );
        f.put(
            "skills/architect/guide.md",
            "[back](SKILL.md) principle-test **Prove It.**",
        );
        f.put("skills/principle-test/SKILL.md", "");
        f.put("skills/principle-prove-it/SKILL.md", "");
        fs::write(&f.route, format!("`{ROOT}{BOOKS}/bug.md`")).unwrap();
        fs::write(&f.reviewed, r#"{"excluded":{"skip":"Local policy"}}"#).unwrap();
        run(&f.tree, &f.route, &f.reviewed, "pin", Some("1")).unwrap();
        f.check().unwrap();
        f
    }

    fn put(&self, path: &str, body: &str) {
        let path = self.tree.join(path);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(path, body).unwrap();
    }

    fn check(&self) -> Result<()> {
        run(&self.tree, &self.route, &self.reviewed, "pin", None)
    }
}

impl Drop for Fixture {
    fn drop(&mut self) {
        fs::remove_dir_all(&self.dir).unwrap();
    }
}

#[test]
fn rejects_unreviewed_revision() {
    let f = Fixture::new();
    let err = run(&f.tree, &f.route, &f.reviewed, "next", None).unwrap_err();
    assert!(err.to_string().contains("upstream.rev"));
}

#[test]
fn checks_route_files_and_playbook_shorthand() {
    let f = Fixture::new();
    let route = format!("`<p>` is `{ROOT}{BOOKS}`. `<p>/bug.md`");
    fs::write(&f.route, &route).unwrap();
    f.check().unwrap();
    fs::write(&f.route, format!("{route} `{ROOT}skills/missing/SKILL.md`")).unwrap();
    assert!(f
        .check()
        .unwrap_err()
        .to_string()
        .contains("missing/SKILL.md"));
}

#[test]
fn requires_one_classification_per_playbook() {
    let f = Fixture::new();
    f.put(&format!("{BOOKS}/new.md"), "");
    let mut old = read_json(&f.reviewed).unwrap();
    old["excluded"] = json!({"bug":"policy", "skip":" ", "gone":"stale"});
    fs::write(&f.reviewed, old.to_string()).unwrap();
    let errors = f.check().unwrap_err().to_string();
    for problem in [
        "new.md: neither routed",
        "bug: both routed",
        "skip: missing exclusion reason",
        "gone: excluded playbook missing",
    ] {
        assert!(errors.contains(problem), "{errors}");
    }
}

#[test]
fn links_must_resolve_inside_tree() {
    let f = Fixture::new();
    f.put(
        "skills/architect/guide.md",
        "[missing](absent.md) [escape](../../../route.md) [dir](../)",
    );
    let errors = f.check().unwrap_err().to_string();
    for target in ["absent.md", "../../../route.md", "../"] {
        assert!(
            errors.contains(&format!("link {target} does not resolve")),
            "{errors}"
        );
    }
}

#[test]
fn reports_drift_through_links_and_named_skills() {
    let f = Fixture::new();
    f.put(
        "skills/architect/guide.md",
        "principle-test [new](added.md)",
    );
    f.put("skills/architect/added.md", "");
    f.put("skills/principle-test/SKILL.md", "new text");
    let errors = f.check().unwrap_err().to_string();
    for change in [
        "guide.md: changed",
        "added.md: added",
        "principle-test/SKILL.md: changed",
        "principle-prove-it/SKILL.md: removed",
    ] {
        assert!(errors.contains(change), "{errors}");
    }
}

#[test]
fn reviews_support_files_cited_as_inline_code() {
    let f = Fixture::new();
    f.put("skills/architect/references/template.tsv", "a\tb");
    f.put(
        "skills/architect/SKILL.md",
        "Copy `references/template.tsv`. Run `git log` or `/etc/hosts`.",
    );
    let errors = f.check().unwrap_err().to_string();
    assert!(
        errors.contains("references/template.tsv: added"),
        "{errors}"
    );
    assert!(!errors.contains("hosts"), "{errors}");
}

#[test]
fn detects_hooks_and_manifest_keys_even_outside_reachable_files() {
    let f = Fixture::new();
    f.put("plugin.json", r#"{"hooks":null}"#);
    f.put(".claude-plugin/plugin.json", r#"{"mcpServers":{}}"#);
    f.put("other/hooks.json", "{}");
    fs::create_dir(f.tree.join("other/hooks")).unwrap();
    let errors = f.check().unwrap_err().to_string();
    for problem in [
        "forbidden key hooks",
        "forbidden key mcpServers",
        "hooks.json: hooks file",
        "other/hooks: hooks directory",
    ] {
        assert!(errors.contains(problem), "{errors}");
    }
}
