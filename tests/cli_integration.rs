//! End-to-end CLI tests against the real compiled `loom` binary.
//!
//! Every test gets an isolated `LOOM_HOME` and working directory so nothing
//! touches the developer's real `~/.loom` store.

// Test helpers fail loudly by design; the no-panic lints guard shipped code.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]

use std::collections::BTreeMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::time::Duration;

use assert_cmd::Command;
use serde_json::Value;
use tempfile::TempDir;

struct Workspace {
    home: TempDir,
    work: TempDir,
}

impl Workspace {
    fn new() -> Self {
        Self {
            home: tempfile::tempdir().expect("home tempdir"),
            work: tempfile::tempdir().expect("work tempdir"),
        }
    }

    fn loom_home(&self) -> PathBuf {
        self.home.path().join(".loom")
    }

    fn system_dir(&self, slug: &str) -> PathBuf {
        self.loom_home().join("systems").join(slug)
    }

    fn cmd(&self) -> Command {
        let mut command = Command::cargo_bin("loom").expect("loom binary");
        command
            .env("LOOM_HOME", self.loom_home())
            .env_remove("LOOM_SYSTEM")
            .current_dir(self.work.path())
            .timeout(Duration::from_secs(30));
        command
    }

    fn run(&self, args: &[&str]) -> Command {
        let mut command = self.cmd();
        command.args(args);
        command
    }

    fn success_json(&self, args: &[&str]) -> Value {
        let mut command = self.run(args);
        let assert = command.assert().success();
        let stdout = &assert.get_output().stdout;
        serde_json::from_slice(stdout)
            .unwrap_or_else(|err| panic!("invalid JSON for {args:?}: {err}\n{stdout:?}"))
    }

    fn init(&self, slug: &str) {
        self.run(&["init", slug]).assert().success();
    }

    /// A system with no recipes, as after an extract from a live site.
    fn init_tokens_only(&self, slug: &str) {
        self.init(slug);
        fs::remove_dir_all(self.system_dir(slug).join("components")).expect("starter recipes");
    }

    fn bind(&self, slug: &str) {
        self.run(&["use", slug]).assert().success();
    }
}

fn fixture(name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(name)
}

fn read(path: impl AsRef<Path>) -> String {
    fs::read_to_string(path.as_ref())
        .unwrap_or_else(|err| panic!("read {}: {err}", path.as_ref().display()))
}

/// Every file under `dir` with its content.
fn files_in(dir: &Path) -> BTreeMap<PathBuf, Vec<u8>> {
    let mut files = BTreeMap::new();
    for entry in fs::read_dir(dir).expect("read dir") {
        let path = entry.expect("dir entry").path();
        if path.is_dir() {
            files.extend(files_in(&path));
        } else {
            let content = fs::read(&path).expect("read file");
            files.insert(path, content);
        }
    }
    files
}

fn parse_json(bytes: &[u8]) -> Value {
    serde_json::from_slice(bytes).unwrap_or_else(|err| {
        panic!(
            "expected one JSON document, got {err}: {}",
            String::from_utf8_lossy(bytes)
        )
    })
}

#[test]
fn bare_loom_is_non_interactive_and_json_is_valid() {
    let ws = Workspace::new();

    let mut command = ws.cmd();
    let assert = command.timeout(Duration::from_secs(15)).assert().success();
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    assert!(stdout.contains("no systems yet"), "{stdout}");
    assert!(stdout.contains("next:"), "{stdout}");

    let mut command = ws.cmd();
    command.arg("--json").timeout(Duration::from_secs(15));
    let assert = command.assert().success();
    let value = parse_json(&assert.get_output().stdout);
    assert!(value["systems"].as_array().is_some());
    assert!(value["next"].as_array().is_some());

    // With a system, the snapshot lists it and suggests a next command.
    ws.init("demo");
    let mut command = ws.cmd();
    let assert = command.timeout(Duration::from_secs(15)).assert().success();
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    assert!(stdout.contains("demo"), "{stdout}");
    assert!(stdout.contains("loom open demo"), "{stdout}");
}

#[test]
fn init_list_show_context_and_binding_flow() {
    let ws = Workspace::new();
    ws.init("demo");

    let list = ws.success_json(&["list", "--json"]);
    let rows = list.as_array().expect("list is an array");
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0]["slug"], "demo");
    assert!(rows[0]["token_count"].as_u64().unwrap() > 0);
    assert_eq!(rows[0]["source"], "manual");

    let show = ws.success_json(&["show", "demo", "--json"]);
    assert_eq!(show["slug"], "demo");
    assert!(show["tokens"]["total"].as_u64().unwrap() > 0);
    assert!(show["rules"]["do_total"].as_u64().unwrap() >= 1);

    let context = ws.success_json(&["context", "demo", "--json"]);
    assert_eq!(context["slug"], "demo");
    assert!(context["tokens"]["count"].as_u64().unwrap() > 0);
    assert!(!context["rules"]["do"].as_array().unwrap().is_empty());

    // Bind the temp working directory, then resolve with no slug.
    ws.bind("demo");
    let global = read(ws.loom_home().join("loom.yaml"));
    assert!(global.contains("demo"), "{global}");
    assert!(
        global.contains(&*ws.work.path().canonicalize().unwrap().display().to_string())
            || global.contains(&*ws.work.path().display().to_string()),
        "{global}"
    );

    let context = ws.success_json(&["context", "--full", "--json"]);
    assert_eq!(context["slug"], "demo");
    assert!(!context["boundDirs"].as_array().unwrap().is_empty());
}

/// A thousand tokens named as real systems name them: roles and ramps, a type
/// scale, and names of one component each, which share no pattern.
fn thousand_tokens() -> (String, Vec<String>) {
    let hues = [
        "gray", "red", "orange", "amber", "yellow", "green", "teal", "cyan", "blue", "violet",
        "purple", "pink",
    ];
    let mut colors: Vec<String> = Vec::new();
    for hue in hues {
        for role in ["surface", "ink", "outline"] {
            colors.extend((1..=10).map(|step| format!("--{role}-{hue}-{step}")));
        }
        colors.extend((1..=11).map(|step| format!("--{hue}-{step}00")));
    }
    let mut names = colors.clone();
    for size in [
        "2xs", "xs", "sm", "base", "lg", "xl", "2xl", "3xl", "4xl", "5xl",
    ] {
        for part in ["size", "line-height", "tracking", "bold-tracking"] {
            names.push(format!("--text-{size}-{part}"));
        }
    }
    names.extend((0..40).map(|step| format!("--space-{step}")));
    names.extend((0..12).map(|step| format!("--radius-{step}")));
    names.extend(["sm", "md", "lg", "xl"].map(|size| format!("--screen-{size}")));
    for number in names.len()..1000 {
        let part = ["button", "menu", "dialog", "tab", "card-header"][number % 5];
        let what = ["pad", "indent", "offset-y", "max-width"][number % 4];
        names.push(format!(
            "--{part}-{}{what}-{number}",
            ["", "inner-"][number % 2]
        ));
    }
    let declare = |names: &[String], value: &str| -> String {
        names
            .iter()
            .map(|name| format!("  {name}: {value};\n"))
            .collect()
    };
    let (light, sizes) = names.split_at(colors.len());
    let css = format!(
        ":root {{\n{}{}}}\n[data-theme=\"dark\"] {{\n{}}}\n",
        declare(light, "#f4f5f6"),
        declare(sizes, "12px"),
        declare(&colors[..360], "#101112"),
    );
    (css, names)
}

/// Run a command as the index prints it, from an unbound directory.
fn follow(ws: &Workspace, command: &str) -> Value {
    let args: Vec<&str> = command.split(' ').skip(1).collect();
    ws.success_json(&args)
}

fn keys(value: &Value) -> Vec<String> {
    let object = value.as_object().expect("a JSON object");
    object.keys().cloned().collect()
}

#[test]
fn context_is_a_short_index_that_reaches_every_token_and_recipe() {
    let ws = Workspace::new();
    ws.init("big");
    let (css, mut names) = thousand_tokens();
    // Edited by hand, and without the machine index that `init` wrote.
    fs::write(ws.system_dir("big").join("tokens.css"), css).unwrap();
    fs::remove_file(ws.system_dir("big").join("tokens.json")).unwrap();
    let rule = "Pair a step-2 surface with a step-7 ink of the same hue, fully rounded, in 12px medium text.";
    let mut config = read(ws.system_dir("big").join("loom.yaml"));
    config.truncate(config.find("rules:").expect("init writes rules"));
    config.push_str("rules:\n  do:\n");
    for number in 0..20 {
        config.push_str(&format!(
            "    - id: rule-{number}\n      text: \"{rule}\"\n"
        ));
    }
    fs::write(ws.system_dir("big").join("loom.yaml"), config).unwrap();
    let recipes: Vec<String> = (0..13).map(|number| format!("part-{number}")).collect();
    let mut manifest = String::from("version: 1\ncomponents:\n");
    let mut files = Vec::new();
    for name in &recipes {
        manifest.push_str(&format!(
            "  - name: {name}\n    title: Part\n    root: big-{name}\n    summary: \"{} Then much more detail.\"\n    notes: [\"{rule}\"]\n",
            "A clickable element that runs an action, submits a form or opens a link: solid for the main action, subtle beside it."
        ));
        files.push((
            format!("{name}.css"),
            format!(".big-{name} {{ color: red }}"),
        ));
        files.push((
            format!("{name}.html"),
            format!("<i class=\"big-{name}\"></i>"),
        ));
    }
    let files: Vec<(&str, &str)> = files
        .iter()
        .map(|(n, b)| (n.as_str(), b.as_str()))
        .collect();
    write_components(&ws, "big", &manifest, &files);

    let assert = ws.run(&["context", "big", "--json"]).assert().success();
    let stdout = &assert.get_output().stdout;
    assert!(stdout.len() <= 25_000, "{} bytes", stdout.len());
    let index = parse_json(stdout);
    assert_eq!(index["tokens"]["count"], 1000);
    assert_eq!(index["tokens"]["darkOverrides"], 360);
    assert_eq!(index["rules"]["do"].as_array().unwrap().len(), 21);
    assert_eq!(index["rules"]["do"][1]["text"], rule);
    assert_eq!(index["rules"]["do"][1]["enforced"], false);

    let groups = index["tokens"]["groups"].as_array().unwrap();
    let ids: Vec<&str> = groups
        .iter()
        .map(|g| g["group"].as_str().unwrap())
        .collect();
    let fetch = index["commands"]["tokens"].as_str().unwrap();
    let mut reached = Vec::new();
    for group in groups {
        let id = group["group"].as_str().unwrap();
        let fetched = follow(&ws, &fetch.replace("<group>[,<group>]", id));
        let light = keys(&fetched["groups"][0]["light"]);
        assert_eq!(group["count"], light.len(), "{id}");
        reached.extend(light);
    }
    reached.sort();
    names.sort();
    assert_eq!(reached, names);
    // Several groups in one call hold the same as one call each.
    let all = follow(&ws, &fetch.replace("<group>[,<group>]", &ids.join(",")));
    assert_eq!(all["groups"].as_array().unwrap().len(), ids.len());

    let listed = index["components"].as_array().unwrap();
    assert_eq!(listed.len(), recipes.len());
    for (listed, name) in listed.iter().zip(&recipes) {
        assert_eq!(listed["name"], **name);
        assert!(listed["rule"].as_str().unwrap().ends_with("beside it."));
        let command = index["commands"]["component"].as_str().unwrap();
        let recipe = follow(&ws, &command.replace("<name>", name));
        assert!(recipe["css"].as_str().unwrap().contains(&**name));
    }
    let full = follow(&ws, index["commands"]["full"].as_str().unwrap());
    assert_eq!(full["tokens"]["lightMap"].as_object().unwrap().len(), 1000);
    follow(&ws, index["commands"]["rules"].as_str().unwrap());
}

