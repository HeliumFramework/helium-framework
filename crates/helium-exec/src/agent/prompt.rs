use super::{AgentRequest, AgentRole};

pub fn render_harness_prompt(request: &AgentRequest) -> String {
    let mut out = String::new();
    out.push_str("# Helium Harness Execution Request\n\n");
    out.push_str(&format!("- Run ID: `{}`\n", request.run_id));
    out.push_str(&format!(
        "- Stage: `{}` ({})\n",
        request.stage_id, request.stage_name
    ));
    out.push_str(&format!("- Step: `{}`\n", request.step_id));
    out.push_str(&format!("- Role: `{:?}`\n", request.role));
    out.push_str(&format!("- Attempt: {}\n", request.stage_attempt));
    if let (Some(iter), Some(max)) = (request.loop_iteration, request.max_iterations) {
        out.push_str(&format!("- Loop Iteration: {iter} of {max}\n"));
    }
    out.push_str(&format!("- Working Dir: `{}`\n", request.working_dir));
    out.push_str(&format!("- Artifacts Dir: `{}`\n\n", request.artifacts_dir));

    if let Some(sys) = &request.profile.system_prompt {
        out.push_str("## System Profile Instructions\n\n");
        out.push_str(sys);
        out.push_str("\n\n");
    }

    if request.role == AgentRole::Sensor {
        out.push_str(
            "## Independent Evaluator Policy\n\n\
            You are running as an isolated independent evaluator (`read-only`). \
            Do not assume earlier steps succeeded. Verify strictly against the inputs and guides, \
            and set `status` to `\"fail\"` with concrete `findings` if any acceptance criterion is missing or weak.\n\n",
        );
    }

    if !request.skills.is_empty() {
        out.push_str("## Active Agent Skills\n\n");
        for skill in &request.skills {
            out.push_str(&format!(
                "### Skill: `{}` (source: `{}`)\n\n{}\n\n",
                skill.name, skill.source, skill.content
            ));
        }
    }

    out.push_str("## Task\n\n");
    out.push_str(&request.prompt);
    out.push_str("\n\n");

    if let Some(fb) = &request.human_feedback {
        out.push_str("## Mandatory Human Review Feedback (Previous Attempt Rejected)\n\n");
        out.push_str(fb);
        out.push_str("\n\n");
    }

    if !request.prior_sensor_failures.is_empty() {
        out.push_str("## Prior Sensor Failures To Fix\n\n");
        for report in &request.prior_sensor_failures {
            out.push_str(&format!(
                "- Sensor `{}`: {}\n",
                report.sensor_id, report.summary
            ));
            for finding in &report.findings {
                out.push_str(&format!("  - Finding: {finding}\n"));
            }
        }
        out.push('\n');
    }

    if !request.guides.is_empty() {
        out.push_str("## Stage Guides\n\n");
        for g in &request.guides {
            if let Some(content) = &g.content {
                out.push_str(&format!(
                    "### Guide: `{}`\n\n```\n{}\n```\n\n",
                    g.path, content
                ));
            }
        }
    }

    if !request.inputs.is_empty() {
        out.push_str("## Step Inputs\n\n");
        for inp in &request.inputs {
            if let Some(content) = &inp.content {
                out.push_str(&format!(
                    "### Input: `{}`\n\n```\n{}\n```\n\n",
                    inp.path, content
                ));
            }
        }
    }

    if !request.declared_outputs.is_empty() {
        out.push_str("## Declared Outputs\n\n");
        out.push_str(
            "Return each declared output in the JSON `outputs` array using its `name` (or `path`) and full file `content`.\n",
        );
        for decl in &request.declared_outputs {
            out.push_str(&format!(
                "- name: `{}` -> path: `{}`\n",
                decl.name, decl.path
            ));
        }
        out.push('\n');
    }

    out.push_str(
        "## Required Final Response Format\n\n\
        Respond strictly with a single JSON object matching this contract:\n\
        ```json\n\
        {\"status\":\"pass|fail\",\"summary\":\"...\",\"findings\":[],\"outputs\":[{\"name\":\"...\",\"content\":\"...\"}]}\n\
        ```\n",
    );
    out
}

/// Renders a compact delta prompt when resuming an existing native harness session inside
/// the SAME stage (e.g., after human answers/feedback or a loop sensor failure), avoiding
/// re-sending full skills, guides, and repository snapshots.
pub fn render_resume_prompt(request: &AgentRequest) -> String {
    let mut out = String::new();
    out.push_str("# Helium Stage Session Continuation\n\n");
    out.push_str(&format!(
        "- Stage: `{}` ({}) — Attempt {}\n",
        request.stage_id, request.stage_name, request.stage_attempt
    ));
    if let (Some(iter), Some(max)) = (request.loop_iteration, request.max_iterations) {
        out.push_str(&format!("- Loop Iteration: {iter} of {max}\n"));
    }
    out.push('\n');

    if let Some(fb) = &request.human_feedback {
        out.push_str("## Mandatory Human Answers / Review Feedback\n\n");
        out.push_str(fb);
        out.push_str("\n\n");
    }

    if !request.prior_sensor_failures.is_empty() {
        out.push_str("## Prior Sensor Failures To Fix\n\n");
        for report in &request.prior_sensor_failures {
            out.push_str(&format!(
                "- Sensor `{}`: {}\n",
                report.sensor_id, report.summary
            ));
            for finding in &report.findings {
                out.push_str(&format!("  - Finding: {finding}\n"));
            }
        }
        out.push('\n');
    }

    if request.human_feedback.is_none() && request.prior_sensor_failures.is_empty() {
        out.push_str("## Continuation Task\n\n");
        out.push_str(&request.prompt);
        out.push_str("\n\n");
    }

    if !request.declared_outputs.is_empty() {
        out.push_str("## Updated Declared Outputs Required\n\n");
        for decl in &request.declared_outputs {
            out.push_str(&format!(
                "- name: `{}` -> path: `{}`\n",
                decl.name, decl.path
            ));
        }
        out.push('\n');
    }

    out.push_str(
        "Update the stage deliverables incorporating the feedback above and respond strictly with JSON:\n\
        ```json\n\
        {\"status\":\"pass|fail\",\"summary\":\"...\",\"findings\":[],\"outputs\":[{\"name\":\"...\",\"content\":\"...\"}]}\n\
        ```\n",
    );
    out
}
