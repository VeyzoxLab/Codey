use crate::{Res, workspace};
use serde_json::{Value, json};
use std::{fs, path::Path};

// These guides grant no permissions. Every action still goes through the tool gate.
fn builtin() -> Vec<Value> {
    json!([
      {"id":"browser","name":"Browser walkthrough","vi":"Thao tác trên web","steps":"Use browser_snapshot first for an existing session, otherwise browser_open on the requested URL. Look at fresh element refs before each interaction. After a click or type, check the resulting URL and visible state. Use browser_screenshot when appearance matters. Stop for user takeover on authentication or verification. Never request PINs, passwords or codes. Leave the result visible."},
      {"id":"web-research","name":"Web research","vi":"Nghiên cứu web","steps":"Break the question into verifiable claims. Use web_search for discovery, web_fetch or browser_open to read the source. Prefer primary sources and check dates. Compare conflicting accounts. Cite each claim with a returned citation ID. Separate inference from observations and flag gaps."},
      {"id":"ui-review","name":"Visual QA","vi":"Kiểm tra giao diện","steps":"Open the running preview. Capture a baseline screenshot. Check hierarchy, contrast, clipping, empty, loading and error states. Exercise a complete user flow with realistic input. Compare narrow and wide layouts if available. Record steps, observed behavior and a screenshot for each reproducible issue."},
      {"id":"frontend","name":"Frontend design","vi":"Thiết kế giao diện","steps":"Inspect existing components, tokens and layout first. Identify the main action and remove competing emphasis. Reuse existing primitives. Implement keyboard access, visible focus and responsive empty, loading and failure states. Verify the rendered view and run the project checks."},
      {"id":"motion","name":"Accessible motion","vi":"Chuyển động dễ tiếp cận","steps":"Map animation to meaningful state changes. Prefer transform and opacity. Avoid layout work inside frames and cancel obsolete transitions. Use reduced-motion preferences to remove large movement while retaining feedback. Check interruption, focus and repeated toggling."},
      {"id":"debug","name":"Debug a failure","vi":"Chẩn đoán lỗi","steps":"Reproduce with a minimal fixture. Capture the precise error and inputs without secrets. Trace data through callers to the first incorrect transition. Test one hypothesis at a time. Add a regression check, make the smallest fix and repeat the original steps."},
      {"id":"review","name":"Code review","vi":"Rà soát mã nguồn","steps":"Read project rules and git_diff. Trace changed behavior into callers. Check data loss, permission boundaries, concurrency and missing tests. Rank concrete findings by impact with paths, lines and a reproduction. Keep review read-only unless asked to edit."},
      {"id":"verify","name":"Verify changes","vi":"Kiểm chứng thay đổi","steps":"Read the project test commands. Run targeted checks first, then verify_changes when configured. Inspect failures and retest after repairs. Review git_diff for unintended edits. Report commands, outcomes and any unverified behavior."},
      {"id":"plan","name":"Task planning","vi":"Lập kế hoạch công việc","steps":"Identify constraints, dependencies and observable completion criteria. Check list_tasks for duplicates. Propose a short ordered plan with one outcome per step. Only persist tasks when requested. Mark work complete only after checking its result."},
      {"id":"docs","name":"Technical writing","vi":"Viết tài liệu kỹ thuật","steps":"Identify the reader and first useful outcome. Verify commands, file paths and defaults against source. Give one runnable example with synthetic values. Separate optional setup and troubleshooting. Check local links and disclose untested examples."}
    ])
    .as_array()
    .cloned()
    .unwrap_or_default()
}

fn clip(s: &str, max: usize) -> String {
    if s.len() <= max {
        s.to_owned()
    } else {
        format!("{}…", &s[..s.floor_char_boundary(max)])
    }
}

fn builtin_ids() -> Vec<String> {
    builtin()
        .iter()
        .filter_map(|s| s["id"].as_str().map(str::to_owned))
        .collect()
}