#[test]
fn context_tokens_returns_each_value_once_from_the_current_css() {
    let ws = Workspace::new();
    ws.init_tokens_only("demo");
    // tokens.json still holds the starter tokens, so it must not be the source.
    fs::write(
        ws.system_dir("demo").join("tokens.css"),
        ":root { --color-bg: #fff; /* page */ --color-text: #111; --space-page: 16px; }\n\
         [data-theme=\"dark\"] { --color-bg: #000; --color-text: #111; }\n\
         @media (min-width: 900px) { :root { --space-page: 32px; } }\n",
    )
    .unwrap();

    let index = ws.success_json(&["context", "demo", "--json"]);
    assert_eq!(index["tokens"]["count"], 3);
    assert_eq!(index["tokens"]["darkOverrides"], 1);
    assert_eq!(index["pages"], serde_json::json!([]), "tokens only");
    assert_eq!(index["components"], serde_json::json!([]), "tokens only");

    let wanted = "spacing, color-surface,spacing";
    let values = ws.success_json(&["context", "demo", "--tokens", wanted, "--json"]);
    assert_eq!(
        values["groups"],
        serde_json::json!([
            {
                "group": "spacing",
                "light": { "--space-page": "16px" },
                "dark": {},
                "scoped": [{
                    "scope": "@media (min-width: 900px) :root",
                    "values": { "--space-page": "32px" }
                }]
            },
            {
                "group": "color-surface",
                "light": { "--color-bg": "#fff" },
                "dark": { "--color-bg": "#000" },
                "notes": { "--color-bg": "page" }
            }
        ])
    );
    let text = ws.success_json(&["context", "demo", "--tokens", "color-text", "--json"]);
    assert_eq!(text["groups"][0]["dark"], serde_json::json!({}));

    let human = ws.run(&["context", "demo", "--tokens", "color-surface"]);
    let human = { human }.assert().success();
    assert_eq!(
        String::from_utf8_lossy(&human.get_output().stdout),
        "# demo · color-surface\n--color-bg: #fff\n## dark\n--color-bg: #000\n## notes\n--color-bg: page\n"
    );

    let unknown = ws
        .run(&["context", "demo", "--tokens", "spacing,nope", "--json"])
        .assert()
        .code(3);
    let error = parse_json(&unknown.get_output().stdout);
    assert_eq!(error["error"]["kind"], "not_found");
    let fix = error["error"]["fix"].as_str().unwrap();
    assert!(fix.contains("color-surface, color-text, spacing"), "{fix}");
    ws.run(&["context", "demo", "--tokens", "spacing", "--full"])
        .assert()
        .code(2);
    let trailing = ws.success_json(&["context", "demo", "--tokens", "spacing,", "--json"]);
    assert_eq!(trailing["groups"].as_array().unwrap().len(), 1);
    let empty = ws
        .run(&["context", "demo", "--tokens", " ,", "--json"])
        .assert()
        .code(2);
    let error = parse_json(&empty.get_output().stdout);
    let fix = error["error"]["fix"].as_str().unwrap();
    assert!(fix.contains("color-surface, color-text, spacing"), "{fix}");

    fs::remove_file(ws.system_dir("demo").join("tokens.css")).unwrap();
    let index = ws.success_json(&["context", "demo", "--json"]);
    assert_eq!(index["tokens"]["groups"], serde_json::json!([]));
    ws.run(&["context", "demo", "--tokens", "spacing"])
        .assert()
        .code(3);
}

#[test]
fn context_full_reads_edits_before_and_after_regenerating_the_guide() {
    let ws = Workspace::new();
    ws.init_tokens_only("demo");
    let dir = ws.system_dir("demo");
    let index = dir.join("tokens.json");
    let stale = fs::read(&index).unwrap();
    let css = ":root { --space-1: 17px; --space-hand: 3px; } .dark { --space-1: 19px; }
               .card { --space-1: 21px; }";
    fs::write(dir.join("tokens.css"), css).unwrap();

    for mirror in [
        Some(stale.as_slice()),
        None,
        Some(b"bad json".as_slice()),
        Some(b"[]".as_slice()),
    ] {
        if let Some(bytes) = mirror {
            fs::write(&index, bytes).unwrap();
        } else {
            fs::remove_file(&index).unwrap();
        }
        for regenerate in [false, true] {
            if regenerate {
                ws.run(&["open", "demo", "--regenerate", "--no-open"])
                    .assert()
                    .success();
            }
            let short = ws.success_json(&["context", "demo", "--json"]);
            let group = &ws.success_json(&["context", "demo", "--tokens", "spacing", "--json"])
                ["groups"][0];
            let full = ws.success_json(&["context", "demo", "--full", "--json"]);
            assert_eq!(short["tokens"]["count"], 2);
            assert_eq!(
                group["light"],
                serde_json::json!({"--space-1":"17px","--space-hand":"3px"})
            );
            assert_eq!(group["dark"], serde_json::json!({"--space-1":"19px"}));
            assert_eq!(group["scoped"][0]["values"]["--space-1"], "21px");
            assert_eq!(full["tokens"]["lightMap"], group["light"]);
            assert_eq!(full["tokens"]["darkMap"], group["dark"]);
            assert_eq!(full["tokens"]["count"], 3);
            assert_eq!(full["tokensCss"], css);
            assert_eq!(fs::read(&index).ok().as_deref(), mirror);
            assert_eq!(read(dir.join("tokens.css")), css);
        }
    }
}

#[test]
fn context_full_keeps_observations_only_for_the_values_actually_harvested() {
    let ws = Workspace::new();
    let harvest = fixture("harvest.sample.json");
    let harvest = harvest.to_str().unwrap();
    ws.success_json(&[
        "extract",
        harvest,
        "--from-harvest",
        harvest,
        "--slug",
        "demo",
        "--json",
    ]);
    let dir = ws.system_dir("demo");
    let path = dir.join("tokens.json");
    let original = fs::read(&path).unwrap();
    let mirror = parse_json(&original);
    let keep = &mirror["fonts"][0];
    let changed = &mirror["fonts"][1];
    let name = |entry: &Value| entry["name"].as_str().unwrap().to_owned();
    fs::write(
        dir.join("tokens.css"),
        format!(
            ":root {{ {}: {}; {}: serif; --new: 7px; }} .dark {{ --new: 9px }}",
            name(keep),
            keep["value"].as_str().unwrap(),
            name(changed)
        ),
    )
    .unwrap();
    let full = ws.success_json(&["context", "demo", "--full", "--json"]);
    let tokens = &full["tokens"];
    assert_eq!(tokens["fonts"], serde_json::json!([keep]));
    assert_eq!(tokens["meta"], mirror["meta"]);
    assert_eq!(tokens["colors"], serde_json::json!([]));
    assert_eq!(tokens["lightMap"][name(changed)], "serif");
    assert_eq!(tokens["lightMap"]["--new"], "7px");
    assert_eq!(tokens["darkMap"]["--new"], "9px");
    assert_eq!(fs::read(path).unwrap(), original);
}

#[test]
fn context_full_keeps_the_earlier_payload() {
    let ws = Workspace::new();
    demo_with_button(&ws);
    let full = ws.success_json(&["context", "--full", "--json"]);
    assert_eq!(
        keys(&full),
        [
            "artifacts",
            "boundDirs",
            "check",
            "components",
            "componentsDir",
            "description",
            "name",
            "provenance",
            "rules",
            "slug",
            "systemDir",
            "tokens",
            "tokensCss",
            "tokensCssPath",
            "tokensJsonPath",
            "viewer"
        ]
    );
    let dir = ws.system_dir("demo");
    assert_eq!(full["tokensCss"], read(dir.join("tokens.css")));
    assert_eq!(
        full["tokens"],
        parse_json(read(dir.join("tokens.json")).as_bytes())
    );
    assert_eq!(keys(&full["rules"]), ["do", "dont", "guidanceChecklist"]);
    assert_eq!(full["rules"]["do"][0]["source_layer"], "built_in");
    assert_eq!(
        full["components"][0]["notes"][0],
        "Never two primaries side by side."
    );

    let human = ws.run(&["context", "--full"]).assert().success();
    let human = String::from_utf8_lossy(&human.get_output().stdout).to_string();
    for part in [
        "provenance: created",
        "tokens.json: ",
        "## Artifacts",
        "## Bindings",
    ] {
        assert!(human.contains(part), "{part}: {human}");
    }
}

#[test]
fn new_artifact_passes_check_with_exit_zero() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");

    let created = ws.success_json(&[
        "new",
        "artboard",
        "home",
        "--title",
        "Wallet <Home>",
        "--json",
    ]);
    let artifact = created["path"].as_str().expect("artifact path").to_string();
    assert!(Path::new(&artifact).is_file());
    assert!(read(&artifact).contains("Wallet &lt;Home&gt;"));

    let mut command = ws.run(&["check", &artifact, "--json"]);
    let assert = command.assert().code(0);
    let report = parse_json(&assert.get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(true));
    assert!(report["violations"].as_array().unwrap().is_empty());
}

#[test]
fn check_reports_violations_as_one_json_document_and_exit_one() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");

    let bad = ws.work.path().join("bad.html");
    fs::write(
        &bad,
        "<!doctype html><style>.bad { color: #123456; padding: 7px; }</style><body>bad</body>",
    )
    .unwrap();

    let mut command = ws.run(&["check", bad.to_str().unwrap(), "--json"]);
    let assert = command.assert().code(1);
    let report = parse_json(&assert.get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(false));
    let violations = report["violations"].as_array().expect("violations");
    assert!(!violations.is_empty());
    for violation in violations {
        assert!(violation["fix"].as_str().is_some_and(|fix| !fix.is_empty()));
    }
    // No second JSON error envelope was appended.
    assert!(report.get("error").is_none());
}

#[test]
fn check_length_fix_names_tokens_the_starter_system_defines() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");
    let tokens = read(ws.system_dir("demo").join("tokens.css"));
    assert!(tokens.contains("--space-3"), "starter tokens changed");

    let bad = ws.work.path().join("gap.html");
    fs::write(&bad, "<!doctype html><style>.a{gap:11px}</style>").unwrap();

    let mut command = ws.run(&["check", bad.to_str().unwrap(), "--json"]);
    let assert = command.assert().code(1);
    let report = parse_json(&assert.get_output().stdout);
    let fix = report["violations"][0]["fix"].as_str().expect("fix hint");
    assert!(fix.contains("var(--space-"), "{fix}");
    assert!(!fix.contains("--spacing-"), "{fix}");
}

#[test]
fn check_gates_media_condition_lengths() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");

    let tokens = ws.system_dir("demo").join("tokens.css");
    fs::write(&tokens, ":root{--ink:#0f172a;--screen-md:768px}\n").unwrap();

    let good = ws.work.path().join("good-media.html");
    fs::write(
        &good,
        "<!doctype html><style>@media (min-width: 768px) { .a { color: var(--ink) } }</style><body>ok</body>",
    )
    .unwrap();
    let mut command = ws.run(&["check", good.to_str().unwrap(), "--json"]);
    let assert = command.assert().code(0);
    let report = parse_json(&assert.get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(true));
    assert!(report["violations"].as_array().unwrap().is_empty());

    let bad = ws.work.path().join("bad-media.html");
    fs::write(
        &bad,
        "<!doctype html><style>@media (max-width: 613px) { .a { color: var(--ink) } }</style><body>bad</body>",
    )
    .unwrap();
    let mut command = ws.run(&["check", bad.to_str().unwrap(), "--json"]);
    let assert = command.assert().code(1);
    let report = parse_json(&assert.get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(false));
    let violations = report["violations"].as_array().expect("violations");
    let condition = violations
        .iter()
        .find(|violation| violation["prop"] == "@media")
        .expect("media condition violation");
    assert_eq!(condition["rule"], "off-system-length");
    assert_eq!(condition["value"], "613px");
    let fix = condition["fix"].as_str().expect("fix hint");
    assert!(!fix.contains("var("), "{fix}");

    let mut command = ws.run(&["check", bad.to_str().unwrap(), "--lenient", "--json"]);
    let assert = command.assert().code(0);
    let report = parse_json(&assert.get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(true));
    assert!(report["violations"]
        .as_array()
        .unwrap()
        .iter()
        .all(|violation| violation["prop"] != "@media"));
}

#[test]
fn check_reports_violations_in_source_order() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");

    let tokens = ws.system_dir("demo").join("tokens.css");
    fs::write(&tokens, ":root{--ink:#0f172a;--screen-md:768px}\n").unwrap();

    let artifact = ws.work.path().join("out-of-order.html");
    fs::write(
        &artifact,
        "<!doctype html>\n<style>\n@media (max-width: 613px) {\n  .a { color: var(--ink) }\n}\n.b { padding: 7px }\n</style>",
    )
    .unwrap();

    let mut command = ws.run(&["check", artifact.to_str().unwrap(), "--json"]);
    let assert = command.assert().code(1);
    let report = parse_json(&assert.get_output().stdout);
    let violations = report["violations"].as_array().expect("violations");
    let lines = violations
        .iter()
        .map(|violation| violation["line"].as_u64().expect("line"))
        .collect::<Vec<_>>();
    assert_eq!(lines, vec![3, 6], "{violations:?}");
    assert_eq!(violations[0]["prop"], "@media");
    assert_eq!(violations[1]["prop"], "padding");
}

#[test]
fn check_gates_inline_script_style_writes() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");

    let tokens = ws.system_dir("demo").join("tokens.css");
    fs::write(&tokens, ":root{--ink:#0f172a;--space-1:5px}\n").unwrap();

    let good = ws.work.path().join("good-script.html");
    fs::write(
        &good,
        "<!doctype html><script>\
         const el = document.body; \
         el.style.color = 'var(--ink)'; \
         el.style.padding = '5px'; \
         el.style.position = 'fixed'; \
         el.style.opacity = '0';\
         </script><body>ok</body>",
    )
    .unwrap();
    let mut command = ws.run(&["check", good.to_str().unwrap(), "--json"]);
    let assert = command.assert().code(0);
    let report = parse_json(&assert.get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(true));
    assert!(report["violations"].as_array().unwrap().is_empty());

    let bad = ws.work.path().join("bad-script.html");
    fs::write(
        &bad,
        "<!doctype html><script>document.body.style.color = '#f00'</script><body>bad</body>",
    )
    .unwrap();
    let mut command = ws.run(&["check", bad.to_str().unwrap(), "--json"]);
    let assert = command.assert().code(1);
    let report = parse_json(&assert.get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(false));
    let violations = report["violations"].as_array().expect("violations");
    let color = violations
        .iter()
        .find(|violation| violation["prop"] == "color")
        .expect("script color violation");
    assert_eq!(color["rule"], "off-system-color");
    assert_eq!(color["value"], "#f00");
}

