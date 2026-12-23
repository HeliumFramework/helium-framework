use helium_core::{
    is_valid_skill_name, list_available_skills, parse_skill_file, resolve_skill, summarize_skill,
    SkillDocument, SkillSource, SkillSummary,
};
use serde_json::{json, Value};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;

pub fn list_prompts(workdir: &Path) -> Value {
    let skills = discover_skills_for_mcp(workdir);
    let prompts: Vec<Value> = skills
        .into_iter()
        .map(|s| {
            json!({
                "name": s.name,
                "description": s.description,
                "arguments": [
                    {
                        "name": "context",
                        "description": "Optional task context, brief, or target paths to append to the skill instructions.",
                        "required": false
                    }
                ]
            })
        })
        .collect();
    json!({ "prompts": prompts })
}

pub fn get_prompt(params: &Value, workdir: &Path) -> Result<Value, (i64, String)> {
    let Some(name) = params.get("name").and_then(Value::as_str) else {
        return Err((-32602, "missing required argument 'name'".to_string()));
    };
    if !is_valid_skill_name(name) {
        return Err((-32602, format!("invalid skill/prompt name '{name}'")));
    }

    let doc = load_skill_for_mcp(workdir, name)
        .ok_or_else(|| (-32602, format!("prompt/skill '{name}' not found on disk")))?;

    if let Some(args) = params.get("arguments") {
        let valid = args
            .as_object()
            .is_some_and(|obj| obj.iter().all(|(k, v)| k == "context" && v.is_string()));
        if !valid {
            return Err((
                -32602,
                "expected only an optional string argument 'context'".into(),
            ));
        }
    }
    let context_arg = params
        .pointer("/arguments/context")
        .and_then(Value::as_str)
        .map(str::trim)
        .filter(|s| !s.is_empty());

    let mut text = doc.body;
    if let Some(ctx) = context_arg {
        text.push_str("\n\n## Contexto da Tarefa\n\n");
        text.push_str(ctx);
    }

    Ok(json!({
        "description": doc.description,
        "messages": [
            {
                "role": "user",
                "content": {
                    "type": "text",
                    "text": text
                }
            }
        ]
    }))
}

fn discover_skills_for_mcp(workdir: &Path) -> Vec<SkillSummary> {
    let mut by_name: BTreeMap<String, SkillSummary> = BTreeMap::new();

    // Lowest-precedence fallback: repo-local `skills/<name>/SKILL.md` catalog
    let catalog_dir = workdir.join("skills");
    if let Ok(entries) = fs::read_dir(&catalog_dir) {
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_dir() {
                continue;
            }
            let skill_file = path.join("SKILL.md");
            if !skill_file.is_file() {
                continue;
            }
            if let Ok(doc) = parse_skill_file(&skill_file, SkillSource::CustomPath) {
                by_name.insert(doc.name.clone(), summarize_skill(&doc));
            }
        }
    }

    // Workspace declarative skills (.helium/skills, .agents/skills, HELIUM_SKILLS_DIR) override fallback
    if let Ok(workspace_skills) = list_available_skills(workdir) {
        for summary in workspace_skills {
            by_name.insert(summary.name.clone(), summary);
        }
    }

    by_name.into_values().collect()
}

fn load_skill_for_mcp(workdir: &Path, name: &str) -> Option<SkillDocument> {
    if let Ok(doc) = resolve_skill(workdir, name) {
        return Some(doc);
    }
    let fallback = workdir.join("skills").join(name).join("SKILL.md");
    if fallback.is_file() {
        return parse_skill_file(&fallback, SkillSource::CustomPath).ok();
    }
    None
}