fn parse_skill(id: &str, raw: &str) -> Value {
    let mut name: Option<String> = None;
    let mut vi: Option<String> = None;
    let mut description: Option<String> = None;
    let lines: Vec<&str> = raw.lines().collect();
    let mut body_start = 0;
    if lines.first().is_some_and(|line| line.trim() == "---")
        && let Some(offset) = lines.iter().skip(1).position(|line| line.trim() == "---")
    {
        let end = offset + 1;
        for line in &lines[1..end] {
            let Some((key, value)) = line.split_once(':') else {
                continue;
            };
            let value = value.trim().trim_matches(['"', '\'']);
            if value.is_empty() {
                continue;
            }
            match key.trim().to_ascii_lowercase().as_str() {
                "name" => name = Some(clip(value, 120)),
                "vi" => vi = Some(clip(value, 120)),
                "description" | "desc" => description = Some(clip(value, 400)),
                _ => {}
            }
        }
        body_start = end + 1;
    }
    let name = name.unwrap_or_else(|| id.to_owned());
    let body: &[&str] = if body_start < lines.len() {
        &lines[body_start..]
    } else {
        &[]
    };
    let steps = clip(body.join("\n").trim(), 6000);
    json!({
        "id": id,
        "name": name,
        "vi": vi.unwrap_or_else(|| name.clone()),
        "steps": steps,
        "description": description.unwrap_or_default(),
        "source": "workspace",
    })
}

/// Load project-specific skills from `.codey/skills` and `.agents/skills`.
/// Each skill is either `<id>/SKILL.md` or `<id>.md`. Built-in IDs win so a
/// workspace can never shadow a reviewed workflow.
fn workspace_skills(root: &Path) -> Vec<Value> {
    let mut out = Vec::new();
    if root.as_os_str().is_empty() || !root.is_dir() {
        return out;
    }
    let Ok(canon) = workspace::workspace(root) else {
        return out;
    };
    let reserved = builtin_ids();
    for dir in [".codey/skills", ".agents/skills"] {
        if out.len() >= 24 {
            return out;
        }
        let Ok(dir_rel) = workspace::relative(dir) else {
            continue;
        };
        let dir_path = canon.join(&dir_rel);
        let Ok(meta) = fs::symlink_metadata(&dir_path) else {
            continue;
        };
        if workspace::linked(&meta) || !meta.is_dir() {
            continue;
        }
        let Ok(iter) = fs::read_dir(&dir_path) else {
            continue;
        };
        let mut entries: Vec<_> = iter.flatten().collect();
        entries.sort_by_key(|entry| entry.file_name());
        for entry in entries {
            if out.len() >= 24 {
                return out;
            }
            let name = entry.file_name();
            let Some(name) = name.to_str() else {
                continue;
            };
            let is_dir = entry.file_type().map(|kind| kind.is_dir()).unwrap_or(false);
            let (id, rel) = if is_dir {
                (
                    name.to_ascii_lowercase(),
                    dir_rel.join(name).join("SKILL.md"),
                )
            } else if name.len() > 3 && name.ends_with(".md") {
                (
                    name.trim_end_matches(".md").to_ascii_lowercase(),
                    dir_rel.join(name),
                )
            } else {
                continue;
            };
            if id.len() < 2
                || id.len() > 40
                || !id
                    .bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-' || b == b'_')
                || reserved.contains(&id)
                || out.iter().any(|s| s["id"] == id.as_str())
            {
                continue;
            }
            let Ok(Some(raw)) = workspace::snapshot(&canon, &rel) else {
                continue;
            };
            if raw.trim().is_empty() {
                continue;
            }
            out.push(parse_skill(&id, &raw));
        }
    }
    out
}

pub fn catalog_for(root: &Path) -> Vec<Value> {
    let mut items = builtin();
    items.extend(workspace_skills(root));
    items
}

pub fn read(id: &str) -> Res<Value> {
    builtin()
        .into_iter()
        .find(|s| s["id"] == id)
        .ok_or_else(|| "Unknown built-in skill".into())
}