#[test]
fn check_missing_file_and_invalid_flag_use_the_exit_code_contract() {
    let ws = Workspace::new();

    let mut command = ws.run(&["check", "/definitely/not/here.html"]);
    let assert = command.assert().code(3);
    let output = assert.get_output();
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error: "), "{stderr}");
    assert!(stderr.contains("fix: "), "{stderr}");
    assert!(!stderr.contains('\u{1b}'), "{stderr}");

    let mut command = ws.run(&["check", "/definitely/not/here.html", "--json"]);
    let assert = command.assert().code(3);
    assert!(assert.get_output().stderr.is_empty(), "{assert:?}");
    let value = parse_json(&assert.get_output().stdout);
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["exitCode"], 3);
    assert_eq!(value["error"]["kind"], "not_found");
    assert!(value["error"]["fix"]
        .as_str()
        .is_some_and(|fix| !fix.is_empty()));

    let mut command = ws.run(&["list", "--definitely-not-a-flag"]);
    let assert = command.assert().code(2);
    let output = assert.get_output();
    assert!(output.stdout.is_empty(), "{output:?}");
    let stderr = String::from_utf8_lossy(&output.stderr);
    assert!(stderr.contains("error: "), "{stderr}");
    assert!(stderr.contains("unexpected argument"), "{stderr}");
    assert!(stderr.contains("fix: "), "{stderr}");
    assert!(!stderr.contains('\u{1b}'), "{stderr}");

    let mut command = ws.run(&["list", "--definitely-not-a-flag", "--json"]);
    let assert = command.assert().code(2);
    assert!(assert.get_output().stderr.is_empty(), "{assert:?}");
    let value = parse_json(&assert.get_output().stdout);
    assert_eq!(value["ok"], false);
    assert_eq!(value["error"]["exitCode"], 2);
    assert_eq!(value["error"]["kind"], "usage");
    assert!(value["error"]["fix"]
        .as_str()
        .is_some_and(|fix| !fix.is_empty()));
}

#[test]
fn regenerate_replaces_cached_guide_with_offline_sections() {
    let ws = Workspace::new();
    ws.run(&["init", "demo", "--description", "Travel & <maps>"])
        .assert()
        .success();
    let guide = ws.system_dir("demo").join("style-guide.html");
    fs::write(&guide, "<h1>Old guide</h1>").unwrap();
    let opened = ws.success_json(&["open", "demo", "--regenerate", "--no-open", "--json"]);
    assert_eq!(opened["generated"], true);
    assert_eq!(opened["opened"], false);
    assert_eq!(opened["check_pass"], true);
    let html = read(&guide);
    assert!(!html.contains("Old guide"));
    assert!(html.contains("Travel &amp; &lt;maps&gt;"));
    assert!(html.contains("Offline snapshot"));
    assert!(html.contains("<dd>Light and dark</dd>"));
    assert!(html.contains("aria-label=\"Search the guide\""));
    for (id, present) in [
        ("typography", true),
        ("spacing", true),
        ("radius", true),
        ("shadows", false),
        ("breakpoints", true),
        ("motion", false),
    ] {
        assert_eq!(html.contains(&format!("href=\"#{id}\"")), present, "{id}");
    }
    assert!(!html.contains("id=\"elevation\""));
    let report = ws.success_json(&[
        "check",
        guide.to_str().unwrap(),
        "--strict",
        "--system",
        "demo",
        "--json",
    ]);
    assert_eq!(report["ok"], true);
}

