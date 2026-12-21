use super::ValidationError;
use crate::model::{StepKind, StepSpec, Workflow};
use crate::skills::{
    effective_skills_for_node, resolve_skill_with_paths, RECOMMENDED_MAX_SKILLS_PER_NODE,
};
use std::path::Path;

/// Verifies that every skill declared in a workflow resolves to a valid `SKILL.md` on disk
/// (using `wf.skill_paths`, `.helium/skills`, `.agents/skills`, or `HELIUM_SKILLS_DIR`).
/// Skips disk-existence checks only when `skill_paths` contains runtime `{{ ... }}` templates.
pub fn validate_workflow_skills_on_disk(wf: &Workflow, workdir: &Path) -> Vec<ValidationError> {
    let mut errors = Vec::new();
    let has_templated_paths = wf.skill_paths.iter().any(|p| p.contains("{{"));
    let static_paths: Vec<String> = wf
        .skill_paths
        .iter()
        .filter(|p| !p.contains("{{"))
        .cloned()
        .collect();

    let mut check_node =
        |stage_skills: &[String], node: &StepSpec, node_path: String, is_sensor: bool| {
            if node.kind != StepKind::Agent {
                return;
            }
            let effective = effective_skills_for_node(stage_skills, &node.skills, is_sensor);
            for skill_name in effective {
                if let Err(err) = resolve_skill_with_paths(workdir, &static_paths, &skill_name) {
                    if has_templated_paths
                        && matches!(err, crate::skills::SkillError::NotFound { .. })
                    {
                        continue;
                    }
                    errors.push(ValidationError::new(&node_path, err.to_string()));
                }
            }
        };

    for (idx, stage) in wf.stages.iter().enumerate() {
        let p = format!("stages[{idx}]");
        for (sidx, step) in stage.steps.iter().enumerate() {
            check_node(
                &stage.skills,
                step,
                format!("{p}.steps[{sidx}].skills"),
                false,
            );
        }
        for (sidx, sensor) in stage.sensors.iter().enumerate() {
            check_node(
                &stage.skills,
                sensor,
                format!("{p}.sensors[{sidx}].skills"),
                true,
            );
        }
        if let Some(loop_spec) = &stage.loop_spec {
            for (lidx, step) in loop_spec.steps.iter().enumerate() {
                check_node(
                    &stage.skills,
                    step,
                    format!("{p}.loop.steps[{lidx}].skills"),
                    false,
                );
            }
            for (lidx, sensor) in loop_spec.sensors.iter().enumerate() {
                check_node(
                    &stage.skills,
                    sensor,
                    format!("{p}.loop.sensors[{lidx}].skills"),
                    true,
                );
            }
        }
    }

    errors
}

/// Returns non-blocking advisory warnings for a valid workflow (e.g. >2 skills on one node).
pub fn collect_workflow_warnings(wf: &Workflow) -> Vec<ValidationError> {
    let mut warnings = Vec::new();
    for (idx, stage) in wf.stages.iter().enumerate() {
        let p = format!("stages[{idx}]");
        let check_node = |node: &StepSpec,
                          node_path: String,
                          is_sensor: bool,
                          out: &mut Vec<ValidationError>| {
            if node.kind != StepKind::Agent {
                return;
            }
            let effective = effective_skills_for_node(&stage.skills, &node.skills, is_sensor);
            if effective.len() > RECOMMENDED_MAX_SKILLS_PER_NODE {
                out.push(ValidationError::new(
                    node_path,
                    format!(
                        "agent node '{}' loads {} skills ({:?}); recommended maximum is {} per node to avoid attention degradation",
                        node.id,
                        effective.len(),
                        effective,
                        RECOMMENDED_MAX_SKILLS_PER_NODE
                    ),
                ));
            }
        };

        for (sidx, step) in stage.steps.iter().enumerate() {
            check_node(
                step,
                format!("{p}.steps[{sidx}].skills"),
                false,
                &mut warnings,
            );
        }
        for (sidx, sensor) in stage.sensors.iter().enumerate() {
            check_node(
                sensor,
                format!("{p}.sensors[{sidx}].skills"),
                true,
                &mut warnings,
            );
        }
        if let Some(loop_spec) = &stage.loop_spec {
            for (lidx, step) in loop_spec.steps.iter().enumerate() {
                check_node(
                    step,
                    format!("{p}.loop.steps[{lidx}].skills"),
                    false,
                    &mut warnings,
                );
            }
            for (lidx, sensor) in loop_spec.sensors.iter().enumerate() {
                check_node(
                    sensor,
                    format!("{p}.loop.sensors[{lidx}].skills"),
                    true,
                    &mut warnings,
                );
            }
        }
    }
    warnings
}