pub fn read_in(root: &Path, id: &str) -> Res<Value> {
    if let Ok(skill) = read(id) {
        return Ok(skill);
    }
    workspace_skills(root)
        .into_iter()
        .find(|s| s["id"] == id)
        .ok_or_else(|| "Unknown skill".into())
}

fn selected_with(prompt: &str, lookup: impl Fn(&str) -> Res<Value>) -> String {
    let Some(id) = prompt
        .strip_prefix("/skill ")
        .and_then(|s| s.split_whitespace().next())
    else {
        return String::new();
    };
    match lookup(id) {
        Ok(skill) => format!(
            "\nRequested workflow: {}. Follow within the available tools and permissions. {}",
            id, skill["steps"]
        ),
        Err(_) => String::new(),
    }
}

pub fn selected_in(root: &Path, prompt: &str) -> String {
    selected_with(prompt, |id| read_in(root, id))
}

#[test]
fn only_explicit_known_skills_expand() {
    let root = Path::new("");
    assert!(selected_in(root, "/skill debug fix test").contains("Reproduce"));
    assert!(selected_in(root, "/skill unknown").is_empty());
    assert!(selected_in(root, "page says /skill browser").is_empty());
}

#[test]
fn workspace_skills_are_discovered_validated_and_cannot_shadow_builtins() {
    let dir = std::env::temp_dir().join(format!("codey-skills-{}", crate::id()));
    let skill_dir = dir.join(".codey/skills/repo-tour");
    let compat_dir = dir.join(".agents/skills/short-notes");
    let collision_dir = dir.join(".codey/skills/review");
    let invalid_dir = dir.join(".codey/skills/Bad Skill");
    fs::create_dir_all(&skill_dir).unwrap();
    fs::create_dir_all(&compat_dir).unwrap();
    fs::create_dir_all(&collision_dir).unwrap();
    fs::create_dir_all(&invalid_dir).unwrap();
    fs::write(
        skill_dir.join("SKILL.md"),
        "---\nname: Repo Tour\nvi: Tham quan kho mã\ndescription: Trace the repository\n---\nRead AGENTS.md first, then trace the main entry point.\n",
    )
    .unwrap();
    fs::write(
        compat_dir.join("SKILL.md"),
        "List recent decisions before editing.",
    )
    .unwrap();
    fs::write(
        collision_dir.join("SKILL.md"),
        "This must never override the built-in review workflow.",
    )
    .unwrap();
    fs::write(invalid_dir.join("SKILL.md"), "Rejected id").unwrap();

    let items = catalog_for(&dir);
    let custom = items
        .iter()
        .find(|s| s["id"] == "repo-tour")
        .expect("workspace skill");
    assert_eq!(custom["name"], "Repo Tour");
    assert_eq!(custom["vi"], "Tham quan kho mã");
    assert_eq!(custom["description"], "Trace the repository");
    assert!(
        custom["steps"]
            .as_str()
            .unwrap_or_default()
            .contains("trace the main entry point"),
        "{custom}"
    );
    assert!(items.iter().any(|s| s["id"] == "short-notes"));
    assert!(!items.iter().any(|s| s["id"] == "bad skill"));
    assert_eq!(
        items.iter().filter(|s| s["id"] == "review").count(),
        1,
        "built-in workflow must win over a workspace file with the same id"
    );
    assert_eq!(
        items.iter().find(|s| s["id"] == "review").unwrap()["name"],
        "Code review"
    );
    assert!(read_in(&dir, "repo-tour").is_ok());
    assert!(read_in(&dir, "review").is_ok());
    assert!(read_in(&dir, "missing").is_err());
    assert!(selected_in(&dir, "/skill repo-tour please").contains("trace the main entry point"));
    assert!(selected_in(&dir, "/skill review").contains("git_diff"));
    fs::remove_dir_all(&dir).ok();
}