#[test]
fn regenerate_compares_colors_by_name_and_preserves_raw_values() {
    let ws = Workspace::new();
    ws.init_tokens_only("demo");
    let system = ws.system_dir("demo");
    let guide = system.join("style-guide.html");
    fs::write(system.join("tokens.css"), ":root { --ink: #123456; }").unwrap();
    ws.success_json(&["open", "demo", "--regenerate", "--no-open", "--json"]);
    assert!(read(&guide).contains("No dark theme"));
    fs::write(
        system.join("tokens.css"),
        include_str!("fixtures/guide-colors.css"),
    )
    .unwrap();
    let opened = ws.success_json(&["open", "demo", "--regenerate", "--no-open", "--json"]);
    assert_eq!(opened["check_pass"], true);
    let html = read(&guide);
    assert!(html.contains(r##"href="#palette""##));
    assert!(html.contains(r#"id="color--surface-night""#));
    assert!(html.contains(r#"data-copy="var(--ink)""#));
    assert!(html.contains(r#"data-copy="color(display-p3 1 .15 .6)""#));
    assert!(!html.contains("No dark theme"));
    ws.run(&[
        "check",
        guide.to_str().unwrap(),
        "--strict",
        "--system",
        "demo",
    ])
    .assert()
    .success();
}

#[test]
fn regenerate_gives_each_scale_its_own_section() {
    let ws = Workspace::new();
    ws.init_tokens_only("demo");
    let system = ws.system_dir("demo");
    let guide = system.join("style-guide.html");
    fs::write(
        system.join("tokens.css"),
        include_str!("fixtures/guide-scales.css"),
    )
    .unwrap();
    let opened = ws.success_json(&["open", "demo", "--regenerate", "--no-open", "--json"]);
    assert_eq!(opened["check_pass"], true);
    let html = read(&guide);
    let links: Vec<&str> = html
        .split_once("<div class=\"sg-links\">")
        .unwrap()
        .1
        .split_once("</div>")
        .unwrap()
        .0
        .split("href=\"#")
        .skip(1)
        .map(|link| link.split_once('"').unwrap().0)
        .collect();
    assert_eq!(
        links,
        [
            "overview",
            "palette",
            "typography",
            "spacing",
            "radius",
            "shadows",
            "breakpoints",
            "motion",
            "components",
            "rules"
        ]
    );
    assert!(html.contains("id=\"elevation\""), "old links still work");
    for copied in ["40rem", "--screen-sm", "768px", "--space-page"] {
        assert!(
            html.contains(&format!("data-copy=\"{copied}\"")),
            "{copied}"
        );
    }
    ws.run(&[
        "check",
        guide.to_str().unwrap(),
        "--strict",
        "--system",
        "demo",
    ])
    .assert()
    .success();
}

#[test]
fn ci_release_smoke_sequence_passes_locally() {
    let ws = Workspace::new();

    let version = ws.run(&["--version"]).assert().code(0);
    assert!(version.get_output().stderr.is_empty());
    let stdout = String::from_utf8_lossy(&version.get_output().stdout).to_string();
    assert!(stdout.starts_with("loom "), "{stdout}");

    ws.run(&["doctor"]).assert().code(0);
    ws.run(&["init", "smoke"]).assert().code(0);
    ws.run(&[
        "new",
        "artboard",
        "board",
        "--system",
        "smoke",
        "--no-project",
    ])
    .assert()
    .code(0);
    let checked = ws.run(&["check", "artboard/board"]).assert().code(0);
    assert!(checked.get_output().stderr.is_empty());
    ws.run(&["extract", "--print-harvester"]).assert().code(0);

    let completions = ws.run(&["completions", "bash"]).assert().code(0);
    assert!(!completions.get_output().stdout.is_empty());
}

#[test]
fn open_regenerates_a_checkable_style_guide() {
    let ws = Workspace::new();
    ws.init("demo");

    let guide = ws.system_dir("demo").join("style-guide.html");
    fs::remove_file(&guide).unwrap();

    let opened = ws.success_json(&["open", "demo", "--no-open", "--json"]);
    assert_eq!(opened["generated"], Value::Bool(true));
    assert_eq!(opened["opened"], Value::Bool(false));
    assert!(guide.is_file());

    let mut command = ws.run(&[
        "check",
        guide.to_str().unwrap(),
        "--system",
        "demo",
        "--json",
    ]);
    let assert = command.assert().code(0);
    let report = parse_json(&assert.get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(true));
}

#[test]
fn configs_that_name_lavish_still_load_and_share_is_gone() {
    let ws = Workspace::new();
    ws.init("demo");
    let config = ws.loom_home().join("loom.yaml");
    assert!(config.is_file(), "init writes the global config");
    fs::write(
        &config,
        "version: 1\nviewer:\n  default: lavish\n  lavish: { bin: npx, args: [\"-y\", \"lavish-axi@0.1.98\"] }\n",
    )
    .unwrap();

    let opened = ws.success_json(&["open", "demo", "--no-open", "--json"]);
    assert_eq!(opened["viewer"], "browser");

    let doctor = ws.run(&["doctor", "--json"]).assert();
    let doctor = parse_json(&doctor.get_output().stdout);
    let check = doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "config")
        .expect("legacy config check");
    assert_eq!(check["status"], "warn");

    ws.run(&["share", "demo"]).assert().code(2);
    ws.run(&["open", "demo", "--lavish"]).assert().code(2);
}

#[test]
fn extract_from_harvest_and_dark_merge_preserve_light_tokens() {
    let ws = Workspace::new();
    let harvest = fixture("harvest.sample.json");
    let harvest = harvest.to_str().unwrap();

    ws.run(&[
        "extract",
        harvest,
        "--from-harvest",
        harvest,
        "--slug",
        "stripe-sample",
        "--json",
    ])
    .assert()
    .success();

    let tokens_path = ws.system_dir("stripe-sample").join("tokens.css");
    let light = read(&tokens_path);
    assert!(light.contains("--color-accent-1: #635bff;"), "{light}");
    assert!(!light.contains("[data-theme=\"dark\"]"));

    ws.run(&[
        "extract",
        harvest,
        "--from-harvest",
        harvest,
        "--slug",
        "stripe-sample",
        "--dark",
        "--json",
    ])
    .assert()
    .success();

    let merged = read(&tokens_path);
    assert!(merged.contains(":root {"), "{merged}");
    assert!(merged.contains("[data-theme=\"dark\"] {"), "{merged}");
    // The light brand colour survives the dark merge.
    assert!(merged.contains("--color-accent-1: #635bff;"), "{merged}");
    assert!(ws.system_dir("stripe-sample").join("tokens.json").is_file());
    assert!(ws
        .system_dir("stripe-sample")
        .join("style-guide.html")
        .is_file());
    assert!(ws
        .loom_home()
        .join("cache/harvests/stripe-sample-light.json")
        .is_file());
}

#[test]
fn extract_from_code_detects_css_tailwind_compose_and_flutter() {
    let ws = Workspace::new();
    let code = ws.work.path().join("code");
    fs::create_dir_all(&code).unwrap();

    fs::write(
        code.join("app.css"),
        ":root { --color-app-bg: #0a0a0a; }\n[data-theme=\"dark\"] { --color-app-bg: #fafafa; }\n",
    )
    .unwrap();
    fs::write(
        code.join("tailwind.config.ts"),
        "export default { theme: { extend: { colors: { twAccent: \"#3366ff\" }, spacing: { 4: \"1rem\" } } } };\n",
    )
    .unwrap();
    fs::write(
        code.join("Theme.kt"),
        "val ComposeBrand = Color(0xFFFF0000)\nval ComposeCardShape = RoundedCornerShape(12.dp)\n",
    )
    .unwrap();
    fs::write(
        code.join("theme.dart"),
        "class C { static const Color flutterPrimary = Color(0xFF00AAFF); }\n",
    )
    .unwrap();

    let value = ws.success_json(&[
        "extract",
        code.to_str().unwrap(),
        "--code",
        "--slug",
        "from-code",
        "--json",
    ]);
    let formats: Vec<&str> = value["formats"]
        .as_array()
        .unwrap()
        .iter()
        .filter_map(Value::as_str)
        .collect();
    for expected in ["css", "tailwind", "compose", "flutter"] {
        assert!(formats.contains(&expected), "{formats:?}");
    }

    let tokens = read(ws.system_dir("from-code").join("tokens.css"));
    assert!(tokens.contains("--color-app-bg: #0a0a0a;"), "{tokens}");
    assert!(tokens.contains("--color-tw-accent: #3366ff;"), "{tokens}");
    assert!(
        tokens.contains("--color-compose-brand: #ff0000;"),
        "{tokens}"
    );
    assert!(
        tokens.contains("--color-flutter-primary: #00aaff;"),
        "{tokens}"
    );
    assert!(tokens.contains("--radius-compose-card-shape: 12px;"));
    assert!(ws
        .system_dir("from-code")
        .join("style-guide.html")
        .is_file());
}

#[test]
fn gallery_renders_both_candidates() {
    let ws = Workspace::new();
    ws.init("demo");
    let harvest = fixture("harvest.sample.json");
    let harvest = harvest.to_str().unwrap();
    ws.run(&[
        "extract",
        harvest,
        "--from-harvest",
        harvest,
        "--slug",
        "stripe-sample",
    ])
    .assert()
    .success();

    let value = ws.success_json(&["gallery", "demo", "stripe-sample", "--no-open", "--json"]);
    let path = PathBuf::from(value["path"].as_str().unwrap());
    assert!(path.is_file());
    let html = read(&path);
    assert!(html.contains("data-candidate=\"demo\""));
    assert!(html.contains("data-candidate=\"stripe-sample\""));
    assert!(html.contains("gl-grid-2"));
}

#[test]
fn rename_token_updates_css_and_json() {
    let ws = Workspace::new();
    ws.init("demo");

    ws.run(&[
        "rename",
        "--token",
        "--color-primary",
        "--color-brand",
        "--system",
        "demo",
        "--json",
    ])
    .assert()
    .success();

    let css = read(ws.system_dir("demo").join("tokens.css"));
    assert!(css.contains("--color-brand: #4f46e5;"), "{css}");
    assert!(!css.contains("--color-primary:"), "{css}");
    let json = read(ws.system_dir("demo").join("tokens.json"));
    assert!(json.contains("--color-brand"), "{json}");
    assert!(!json.contains("--color-primary\""), "{json}");
    assert!(ws.system_dir("demo").join("style-guide.html").is_file());
}

#[test]
fn rename_token_updates_the_recipes_that_use_it() {
    let ws = Workspace::new();
    ws.init("demo");
    let dir = ws.system_dir("demo").join("components");
    let before = read(dir.join("list.html"));
    for (old, new) in [("--color-primary", "--brand"), ("--color-bg", "--page")] {
        ws.run(&["rename", old, new, "--system", "demo"])
            .assert()
            .success();
    }

    let button = read(dir.join("button.css"));
    assert!(button.contains("background: var(--brand);"), "{button}");
    assert!(!button.contains("var(--color-primary)"), "{button}");
    assert!(
        button.contains("var(--color-primary-text)"),
        "a longer name is another token"
    );
    let manifest = read(dir.join("components.yaml"));
    assert!(manifest.contains("canvas: --page\n"), "{manifest}");
    assert!(manifest.starts_with("# Recipes of"), "comments stay");
    assert_eq!(read(dir.join("list.html")), before);

    let show = ws.success_json(&["show", "demo", "--json"]);
    for recipe in show["components"].as_array().unwrap() {
        assert_eq!(recipe["ok"], true, "{recipe}");
    }
}

#[test]
fn rename_token_rejects_a_name_that_is_not_a_token_name() {
    let ws = Workspace::new();
    ws.init("demo");
    let before = files_in(&ws.system_dir("demo"));
    for name in ["--bad name", "--a\"b", "--a\nb", "--a: 1; --b", ""] {
        let assert = ws
            .run(&["rename", "--color-bg", name, "--system", "demo", "--json"])
            .assert()
            .code(2);
        let error = parse_json(&assert.get_output().stdout);
        assert_eq!(error["error"]["kind"], "usage", "{name:?}: {error}");
        assert!(files_in(&ws.system_dir("demo")) == before, "{name:?}");
    }
}

#[cfg(unix)]
#[test]
fn a_rename_that_cannot_write_a_recipe_changes_nothing() {
    use std::os::unix::fs::PermissionsExt;

    let ws = Workspace::new();
    ws.init("demo");
    let dir = ws.system_dir("demo");
    let recipes = dir.join("components");
    let before = files_in(&dir);
    let rename = [
        "rename",
        "--color-surface",
        "--panel",
        "--system",
        "demo",
        "--json",
    ];

    fs::set_permissions(&recipes, fs::Permissions::from_mode(0o555)).unwrap();
    let failed = ws.run(&rename).assert();
    fs::set_permissions(&recipes, fs::Permissions::from_mode(0o755)).unwrap();
    failed.code(2);
    assert!(files_in(&dir) == before);

    ws.run(&rename).assert().success();
    assert!(read(recipes.join("list.css")).contains("var(--panel)"));
}

#[test]
fn init_leaves_a_folder_it_did_not_create_alone() {
    let ws = Workspace::new();
    let recipes = ws.system_dir("demo").join("components");
    fs::create_dir_all(&recipes).unwrap();
    fs::write(recipes.join("button.css"), ".mine {}").unwrap();
    let before = files_in(&ws.system_dir("demo"));

    let assert = ws.run(&["init", "demo", "--json"]).assert().code(2);
    let error = parse_json(&assert.get_output().stdout);
    assert!(
        error["error"]["message"]
            .as_str()
            .unwrap()
            .contains("no loom.yaml"),
        "{error}"
    );
    assert!(files_in(&ws.system_dir("demo")) == before);
}

#[test]
fn a_failed_init_leaves_nothing_behind() {
    let ws = Workspace::new();
    let config = ws.loom_home().join("loom.yaml");
    fs::create_dir_all(ws.loom_home()).unwrap();
    fs::write(&config, "version: [").unwrap();
    ws.run(&["init", "demo"]).assert().code(2);
    assert!(!ws.system_dir("demo").exists());

    fs::remove_file(&config).unwrap();
    ws.init("demo");
}

#[test]
fn rename_system_moves_the_directory_and_rebinds() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");

    ws.run(&["rename", "demo", "demo-v2", "--json"])
        .assert()
        .success();

    assert!(!ws.system_dir("demo").exists());
    assert!(ws.system_dir("demo-v2").join("loom.yaml").is_file());
    let global = read(ws.loom_home().join("loom.yaml"));
    assert!(global.contains("demo-v2"), "{global}");

    let context = ws.success_json(&["context", "demo-v2", "--json"]);
    assert_eq!(context["slug"], "demo-v2");
    // The old binding now resolves to the renamed system.
    let context = ws.success_json(&["context", "--json"]);
    assert_eq!(context["slug"], "demo-v2");
}

#[test]
fn diff_from_harvest_is_non_destructive() {
    let ws = Workspace::new();
    let harvest = fixture("harvest.sample.json");
    let harvest = harvest.to_str().unwrap();
    ws.run(&[
        "extract",
        harvest,
        "--from-harvest",
        harvest,
        "--slug",
        "stripe-sample",
    ])
    .assert()
    .success();

    let tokens_path = ws.system_dir("stripe-sample").join("tokens.css");
    let before = read(&tokens_path);

    let value = ws.success_json(&[
        "diff",
        "stripe-sample",
        "--from-harvest",
        harvest,
        "--write-audit",
        "--json",
    ]);
    assert_eq!(value["applied"], Value::Bool(false));
    assert_eq!(value["mode"], "three-way");
    assert!(value["report"].is_object());
    assert!(ws.system_dir("stripe-sample").join("RE-MELT.md").is_file());

    let after = read(&tokens_path);
    assert_eq!(before, after, "diff must not modify tokens.css");
}

const DESIGN_MD: &str = "---
version: alpha
name: Night & Day
license: MIT
colors:
  brand: \"#5e6ad2\"
  light:
    ink: \"#111111\"
    link: \"{colors.brand}\"
  dark:
    ink: \"#eeeeee\"
    link: \"#aab0ff\"
typography:
  body:
    fontFamily: Public Sans, sans-serif
    fontSize: 16px
    textTransform: none
rounded:
  md: 8px
spacing:
  md: 50%
  sm: 8px
components:
  button:
    backgroundColor: \"{colors.brand}\"
---

## Overview

Calm and quick.

## Do's and Don'ts

### Do

- Keep `{colors.brand}` for one action.

### Don't

- Don't add shadows.
";

impl Workspace {
    /// Write a file in the working directory and give its path.
    fn file(&self, name: &str, text: &str) -> String {
        let path = self.work.path().join(name);
        fs::create_dir_all(path.parent().unwrap()).unwrap();
        fs::write(&path, text).unwrap();
        path.display().to_string()
    }

    /// The error object of a command that has to fail with this exit code.
    fn failure_json(&self, args: &[&str], stdin: &str, code: i32) -> Value {
        let mut command = self.run(args);
        let assert = command.arg("--json").write_stdin(stdin).assert().code(code);
        let value = parse_json(&assert.get_output().stdout);
        assert_eq!(value["error"]["exitCode"], code, "{value}");
        value["error"].clone()
    }
}

#[test]
fn the_design_md_examples_pass_doctor_and_the_strict_gate() {
    let ws = Workspace::new();
    for (file, slug, tokens) in [
        ("atmospheric-glass", "atmospheric-glass", 87),
        ("paws-and-paths", "paws-paths", 98),
        ("totality-festival", "totality-festival-design-system", 90),
    ] {
        let source = fixture(&format!("design-md/{file}.md"));
        let value = ws.success_json(&["import", source.to_str().unwrap(), "--json"]);
        assert_eq!(value["slug"], slug);
        assert_eq!(value["tokens"], tokens);
        assert_eq!(value["components"].as_array().unwrap().len(), 10, "{value}");
        assert_eq!(value["notes"], serde_json::json!([]));
        let kept = ws.system_dir(slug).join("DESIGN.imported.md");
        assert_eq!(read(kept), read(source));

        let guide = ws.system_dir(slug).join("style-guide.html");
        let guide = guide.to_str().unwrap();
        ws.run(&["check", guide, "--system", slug, "--strict"])
            .assert()
            .success();
    }
    ws.run(&["doctor"]).assert().success();
}

#[test]
fn import_design_md_maps_tokens_themes_and_rules() {
    let ws = Workspace::new();
    let path = ws.file("DESIGN.md", DESIGN_MD);
    let before = files_in(ws.work.path());
    let value = ws.success_json(&["import", &path, "--json"]);
    assert_eq!(value["slug"], "night-day");
    assert_eq!(value["doRules"], 1);
    assert_eq!(value["dontRules"], 1);
    assert_eq!(value["components"], serde_json::json!(["button"]));
    let notes: Vec<_> = value["notes"].as_array().unwrap().iter().collect();
    let paths: Vec<_> = notes
        .iter()
        .map(|note| note["path"].as_str().unwrap())
        .collect();
    assert_eq!(
        paths,
        ["license", "typography.body.textTransform", "spacing.md"]
    );

    let css = read(ws.system_dir("night-day").join("tokens.css"));
    let (light, dark) = css.split_once("[data-theme=\"dark\"]").unwrap();
    for line in [
        "--color-brand: #5e6ad2;",
        "--color-ink: #111111;",
        "--color-link: var(--color-brand);",
        "--text-body-family: \"Public Sans\", sans-serif;",
        "--text-body-size: 16px;",
        "--radius-md: 8px;",
        "--spacing-sm: 8px;",
    ] {
        assert!(light.contains(line), "{line} in {css}");
    }
    assert!(dark.contains("--color-ink: #eeeeee;") && dark.contains("--color-link: #aab0ff;"));

    let config = read(ws.system_dir("night-day").join("loom.yaml"));
    assert!(config.contains("name: Night & Day"), "{config}");
    assert!(config.contains("description: Calm and quick."), "{config}");
    assert!(
        config.contains("Keep `--color-brand` for one action."),
        "{config}"
    );
    assert!(
        !config.contains("enforce"),
        "prose stays guidance: {config}"
    );
    assert_eq!(files_in(ws.work.path()), before, "the project is untouched");

    // A person sees the same, with what was left out on stderr.
    let assert = ws
        .run(&["import", &path, "--slug", "other", "--name", "Other"])
        .assert()
        .success();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).to_string();
    assert!(
        stderr.contains("license: not a DESIGN.md token section"),
        "{stderr}"
    );
    assert!(
        stderr.contains("spacing.md: expected a px, rem or em length"),
        "{stderr}"
    );
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    assert!(stdout.contains("button"), "{stdout}");
    assert!(read(ws.system_dir("other").join("loom.yaml")).contains("name: Other"));
}

#[test]
fn import_design_md_takes_stdin_and_folders_and_explains_failures() {
    let ws = Workspace::new();
    let tokens = "---\ncolors: { ink: \"#111\" }\n---\n";

    // A file with no name is called after its folder. Stdin has none.
    ws.file("acme-site/DESIGN.md", tokens);
    let value = ws.success_json(&["import", "acme-site", "--json"]);
    assert_eq!(value["slug"], "acme-site");
    let error = ws.failure_json(&["import", "-"], tokens, 2);
    assert!(error["fix"].as_str().unwrap().contains("--slug"), "{error}");
    ws.run(&["import", "-", "--slug", "piped"])
        .write_stdin(tokens)
        .assert()
        .success();
    let error = ws.failure_json(&["import", "-", "--slug", "piped"], tokens, 2);
    assert!(error["message"]
        .as_str()
        .unwrap()
        .contains("already exists"));

    // A folder with a tokens.css is imported as before.
    ws.file("both/DESIGN.md", tokens);
    ws.file("both/tokens.css", ":root { --space-1: 4px }");
    let value = ws.success_json(&["import", "both", "--json"]);
    assert!(value.get("notes").is_none(), "{value}");
    assert_eq!(
        read(ws.system_dir("both").join("tokens.css")),
        ":root { --space-1: 4px }"
    );

    let url = "https://example.com/it's/DESIGN.md";
    let error = ws.failure_json(&["import", url], "", 2);
    let fix = error["fix"].as_str().unwrap();
    assert!(
        fix.contains("curl -fsSL 'https://example.com/it%27s/DESIGN.md' | loom import -"),
        "{fix}"
    );

    for (text, message) in [
        ("# Only prose\n", "no design tokens"),
        ("---\nname: a: b\n---\n", "at line 2 column"),
    ] {
        let path = ws.file("broken.md", text);
        let error = ws.failure_json(&["import", &path], "", 2);
        assert!(
            error["message"].as_str().unwrap().contains(message),
            "{error}"
        );
    }
    assert!(!ws.system_dir("broken").exists());
    ws.failure_json(&["import", "gone.md"], "", 3);

    // A folder that somebody else made is never written to.
    fs::create_dir_all(ws.system_dir("taken")).unwrap();
    ws.failure_json(&["import", "-", "--slug", "taken"], tokens, 2);
    assert!(files_in(&ws.system_dir("taken")).is_empty());
}

#[test]
fn export_design_md_prints_a_file_that_imports_the_same() {
    let ws = Workspace::new();
    let path = ws.file("DESIGN.md", DESIGN_MD);
    ws.run(&["import", &path]).assert().success();
    let before = files_in(ws.work.path());

    let value = ws.success_json(&["export", "night-day", "--format", "design-md", "--json"]);
    assert_eq!(value["slug"], "night-day");
    assert_eq!(value["format"], "design-md");
    assert_eq!(value["notes"], serde_json::json!([]));
    let content = value["content"].as_str().unwrap();
    assert!(
        content.contains("- Keep `{colors.brand}` for one action."),
        "{content}"
    );

    ws.bind("night-day");
    let assert = ws
        .run(&["export", "--format", "design-md"])
        .assert()
        .success();
    assert_eq!(
        String::from_utf8_lossy(&assert.get_output().stdout),
        content
    );
    assert!(assert.get_output().stderr.is_empty());
    assert_eq!(files_in(ws.work.path()), before, "loom writes no file");

    let mut diff = ws.run(&["diff", "night-day", "--fresh", "-"]);
    let assert = diff.write_stdin(content).assert().success();
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    assert!(
        stdout.contains("three-way") && stdout.contains("no changes"),
        "{stdout}"
    );

    ws.failure_json(&["export", "gone", "--format", "design-md"], "", 3);
    ws.run(&["export", "night-day"]).assert().code(2);

    // The starter has recipes and a shadow, which the YAML cannot hold.
    ws.init("starter");
    let assert = ws
        .run(&["export", "starter", "--format", "design-md"])
        .assert()
        .success();
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr).to_string();
    assert!(
        stdout.contains("## Components") && stdout.contains("(`button`)"),
        "{stdout}"
    );
    assert!(stderr.contains("in the prose only"), "{stderr}");
}

#[test]
fn diff_design_md_shows_what_moved_and_keeps_edits() {
    let ws = Workspace::new();
    let path = ws.file("DESIGN.md", DESIGN_MD);
    ws.run(&["import", &path]).assert().success();
    let dir = ws.system_dir("night-day");

    // Somebody tunes a token and a rule in Loom.
    let css = read(dir.join("tokens.css")).replace("--radius-md: 8px", "--radius-md: 10px");
    fs::write(dir.join("tokens.css"), css).unwrap();
    let config = read(dir.join("loom.yaml")).replace("one action.", "one action per view.");
    fs::write(dir.join("loom.yaml"), config).unwrap();

    // The DESIGN.md moves on.
    let next = DESIGN_MD
        .replace("#5e6ad2", "#4455cc")
        .replace("ink: \"#eeeeee\"", "ink: \"#dddddd\"")
        .replace("  sm: 8px", "  sm: 8px\n  lg: 24px")
        .replace("- Don't add shadows.", "- Don't center body text.");
    let next = ws.file("next.md", &next);
    let args = ["diff", "night-day", "--fresh", &next, "--json"];
    let before = files_in(&ws.loom_home());
    let value = ws.success_json(&args);
    assert_eq!(files_in(&ws.loom_home()), before, "a diff changes nothing");
    assert_eq!(value["mode"], "three-way");
    let report = &value["report"];
    assert_eq!(report["changed"][0]["new_value"], "#4455cc", "{report}");
    assert_eq!(
        report["added"],
        serde_json::json!([["--spacing-lg", "24px"]])
    );
    assert_eq!(report["preserved_overrides"][0]["human_value"], "10px");
    assert_eq!(value["dark"]["changed"][0]["name"], "--color-ink");
    let shadows = serde_json::json!([{ "polarity": "dont", "text": "Don't add shadows." }]);
    let center = serde_json::json!([{ "polarity": "dont", "text": "Don't center body text." }]);
    assert_eq!(value["rules"]["removed"], shadows);
    assert_eq!(value["rules"]["added"], center);

    let assert = ws
        .run(&[
            "diff",
            "night-day",
            "--fresh",
            &next,
            "--apply",
            "--write-audit",
        ])
        .assert()
        .success();
    let stdout = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    assert!(
        stdout.contains("+ Don't: Don't center body text."),
        "{stdout}"
    );
    assert!(stdout.contains("changes in the dark theme"), "{stdout}");
    let audit = read(dir.join("RE-MELT.md"));
    assert!(audit.contains("dark theme") && audit.contains("- Don't: Don't add shadows."));

    let css = read(dir.join("tokens.css"));
    for line in [
        "--color-brand: #4455cc;",
        "--color-ink: #dddddd;",
        "--radius-md: 10px;",
        "--spacing-lg: 24px;",
    ] {
        assert!(css.contains(line), "{line} in {css}");
    }
    let config = read(dir.join("loom.yaml"));
    assert!(config.contains("one action per view.") && config.contains("center body text"));
    assert!(!config.contains("add shadows"), "{config}");
    assert_eq!(read(dir.join("DESIGN.imported.md")), read(&next));

    // Applied once, it is not news again, and the edits are still known.
    let value = ws.success_json(&args);
    assert_eq!(value["report"]["changed"], serde_json::json!([]));
    assert_eq!(value["dark"]["changed"], serde_json::json!([]));
    assert_eq!(
        value["rules"],
        serde_json::json!({ "added": [], "removed": [] })
    );
    assert_eq!(
        value["report"]["preserved_overrides"][0]["human_value"],
        "10px"
    );
    ws.run(&["doctor"]).assert().success();
}

#[test]
fn diff_design_md_only_adds_to_a_system_from_elsewhere() {
    let ws = Workspace::new();
    ws.init("starter");
    let rules = read(ws.system_dir("starter").join("loom.yaml"));
    let path = ws.file("DESIGN.md", DESIGN_MD);
    let value = ws.success_json(&["diff", "starter", "--fresh", &path, "--json"]);
    assert_eq!(value["mode"], "two-way");
    assert_eq!(value["rules"]["added"].as_array().unwrap().len(), 2);
    assert_eq!(value["rules"]["removed"], serde_json::json!([]));
    assert_eq!(read(ws.system_dir("starter").join("loom.yaml")), rules);

    let url = "https://example.com/DESIGN.md?raw=1";
    let error = ws.failure_json(&["diff", "starter", "--fresh", url], "", 2);
    assert!(error["fix"].as_str().unwrap().contains("curl"), "{error}");
    ws.failure_json(&["diff", "starter", "--fresh", "gone.md"], "", 3);

    // `.md` is also the domain of a country. With no browser tool on `PATH`,
    // exit 4 shows that loom took this one for a site.
    let empty_path = tempfile::tempdir().unwrap();
    ws.run(&["diff", "starter", "--fresh", "https://point.md"])
        .env("PATH", empty_path.path())
        .assert()
        .code(4);
}

#[test]
fn diff_design_md_keeps_the_tokens_that_others_point_to() {
    let ws = Workspace::new();
    let file = |name: &str, colors: &str| {
        ws.file(
            name,
            &format!("---\nname: A\ncolors: {{ {colors} }}\n---\n"),
        )
    };
    let path_of = |slug: &str| ws.system_dir(slug).join("tokens.css");
    let edit = |slug: &str, from: &str, to: &str| {
        let css = read(path_of(slug));
        assert!(css.contains(from), "{from} in {css}");
        fs::write(path_of(slug), css.replace(from, to)).unwrap();
    };
    let apply = |slug: &str, path: &str| {
        ws.success_json(&["diff", slug, "--fresh", path, "--apply", "--json"])
    };
    let nothing = |report: &Value| {
        for kind in ["added", "removed", "changed", "renamed", "conflicts"] {
            assert_eq!(report[kind], serde_json::json!([]), "{kind} in {report}");
        }
    };

    // `--color-old` keeps its name, and the token that needs `--color-brand` gets it.
    let css = ws.file("own.css", ":root { --color-old: red; }");
    ws.run(&["import", &css, "--slug", "own"])
        .assert()
        .success();
    let path = file("brand.md", "brand: red, link: '{colors.brand}'");
    apply("own", &path);
    let css = read(path_of("own"));
    for line in [
        "--color-old: red;",
        "--color-brand: red;",
        "--color-link: var(--color-brand);",
    ] {
        assert!(css.contains(line), "{line} in {css}");
    }
    nothing(&apply("own", &path)["report"]);

    // Somebody deleted `--color-ink`, and the next file points a new token at it.
    let path = file(
        "first.md",
        "ink: blue, light: { page: white, tint: red }, dark: { page: black, tint: pink }",
    );
    ws.run(&["import", &path, "--slug", "cut"])
        .assert()
        .success();
    edit("cut", "  --color-ink: blue;\n", "");
    // They also point a token and some text of their own at others.
    edit(
        "cut",
        "  --color-page: white;",
        "  --color-page: white;\n  --color-mine: var(--color-tint);\n  --label: \"var(--color-gone)\";",
    );
    let next = file(
        "second.md",
        "ink: blue, link: '{colors.ink}', light: { page: white }, dark: { page: black }",
    );
    let value = apply("cut", &next);
    let css = read(path_of("cut"));
    let (light, dark) = css.split_once("[data-theme").unwrap();
    for line in [
        "--color-ink: blue;",
        "--color-link: var(--color-ink);",
        "--color-mine: var(--color-tint);",
        "--color-tint: red;",
        "--label: \"var(--color-gone)\";",
    ] {
        assert!(light.contains(line), "{line} in {css}");
    }
    assert!(dark.contains("--color-tint: pink;"), "{css}");
    let report = &value["report"];
    assert_eq!(report["removed"], serde_json::json!([]), "{report}");
    assert_eq!(report["added"][0][0], "--color-ink", "{report}");
    assert_eq!(report["preserved_overrides"][0]["name"], "--color-tint");

    // Nothing in the system was made up, so the file can still change all of it.
    let again = apply("cut", &next);
    nothing(&again["report"]);
    nothing(&again["dark"]);
    let green = file(
        "third.md",
        "ink: blue, link: green, light: { page: white }, dark: { page: black }",
    );
    apply("cut", &green);
    assert!(read(path_of("cut")).contains("--color-link: green;"));
    ws.run(&["doctor"]).assert().success();

    // Two sides that are fine on their own can point at each other.
    let two = file("two.md", "a: red, b: blue");
    ws.run(&["import", &two, "--slug", "two"])
        .assert()
        .success();
    edit("two", "--color-a: red", "--color-a: var(--color-b)");
    let circle = file("circle.md", "a: red, b: '{colors.a}'");
    let shown = ws.success_json(&["diff", "two", "--fresh", &circle, "--json"]);
    assert_eq!(shown["notes"][0]["path"], "--color-a", "{shown}");
    let before = files_in(&ws.system_dir("two"));
    let error = ws.failure_json(&["diff", "two", "--fresh", &circle, "--apply"], "", 2);
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("`--color-a`, `--color-b`"), "{error}");
    assert_eq!(files_in(&ws.system_dir("two")), before);
}

#[test]
fn diff_apply_refuses_what_it_would_lose() {
    let ws = Workspace::new();
    let path = ws.file("DESIGN.md", DESIGN_MD);
    ws.run(&["import", &path]).assert().success();
    let dir = ws.system_dir("night-day");
    let css = read(dir.join("tokens.css"));

    // A value for one theme or one part of a page is not the value of the token.
    let scoped = format!("{css}\n.sepia {{ --color-ink: brown; }}\n");
    fs::write(dir.join("tokens.css"), &scoped).unwrap();
    let before = files_in(&dir);
    let value = ws.success_json(&["diff", "night-day", "--fresh", &path, "--json"]);
    assert_eq!(
        value["report"]["preserved_overrides"],
        serde_json::json!([])
    );
    let css_file = ws.file("next.css", ":root { --color-ink: #222; }");
    for fresh in [&path, &css_file] {
        let args = [
            "diff",
            "night-day",
            "--fresh",
            fresh,
            "--apply",
            "--write-audit",
        ];
        let error = ws.failure_json(&args, "", 2);
        assert!(
            error["message"].as_str().unwrap().contains("`.sepia`"),
            "{error}"
        );
    }
    assert_eq!(files_in(&dir), before);
    // So is one that holds in most browsers, or that a theme does not have.
    for (rule, named) in [
        (
            "@supports (color: oklch(0 0 0)) { :root { --color-ink: brown; } }",
            "`@supports",
        ),
        (
            "@layer base { :root { --color-ink: brown; } }",
            "`@layer base",
        ),
        (
            ":root:not(.sepia) { --color-ink: brown; }",
            "`:root:not(.sepia)`",
        ),
        (":root, .card { --color-ink: brown; }", "`:root, .card`"),
        (
            ".light { --color-glow: brown; }",
            "`--color-glow` in the light theme only",
        ),
    ] {
        fs::write(dir.join("tokens.css"), format!("{css}\n{rule}\n")).unwrap();
        let before = files_in(&dir);
        let error = ws.failure_json(&["diff", "night-day", "--fresh", &path, "--apply"], "", 2);
        assert!(
            error["message"].as_str().unwrap().contains(named),
            "{error}"
        );
        assert_eq!(files_in(&dir), before);
    }

    // A system that cannot be drawn afterwards is not half updated either.
    fs::write(dir.join("tokens.css"), &css).unwrap();
    let artifact = dir.join("artifacts/bad.html");
    fs::create_dir_all(dir.join("artifacts")).unwrap();
    fs::write(&artifact, b"\xff").unwrap();
    let before = files_in(&dir);
    let next = ws.file("next.md", &DESIGN_MD.replace("#5e6ad2", "#4455cc"));
    ws.failure_json(&["diff", "night-day", "--fresh", &next, "--apply"], "", 2);
    assert_eq!(files_in(&dir), before);
    fs::remove_file(&artifact).unwrap();
    fs::create_dir_all(dir.join("components")).unwrap();
    fs::write(dir.join("components/components.yaml"), "garbage: 1\n").unwrap();
    let before = files_in(&dir);
    ws.failure_json(&["diff", "night-day", "--fresh", &next, "--apply"], "", 2);
    assert_eq!(files_in(&dir), before);

    // Neither is one that a file with no usable value would empty.
    let empty = ws.file("empty.md", "---\ncolors: { ink: '{colors.ink}' }\n---\n");
    let error = ws.failure_json(&["diff", "night-day", "--fresh", &empty, "--apply"], "", 2);
    assert!(
        error["message"].as_str().unwrap().contains("in a circle"),
        "{error}"
    );
    assert_eq!(files_in(&dir), before);
}

#[test]
fn design_md_rules_stay_apart_from_the_rules_of_others() {
    let ws = Workspace::new();
    let global = "version: 1\nrules:\n  do:\n  - id: do-use-gradients\n    text: Keep the internal brand.\n    enforce: { kind: forbid_css_prop, prop: opacity }\n";
    fs::create_dir_all(ws.loom_home()).unwrap();
    fs::write(ws.loom_home().join("loom.yaml"), global).unwrap();
    let file = |name: &str, rules: &str| {
        let text =
            format!("---\nname: Acme\ncolors: {{ ink: red }}\n---\n## Do's and Don'ts\n{rules}");
        ws.file(name, &text)
    };
    let guidance = |id: &str| {
        let rules = ws.success_json(&["rules", "acme", "--json"]).to_string();
        assert!(rules.contains("Keep the internal brand."), "{rules}");
        assert!(rules.contains(id), "{id} in {rules}");
    };

    // The global rule keeps its text, and its check does not reach the new one.
    let first = file("DESIGN.md", "- Use gradients.\n");
    ws.run(&["import", &first]).assert().success();
    guidance("do-use-gradients-2");
    let exported = ws.success_json(&["export", "acme", "--format", "design-md", "--json"]);
    assert_eq!(exported["notes"], serde_json::json!([]));

    // Somebody writes the same words as a rule of their own. It stays.
    let config = ws.system_dir("acme").join("loom.yaml");
    let own = read(&config).replace(
        "    text: Use gradients.\n",
        "    text: Use gradients.\n  - id: local\n    text: Use gradients.\n",
    );
    fs::write(&config, own).unwrap();
    let none = file("none.md", "- Use space.\n");
    ws.run(&["diff", "acme", "--fresh", &none, "--apply"])
        .assert()
        .success();
    let rules = read(&config);
    assert!(
        rules.contains("id: local") && !rules.contains("gradients-2"),
        "{rules}"
    );

    // A diff picks the id with the same care.
    ws.run(&["diff", "acme", "--fresh", &first, "--apply"])
        .assert()
        .success();
    let own = read(&config).replace("  - id: local\n    text: Use gradients.\n", "");
    fs::write(&config, own).unwrap();
    ws.run(&["diff", "acme", "--fresh", &none, "--apply"])
        .assert()
        .success();
    ws.run(&["diff", "acme", "--fresh", &first, "--apply"])
        .assert()
        .success();
    guidance("do-use-gradients-2");

    // An export has none of the words that a system rule takes from a global one.
    let mut own = read(&config);
    own.truncate(own.find("rules:").unwrap());
    own.push_str("rules:\n  do:\n  - id: do-use-gradients\n    enforce: { kind: forbid_css_prop, prop: display }\n");
    fs::write(&config, own).unwrap();
    let exported = ws.success_json(&["export", "acme", "--format", "design-md", "--json"]);
    assert!(!exported.to_string().contains("internal"), "{exported}");
    assert_eq!(exported["notes"][0]["reason"], "a rule with no text");
    let own = read(&config).replace("do-use-gradients", "legend-required-for-gaps");
    fs::write(&config, own).unwrap();
    let exported = ws.success_json(&["export", "acme", "--format", "design-md", "--json"]);
    assert_eq!(
        exported["notes"][0]["reason"], "a rule with no text",
        "{exported}"
    );
}

#[test]
fn import_legacy_is_non_destructive_and_seeds_rules() {
    let ws = Workspace::new();
    let legacy = ws.work.path().join("legacy/penny");
    let design_system = legacy.join("design-system");
    fs::create_dir_all(&design_system).unwrap();
    fs::create_dir_all(legacy.join("artifacts")).unwrap();
    fs::create_dir_all(legacy.join("critic")).unwrap();
    fs::create_dir_all(legacy.join("evaluations")).unwrap();
    fs::create_dir_all(legacy.join(".git")).unwrap();
    fs::create_dir_all(legacy.join(".firecrawl")).unwrap();

    fs::write(
        design_system.join("tokens.css"),
        ":root { --color-text: #35333a; --color-bg: #f9f5f2; --space-1: 4px; }\n",
    )
    .unwrap();
    fs::write(
        design_system.join("components.md"),
        "# Penny\n\n## Usage rules (do / don't)\n\n- **Do** use tabular nums on money.\n- **Don't** invent status colours.\n",
    )
    .unwrap();
    fs::write(design_system.join("PROVENANCE.md"), "# provenance\n").unwrap();
    fs::write(design_system.join("AUDIT.md"), "# audit\n").unwrap();
    fs::write(
        design_system.join("style-guide.html"),
        "<html>legacy</html>",
    )
    .unwrap();
    fs::write(legacy.join("artifacts/home.html"), "<html>home</html>").unwrap();
    fs::write(legacy.join("critic/notes.md"), "notes\n").unwrap();
    fs::write(legacy.join("evaluations/score.md"), "score\n").unwrap();
    fs::write(legacy.join(".git/config"), "git\n").unwrap();
    fs::write(legacy.join(".firecrawl/x"), "firecrawl\n").unwrap();

    ws.run(&[
        "import",
        legacy.to_str().unwrap(),
        "--slug",
        "penny",
        "--json",
    ])
    .assert()
    .success();

    let system = ws.system_dir("penny");
    assert!(system.join("tokens.css").is_file());
    assert!(system.join("tokens.json").is_file());
    assert!(system.join("components.md").is_file());
    assert!(system.join("PROVENANCE.md").is_file());
    assert!(system.join("AUDIT.md").is_file());
    assert!(system.join("style-guide.html").is_file());
    assert!(system.join("style-guide.legacy.html").is_file());
    assert!(system.join("artifacts/home.html").is_file());
    assert!(system.join("critic/notes.md").is_file());
    assert!(system.join("evaluations/score.md").is_file());
    assert!(!system.join(".git").exists(), "must skip .git");
    assert!(!system.join(".firecrawl").exists(), "must skip .firecrawl");

    // The source is untouched.
    assert!(design_system.join("tokens.css").is_file());
    assert!(legacy.join("artifacts/home.html").is_file());

    // Rules were seeded from components.md.
    let context = ws.success_json(&["context", "penny", "--json"]);
    let do_rules = context["rules"]["do"].as_array().unwrap();
    let dont_rules = context["rules"]["dont"].as_array().unwrap();
    assert!(do_rules.iter().any(|rule| rule["text"]
        .as_str()
        .is_some_and(|text| text.contains("tabular"))));
    assert!(dont_rules.iter().any(|rule| rule["text"]
        .as_str()
        .is_some_and(|text| text.contains("invent"))));
}

#[test]
fn rules_and_doctor_are_machine_readable() {
    let ws = Workspace::new();
    ws.init("demo");

    let rules = ws.success_json(&["rules", "demo", "--json"]);
    assert_eq!(rules["slug"], "demo");
    assert!(!rules["do"].as_array().unwrap().is_empty());
    assert!(rules["counts"]["enforced"].as_u64().unwrap() >= 1);

    let doctor = ws.success_json(&["doctor", "--json"]);
    assert_eq!(doctor["ok"], Value::Bool(true));
    assert_eq!(doctor["errors"], 0);
    assert!(doctor["checks"].as_array().unwrap().len() >= 2);
}

const BUTTON_CSS: &str = "/* Button recipe */\n.demo-button { font-family: var(--font-1); padding: var(--space-2) var(--space-3);\n  border-radius: var(--radius-1); background: var(--color-primary); color: var(--color-surface);\n  border: 0; }\n.demo-button:hover, .demo-button.is-hover { background: var(--color-text); }\n";
const BUTTON_HTML: &str = "<div class=\"loom-specimen-row\"><p class=\"loom-specimen-label\">primary</p>\n<button class=\"demo-button\" type=\"button\">Save</button>\n<button class=\"demo-button is-hover\" type=\"button\">Save</button></div>\n";

fn write_components(ws: &Workspace, slug: &str, manifest: &str, files: &[(&str, &str)]) {
    let dir = ws.system_dir(slug).join("components");
    fs::create_dir_all(&dir).unwrap();
    fs::write(dir.join("components.yaml"), manifest).unwrap();
    for (name, body) in files {
        fs::write(dir.join(name), body).unwrap();
    }
}

fn demo_with_button(ws: &Workspace) {
    ws.init("demo");
    ws.bind("demo");
    write_components(
        ws,
        "demo",
        "version: 1\nprefix: demo\ncanvas: --color-bg\nsource: { package: demo-ui, ref: abc123 }\ncomponents:\n  - name: button\n    title: Button\n    summary: \"Use for every action. One primary per view.\"\n    import: \"import { Button } from 'demo-ui'\"\n    code: '<Button>Save</Button>'\n    root: demo-button\n    variants: [primary]\n    states: [hover]\n    notes: [\"Never two primaries side by side.\"]\n",
        &[("button.css", BUTTON_CSS), ("button.html", BUTTON_HTML)],
    );
}

#[test]
fn component_lists_prints_and_bundles_recipes() {
    let ws = Workspace::new();
    demo_with_button(&ws);

    let listed = ws.success_json(&["component", "--json"]);
    assert_eq!(listed["slug"], "demo");
    assert_eq!(listed["source"]["ref"], "abc123");
    let entry = &listed["components"][0];
    assert_eq!(entry["name"], "button");
    assert_eq!(entry["rule"], "Use for every action.");
    assert_eq!(entry["root"], "demo-button");
    assert!(entry.get("css").is_none(), "list stays compact");

    let detail = ws.success_json(&["component", "button", "--json"]);
    assert_eq!(detail["css"], BUTTON_CSS);
    assert_eq!(detail["html"], BUTTON_HTML);
    assert_eq!(detail["notes"][0], "Never two primaries side by side.");

    let css = ws.run(&["component", "button", "--css"]).assert().success();
    assert_eq!(
        String::from_utf8_lossy(&css.get_output().stdout),
        BUTTON_CSS
    );
    let html = ws
        .run(&["component", "button", "--html"])
        .assert()
        .success();
    assert_eq!(
        String::from_utf8_lossy(&html.get_output().stdout),
        BUTTON_HTML
    );

    let bundle = ws.run(&["component", "--css"]).assert().success();
    let bundle = String::from_utf8_lossy(&bundle.get_output().stdout).to_string();
    assert!(bundle.contains("/* --- component: button --- */"));
    assert!(bundle.contains(".demo-button:hover"));
    let bundle_json = ws.success_json(&["component", "--css", "--json"]);
    assert_eq!(bundle_json["names"][0], "button");

    // unknown name → not found (3), listing the known ones in the fix
    let assert = ws.run(&["component", "card", "--json"]).assert().code(3);
    let err = parse_json(&assert.get_output().stdout);
    assert!(err["error"]["fix"].as_str().unwrap().contains("button"));
    // --html needs a name
    ws.run(&["component", "--html"]).assert().code(2);
}

#[test]
fn component_errors_follow_the_exit_code_contract() {
    let ws = Workspace::new();
    ws.init_tokens_only("bare");
    // a system with no recipes lists none, but asking for one is not-found
    let listed = ws.success_json(&["component", "--system", "bare", "--json"]);
    assert!(listed["components"].as_array().unwrap().is_empty());
    ws.run(&["component", "button", "--system", "bare"])
        .assert()
        .code(3);
    ws.run(&["component", "--css", "--system", "bare"])
        .assert()
        .code(3);

    // invalid manifest → config error (2)
    ws.init_tokens_only("broken");
    write_components(
        &ws,
        "broken",
        "version: 1\ncomponents:\n  - name: Button\n    title: Button\n    summary: x\n",
        &[],
    );
    let assert = ws
        .run(&["component", "--system", "broken", "--json"])
        .assert()
        .code(2);
    let err = parse_json(&assert.get_output().stdout);
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("components[0].name"));

    // unknown key → config error (2)
    write_components(
        &ws,
        "broken",
        "version: 1\ncomponents:\n  - name: button\n    title: Button\n    summary: x\n    colour: red\n",
        &[],
    );
    ws.run(&["component", "--system", "broken"])
        .assert()
        .code(2);

    // a level that does not exist → config error (2) that names the real ones
    write_components(
        &ws,
        "broken",
        "version: 1\ncomponents:\n  - name: home\n    level: screen\n    title: Home\n    summary: x\n",
        &[],
    );
    let assert = ws
        .run(&["component", "--system", "broken", "--json"])
        .assert()
        .code(2);
    let err = parse_json(&assert.get_output().stdout);
    let message = err["error"]["message"].as_str().unwrap();
    assert!(
        message.contains("`component`") && message.contains("`page`"),
        "{message}"
    );

    // manifest entry without its files → config error (2)
    write_components(
        &ws,
        "broken",
        "version: 1\ncomponents:\n  - name: button\n    title: Button\n    summary: x\n",
        &[],
    );
    let assert = ws
        .run(&["component", "--system", "broken", "--json"])
        .assert()
        .code(2);
    let err = parse_json(&assert.get_output().stdout);
    assert!(err["error"]["message"]
        .as_str()
        .unwrap()
        .contains("button.css"));
}

fn recipe_names(list: &Value) -> Vec<&str> {
    list.as_array()
        .expect("a list of recipes")
        .iter()
        .map(|recipe| recipe["name"].as_str().expect("name"))
        .collect()
}

const STARTER_PAGES: [&str; 5] = ["page-shell", "page-header", "list", "form", "empty-state"];

#[test]
fn page_recipes_are_listed_apart_from_components() {
    let ws = Workspace::new();
    ws.init("demo");

    let index = ws.success_json(&["context", "demo", "--json"]);
    assert_eq!(recipe_names(&index["pages"]), STARTER_PAGES);
    assert_eq!(recipe_names(&index["components"]), ["button", "text-field"]);
    assert_eq!(
        index["pages"][0],
        serde_json::json!({
            "name": "page-shell",
            "root": "ui-shell",
            "rule": "Start every screen here: navigation and one main column."
        })
    );
    for args in [&["context", "demo"][..], &["context", "demo", "--full"]] {
        let human = ws.run(args).assert().success();
        let human = String::from_utf8_lossy(&human.get_output().stdout).to_string();
        let pages = human.find("## Pages (5)").expect("pages");
        let components = human.find("## Components (2)").expect("components");
        let page = human.find("- page-shell ").expect("page-shell");
        assert!(pages < page && page < components, "{human}");
        assert!(components < human.find("- button ").expect("button"));
    }
    for (name, level) in [("list", "page"), ("button", "component")] {
        let detail = ws.run(&["component", name, "--system", "demo"]).assert();
        let detail = String::from_utf8_lossy(&detail.success().get_output().stdout).to_string();
        assert!(
            detail.contains(&format!("\nlevel:    {level}\n")),
            "{detail}"
        );
    }

    let full = ws.success_json(&["context", "demo", "--full", "--json"]);
    let listed = ws.success_json(&["component", "--system", "demo", "--json"]);
    for recipes in [&full["components"], &listed["components"]] {
        for recipe in recipes.as_array().unwrap() {
            let page = STARTER_PAGES.contains(&recipe["name"].as_str().unwrap());
            assert_eq!(recipe["level"], if page { "page" } else { "component" });
        }
    }
    let human = ws
        .run(&["component", "--system", "demo"])
        .assert()
        .success();
    let human = String::from_utf8_lossy(&human.get_output().stdout).to_string();
    assert!(human.contains("pages · demo · 5\n  page-shell "), "{human}");
    assert!(
        human.contains("components · demo · 2\n  button "),
        "{human}"
    );
}

#[test]
fn starter_pages_pass_the_strict_gate_in_both_themes_at_both_widths() {
    let ws = Workspace::new();
    ws.init("demo");
    let created = ws.success_json(&["new", "artboard", "pages", "--system", "demo", "--json"]);
    let path = created["path"].as_str().unwrap();
    let mut frames = String::new();
    for page in STARTER_PAGES {
        let recipe = ws.success_json(&["component", page, "--system", "demo", "--json"]);
        for frame in ["phone", "phone dark", "desktop", "desktop dark"] {
            let html = recipe["html"].as_str().unwrap();
            frames.push_str(&format!(
                "<div class=\"{frame}\"><div class=\"screen\">{html}</div></div>\n"
            ));
        }
    }
    let board = read(path);
    assert!(board.contains(".desktop { width: 1280px;"), "{board}");
    fs::write(path, board.replace("<footer", &format!("{frames}<footer"))).unwrap();
    let report = ws.success_json(&["check", "artboard/pages", "--strict", "--json"]);
    assert_eq!(report["ok"], true);
    assert_eq!(report["violations"], serde_json::json!([]));

    let index = ws.success_json(&["show", "demo", "--json"]);
    assert_eq!(index["components"].as_array().unwrap().len(), 7);
    for recipe in index["components"].as_array().unwrap() {
        assert_eq!(recipe["ok"], true, "{recipe}");
    }
}

#[test]
fn recipe_roots_and_specimen_ids_stay_local_to_the_guide_preview() {
    let ws = Workspace::new();
    ws.init("demo");
    let css = ":root { --demo-action: var(--color-primary); }\n.demo-button { background: var(--demo-action); }";
    let specimen = r#"<input id="rules"><button class="demo-button">Save</button>"#;
    write_components(
        &ws,
        "demo",
        "version: 1\ncomponents:\n  - name: button\n    title: Button\n    summary: Save changes.\n",
        &[("button.css", css), ("button.html", specimen)],
    );
    let opened = ws.success_json(&["open", "demo", "--regenerate", "--no-open", "--json"]);
    assert_eq!(opened["check_pass"], true);
    let guide = read(ws.system_dir("demo").join("style-guide.html"));
    assert!(guide.contains(specimen));
    assert!(guide.contains(r##"href="#rules""##));
    assert!(guide.contains(":scope > #components > .sg-comp"));
    assert!(guide.contains(
        "sections.find(section => section.id === id || section.firstElementChild.id === id)"
    ));
    assert!(guide.contains(".sg-box { --demo-action: var(--color-primary); }"));
    assert_eq!(
        read(ws.system_dir("demo").join("components/button.css")),
        css
    );
}

#[test]
fn context_new_show_and_style_guide_use_the_recipes() {
    let ws = Workspace::new();
    demo_with_button(&ws);

    let context = ws.success_json(&["context", "--json"]);
    assert_eq!(
        context["components"],
        serde_json::json!([
            { "name": "button", "root": "demo-button", "rule": "Use for every action." }
        ])
    );
    let human = ws.run(&["context"]).assert().success();
    let human = String::from_utf8_lossy(&human.get_output().stdout).to_string();
    assert!(human.contains("## Components (1)"));
    assert!(human.contains("- button `.demo-button` — Use for every action."));

    // artboards carry the recipe CSS and the real system slug, and still pass
    let created = ws.success_json(&["new", "artboard", "home", "--json"]);
    let artifact = created["path"].as_str().unwrap().to_string();
    let board = read(&artifact);
    assert!(board.contains(".demo-button:hover, .demo-button.is-hover"));
    assert!(board.contains("~/.loom/systems/demo/tokens.css"));
    assert!(!board.contains("__COMPONENTS__"));
    assert_eq!(
        board.matches("--color-primary: #4f46e5").count(),
        1,
        "tokens inlined once"
    );
    ws.run(&["check", &artifact]).assert().code(0);

    // the style guide shows the recipe, on the manifest's canvas token, and passes
    let opened = ws.success_json(&["open", "demo", "--no-open", "--regenerate", "--json"]);
    assert_eq!(opened["check_pass"], Value::Bool(true));
    let guide = read(ws.system_dir("demo").join("style-guide.html"));
    assert_eq!(guide.matches("id=\"component-button\"").count(), 1);
    assert_eq!(guide.matches("href=\"#component-button\"").count(), 1);
    assert!(guide.contains("@scope (.sg-frame)"));
    ws.run(&[
        "check",
        ws.system_dir("demo")
            .join("style-guide.html")
            .to_str()
            .unwrap(),
        "--system",
        "demo",
        "--strict",
    ])
    .assert()
    .success();
    assert!(guide.contains("<button class=\"demo-button is-hover\""));
    assert!(guide.contains(".sg-specimen { background: var(--color-bg); }"));
    assert!(guide.contains("demo-ui @ abc123"));
    assert!(
        !guide.contains("Primary action"),
        "generic preview replaced"
    );

    let show = ws.success_json(&["show", "--json"]);
    assert_eq!(show["components"][0]["name"], "button");
    assert_eq!(show["components"][0]["ok"], Value::Bool(true));

    // an off-system recipe is caught by doctor and show, and fails the guide
    let dir = ws.system_dir("demo").join("components");
    fs::write(dir.join("button.css"), ".demo-button { color: #ff00aa; }\n").unwrap();
    let show = ws.success_json(&["show", "--json"]);
    assert_eq!(show["components"][0]["ok"], Value::Bool(false));
    let doctor = ws.run(&["doctor", "--json"]).assert();
    let doctor = parse_json(&doctor.get_output().stdout);
    let check = doctor["checks"]
        .as_array()
        .unwrap()
        .iter()
        .find(|c| c["name"] == "components demo")
        .expect("components check");
    assert_eq!(check["status"], "warn");
    let opened = ws.success_json(&["open", "demo", "--no-open", "--json"]);
    assert_eq!(
        opened["generated"],
        Value::Bool(true),
        "recipe edit makes the guide stale"
    );
    assert_eq!(opened["check_pass"], Value::Bool(false));
}

#[test]
fn guide_previews_have_their_own_theme_and_a_reusable_command() {
    let ws = Workspace::new();
    demo_with_button(&ws);
    let tokens = ws.system_dir("demo").join("tokens.css");
    let css = read(&tokens) + "\n[data-theme=\"dark\"] { --color-bg: #111827; }\n";
    fs::write(&tokens, css).unwrap();
    let opened = ws.success_json(&["open", "demo", "--no-open", "--regenerate", "--json"]);
    assert_eq!(opened["check_pass"], Value::Bool(true));
    let guide = read(ws.system_dir("demo").join("style-guide.html"));

    // the preview theme is set on each example, never on the page
    assert!(guide.contains("<html lang=\"en\" data-theme=\"light\">"));
    assert!(guide.contains("<div class=\"sg-specimen sg-box\" data-theme=\"light\">"));
    assert!(guide.contains("\n[data-theme=\"dark\"] {\n  --color-bg: #111827;\n}"));
    assert!(guide.contains("aria-label=\"Preview theme\""));

    // the printed command works from any directory
    let command = "loom component button --system demo";
    assert!(guide.contains(&format!("data-copy=\"{command}\"")));
    let args: Vec<&str> = command.split(' ').skip(1).collect();
    let printed = ws.run(&args).assert().success();
    assert!(String::from_utf8_lossy(&printed.get_output().stdout).contains(".demo-button"));
}

#[test]
fn style_guide_applies_authored_rules_to_system_content_not_loom_chrome() {
    let ws = Workspace::new();
    demo_with_button(&ws);
    // loom's chrome uses `font-weight: 700`; the recipe does not (yet).
    let cfg_path = ws.system_dir("demo").join("loom.yaml");
    let cfg = read(&cfg_path).replace(
        "  dont: []",
        "  dont:\n  - id: no-bold-700\n    text: Never 700.\n    enforce: { kind: forbid_pattern, scope: css, pattern: 'font-weight\\s*:\\s*700' }",
    );
    fs::write(&cfg_path, cfg).unwrap();

    let opened = ws.success_json(&["open", "demo", "--no-open", "--regenerate", "--json"]);
    assert_eq!(
        opened["check_pass"],
        Value::Bool(true),
        "a system rule must not fail the guide over loom's own chrome"
    );
    assert!(read(ws.system_dir("demo").join("style-guide.html")).contains("check: PASS"));

    // the same rule broken by the system's own recipe does fail the guide
    let dir = ws.system_dir("demo").join("components");
    fs::write(
        dir.join("button.css"),
        format!("{BUTTON_CSS}.demo-button {{ font-weight: 700; }}\n"),
    )
    .unwrap();
    let opened = ws.success_json(&["open", "demo", "--no-open", "--regenerate", "--json"]);
    assert_eq!(opened["check_pass"], Value::Bool(false));
    let guide = read(ws.system_dir("demo").join("style-guide.html"));
    assert!(guide.contains("check: FAIL"));
}

fn ids(menu: &Value) -> Vec<String> {
    menu["artifacts"]
        .as_array()
        .expect("artifacts array")
        .iter()
        .map(|entry| entry["id"].as_str().expect("id").to_string())
        .collect()
}

#[test]
fn new_creates_every_kind_and_the_menu_lists_them() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");
    let notes = ws.work.path().join("notes.md");
    fs::write(
        &notes,
        "# Release notes\n\n| a | b |\n|---|---|\n| 1 | 2 |\n",
    )
    .unwrap();

    let board = ws.success_json(&["new", "artboard", "home", "--json"]);
    assert_eq!(board["id"], "artboard/home");
    assert_eq!(board["system"], "demo");
    let doc = ws.success_json(&[
        "new",
        "doc",
        "notes",
        "--from",
        notes.to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(doc["title"], "Release notes");
    assert!(read(doc["path"].as_str().unwrap()).contains("<table>"));
    let diagram = ws.success_json(&["new", "diagram", "flow", "--system", "demo", "--json"]);
    assert!(read(diagram["path"].as_str().unwrap()).contains("--color-primary"));
    let other = ws.success_json(&["new", "other", "mood", "--label", "moodboard", "--json"]);
    assert_eq!(other["label"], "moodboard");

    let sidecar = read(ws.loom_home().join("artifacts/other/mood.yaml"));
    assert!(sidecar.contains("kind: other"), "{sidecar}");
    assert!(sidecar.contains("label: moodboard"), "{sidecar}");

    let project = fs::canonicalize(ws.work.path())
        .unwrap()
        .display()
        .to_string();
    assert_eq!(board["project"], project.as_str());

    let menu = ws.success_json(&["list", "--kind", "all", "--json"]);
    assert_eq!(
        ids(&menu),
        [
            "demo",
            "artboard/home",
            "doc/notes",
            "diagram/flow",
            "other/mood"
        ]
    );
    assert!(menu["warnings"].as_array().unwrap().is_empty());
    let docs = ws.success_json(&["list", "--kind", "doc", "--json"]);
    assert_eq!(ids(&docs), ["doc/notes"]);
    let mine = ws.success_json(&[
        "list",
        "--project",
        ws.work.path().to_str().unwrap(),
        "--json",
    ]);
    assert_eq!(
        ids(&mine).len(),
        5,
        "the bound system and all four artifacts"
    );
    let elsewhere = ws.home.path().to_str().unwrap().to_string();
    let theirs = ws.success_json(&["list", "--project", &elsewhere, "--json"]);
    assert!(ids(&theirs).is_empty());

    for id in ["artboard/home", "doc/notes", "diagram/flow", "other/mood"] {
        let opened = ws.success_json(&["open", id, "--no-open", "--json"]);
        assert_eq!(opened["kind"], "artifact", "{id}");
        assert!(opened["path"].as_str().unwrap().ends_with(".html"));
    }
    ws.run(&["open", "doc/missing", "--no-open"])
        .assert()
        .code(3);

    let context = ws.success_json(&["context", "demo", "--full", "--json"]);
    let names: Vec<&str> = context["artifacts"]
        .as_array()
        .unwrap()
        .iter()
        .map(|artifact| artifact["name"].as_str().unwrap())
        .collect();
    assert_eq!(names, ["home", "flow"], "stored artifacts in kind order");
}

#[test]
fn check_takes_a_stored_id_and_the_sidecar_system() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.success_json(&["new", "artboard", "home", "--system", "demo", "--json"]);

    // No binding and no --system: the sidecar names the system.
    let mut command = ws.run(&["check", "artboard/home", "--json"]);
    let report = parse_json(&command.assert().code(0).get_output().stdout);
    assert_eq!(report["ok"], Value::Bool(true));
}

#[test]
fn new_rejects_bad_input_with_usage_errors() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.bind("demo");

    for args in [
        vec!["new", "other", "mood"],
        vec!["new", "doc", "notes", "--label", "x"],
        vec!["new", "doc", "notes", "--system", "demo"],
        vec!["new", "system", "x"],
        vec!["new", "doc", "../escape"],
        vec!["new", "doc", "a", "--project", "/x", "--no-project"],
    ] {
        ws.run(&args).assert().code(2);
    }

    ws.success_json(&["new", "doc", "notes", "--json"]);
    let mut command = ws.run(&["new", "doc", "notes", "--json"]);
    let error = parse_json(&command.assert().code(2).get_output().stdout);
    assert!(error["error"]["fix"].as_str().unwrap().contains("--force"));
    ws.success_json(&["new", "doc", "notes", "--force", "--json"]);
}

#[test]
fn new_reads_stdin_and_files_under_the_git_root() {
    let ws = Workspace::new();
    let root = ws.work.path().join("repo");
    let nested = root.join("src/app");
    fs::create_dir_all(root.join(".git")).unwrap();
    fs::create_dir_all(&nested).unwrap();

    let mut command = ws.cmd();
    command
        .current_dir(&nested)
        .args(["new", "doc", "plan", "--from", "-", "--json"])
        .write_stdin("# The plan\n\nShip it.\n");
    let created = parse_json(&command.assert().success().get_output().stdout);
    assert_eq!(created["title"], "The plan");
    let root = fs::canonicalize(&root).unwrap().display().to_string();
    assert_eq!(created["project"], root.as_str());

    let detached = ws.success_json(&["new", "doc", "loose", "--no-project", "--json"]);
    assert!(detached.get("project").is_none());
}

#[test]
fn menu_lists_legacy_artboards_and_skips_bad_sidecars() {
    let ws = Workspace::new();
    ws.init("demo");
    let legacy = ws.system_dir("demo").join("artifacts/old-board.html");
    fs::write(&legacy, "<title>Old board</title>").unwrap();
    let docs = ws.loom_home().join("artifacts/doc");
    fs::create_dir_all(&docs).unwrap();
    fs::write(docs.join("bad.html"), "<p>x</p>").unwrap();
    fs::write(
        docs.join("bad.yaml"),
        "title: Bad\nkind: doc\ncolour: red\ncreated: now\n",
    )
    .unwrap();
    fs::write(
        docs.join("orphan.yaml"),
        "title: Orphan\nkind: doc\ncreated: now\n",
    )
    .unwrap();

    let menu = ws.success_json(&["list", "--kind", "all", "--json"]);
    let entries = menu["artifacts"].as_array().unwrap();
    assert_eq!(entries.len(), 2, "{menu}");
    assert_eq!(entries[1]["title"], "Old board");
    assert_eq!(entries[1]["legacy"], Value::Bool(true));
    assert_eq!(entries[1]["system"], "demo");
    let warnings = menu["warnings"].as_array().unwrap();
    assert_eq!(warnings.len(), 2, "{warnings:?}");

    // The plain listing keeps its shape: an array of systems.
    let systems = ws.success_json(&["list", "--json"]);
    assert!(systems.as_array().is_some());
}

#[test]
fn bare_snapshot_counts_artifacts_by_kind() {
    let ws = Workspace::new();
    ws.init("demo");
    ws.success_json(&["new", "doc", "notes", "--json"]);
    ws.success_json(&["new", "other", "mood", "--label", "moodboard", "--json"]);

    let snapshot = ws.success_json(&["--json"]);
    let counts: Vec<(String, u64)> = snapshot["categories"]
        .as_array()
        .unwrap()
        .iter()
        .map(|c| {
            (
                c["kind"].as_str().unwrap().to_string(),
                c["count"].as_u64().unwrap(),
            )
        })
        .collect();
    let expected: Vec<(String, u64)> = [
        ("system", 1),
        ("artboard", 0),
        ("doc", 1),
        ("diagram", 0),
        ("other", 1),
    ]
    .iter()
    .map(|(kind, count)| (kind.to_string(), *count))
    .collect();
    assert_eq!(counts, expected);

    let human = ws.cmd().assert().success();
    let human = String::from_utf8_lossy(&human.get_output().stdout).to_string();
    assert!(human.contains("artifacts · doc 1 · other 1"), "{human}");
}

/// A stand-in `agent-browser` on `PATH`, so the URL route runs with no network
/// and no real browser. Like the real tool, `screenshot` does not create
/// missing parent directories.
#[cfg(unix)]
struct FakeAgentBrowser {
    dir: TempDir,
}

#[cfg(unix)]
impl FakeAgentBrowser {
    fn new() -> Self {
        use std::os::unix::fs::PermissionsExt;

        let dir = tempfile::tempdir().expect("fake agent-browser dir");
        let script = dir.path().join("agent-browser");
        fs::write(
            &script,
            r#"#!/bin/sh
if [ "$1" = "--version" ]; then echo "agent-browser 0.0.0-fake"; exit 0; fi
shift 2
case "$1" in
  screenshot)
    if [ -n "$FAKE_AB_SCREENSHOT_FAIL" ]; then echo "screenshot broke" >&2; exit 1; fi
    printf 'png' > "$2" || exit 1
    ;;
  eval)
    cat > /dev/null
    cat "$FAKE_AB_HARVEST"
    ;;
esac
exit 0
"#,
        )
        .expect("write fake agent-browser");
        fs::set_permissions(&script, fs::Permissions::from_mode(0o755))
            .expect("make fake agent-browser executable");
        Self { dir }
    }

    fn path_env(&self) -> String {
        format!("{}:/usr/bin:/bin", self.dir.path().display())
    }
}

#[cfg(unix)]
#[test]
fn extract_from_url_saves_tokens_and_screenshot_for_a_new_system() {
    let ws = Workspace::new();
    let browser = FakeAgentBrowser::new();

    let assert = ws
        .run(&["extract", "https://example.com", "--slug", "ref", "--json"])
        .env("PATH", browser.path_env())
        .env("FAKE_AB_HARVEST", fixture("harvest.sample.json"))
        .timeout(Duration::from_secs(30))
        .assert()
        .success();
    let payload: Value = serde_json::from_slice(&assert.get_output().stdout).unwrap();

    assert_eq!(payload["mode"], "url");
    assert!(payload["tokens"].as_u64().unwrap() > 0, "{payload}");
    let screenshot = ws.system_dir("ref").join("screenshot.png");
    assert_eq!(payload["screenshot"], screenshot.display().to_string());
    assert!(screenshot.is_file());
    assert!(ws.system_dir("ref").join("tokens.css").is_file());
    // The staged copy moved into the system; nothing is left in the cache.
    assert!(!ws.loom_home().join("cache/harvests/ref-light.png").exists());
}

#[cfg(unix)]
#[test]
fn a_failed_screenshot_does_not_fail_the_harvest() {
    let ws = Workspace::new();
    let browser = FakeAgentBrowser::new();

    let assert = ws
        .run(&["extract", "https://example.com", "--slug", "ref"])
        .env("PATH", browser.path_env())
        .env("FAKE_AB_HARVEST", fixture("harvest.sample.json"))
        .env("FAKE_AB_SCREENSHOT_FAIL", "1")
        .timeout(Duration::from_secs(30))
        .assert()
        .success();
    let stderr = String::from_utf8_lossy(&assert.get_output().stderr);
    assert!(stderr.contains("no screenshot saved"), "{stderr}");
    assert!(stderr.contains("screenshot broke"), "{stderr}");
    assert!(ws.system_dir("ref").join("tokens.css").is_file());
    assert!(!ws.system_dir("ref").join("screenshot.png").exists());

    let payload = {
        let assert = ws
            .run(&["extract", "https://example.com", "--slug", "ref", "--json"])
            .env("PATH", browser.path_env())
            .env("FAKE_AB_HARVEST", fixture("harvest.sample.json"))
            .env("FAKE_AB_SCREENSHOT_FAIL", "1")
            .timeout(Duration::from_secs(30))
            .assert()
            .success();
        serde_json::from_slice::<Value>(&assert.get_output().stdout).unwrap()
    };
    assert!(payload.get("screenshot").is_none(), "{payload}");
}

#[test]
fn extract_without_agent_browser_offers_both_routes_and_writes_nothing() {
    let ws = Workspace::new();
    let empty_path = tempfile::tempdir().unwrap();

    let assert = ws
        .run(&["extract", "https://example.com", "--slug", "ref", "--json"])
        .env("PATH", empty_path.path())
        .assert()
        .code(4);
    let payload: Value = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    let error = &payload["error"];
    assert_eq!(error["kind"], "external_tool");
    let message = error["message"].as_str().unwrap();
    assert!(message.contains("not installed"), "{message}");
    let fix = error["fix"].as_str().unwrap();
    assert!(fix.contains("npm install -g agent-browser"), "{fix}");
    assert!(fix.contains("--print-harvester"), "{fix}");
    assert!(fix.contains("--from-harvest -"), "{fix}");
    assert!(!ws.system_dir("ref").exists());
}

#[test]
fn print_harvester_prints_the_in_page_script() {
    let ws = Workspace::new();

    let assert = ws.run(&["extract", "--print-harvester"]).assert().success();
    let script = String::from_utf8_lossy(&assert.get_output().stdout).to_string();
    assert!(script.contains("getComputedStyle"), "{script}");
    assert!(script.contains("JSON.stringify"), "{script}");

    let payload = ws.success_json(&["extract", "--print-harvester", "--json"]);
    assert_eq!(payload["script"].as_str().unwrap(), script);

    ws.run(&["extract", "https://example.com", "--print-harvester"])
        .assert()
        .code(2);
    ws.run(&["extract"]).assert().code(2);
}

#[test]
fn from_harvest_stdin_accepts_plain_and_quoted_json() {
    let ws = Workspace::new();
    let text = read(fixture("harvest.sample.json"));

    let assert = ws
        .run(&[
            "extract",
            "--from-harvest",
            "-",
            "--slug",
            "plain",
            "--json",
        ])
        .write_stdin(text.clone())
        .assert()
        .success();
    let payload: Value = serde_json::from_slice(&assert.get_output().stdout).unwrap();
    assert_eq!(payload["mode"], "harvest");
    assert_eq!(payload["source"], "stdin");
    let plain = read(ws.system_dir("plain").join("tokens.css"));
    assert!(plain.contains("--color-accent-1: #635bff;"), "{plain}");

    // Browser consoles hand the harvester's result back as a quoted string.
    let quoted = serde_json::to_string(&text).unwrap();
    ws.run(&["extract", "--from-harvest", "-", "--slug", "quoted"])
        .write_stdin(quoted)
        .assert()
        .success();
    assert_eq!(read(ws.system_dir("quoted").join("tokens.css")), plain);

    ws.run(&["extract", "--from-harvest", "-", "--slug", "empty"])
        .write_stdin("  \n")
        .assert()
        .code(2);
    ws.run(&["extract", "--from-harvest", "-", "--slug", "junk"])
        .write_stdin("not json")
        .assert()
        .code(2);
    assert!(!ws.system_dir("empty").exists());
    assert!(!ws.system_dir("junk").exists());
}
