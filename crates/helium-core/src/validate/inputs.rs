use crate::model::{CoreError, Workflow};
use std::collections::BTreeMap;

#[derive(Debug, Clone)]
pub struct ResolvedInputs {
    pub values: BTreeMap<String, String>,
    pub masked_values: BTreeMap<String, String>,
    pub secret_literals: Vec<String>,
}

pub fn resolve_inputs(
    wf: &Workflow,
    provided: &BTreeMap<String, String>,
) -> Result<ResolvedInputs, CoreError> {
    let mut values = BTreeMap::new();
    let mut masked_values = BTreeMap::new();
    let mut secret_literals = Vec::new();

    for (name, spec) in &wf.inputs {
        let resolved = provided
            .get(name)
            .cloned()
            .or_else(|| spec.default.as_ref().map(json_value_to_string));

        match resolved {
            Some(v) => {
                if spec.secret {
                    if !v.is_empty() {
                        secret_literals.push(v.clone());
                    }
                    masked_values.insert(name.clone(), "***REDACTED***".to_string());
                } else {
                    masked_values.insert(name.clone(), v.clone());
                }
                values.insert(name.clone(), v);
            }
            None if spec.required => return Err(CoreError::MissingInput(name.clone())),
            None => {}
        }
    }

    // Pass through extra CLI vars not declared in workflow.inputs (non-secret)
    for (k, v) in provided {
        if !values.contains_key(k) {
            values.insert(k.clone(), v.clone());
            masked_values.insert(k.clone(), v.clone());
        }
    }

    Ok(ResolvedInputs {
        values,
        masked_values,
        secret_literals,
    })
}

fn json_value_to_string(val: &serde_json::Value) -> String {
    match val {
        serde_json::Value::String(s) => s.clone(),
        other => other.to_string(),
    }
}

/// Replaces `{{ inputs.key }}` and `{{ key }}` placeholders with resolved values.
pub fn render_template(template: &str, vars: &BTreeMap<String, String>) -> String {
    let mut result = template.to_string();
    for (k, v) in vars {
        for pattern in [
            format!("{{{{ inputs.{k} }}}}"),
            format!("{{{{inputs.{k}}}}}"),
            format!("{{{{ {k} }}}}"),
            format!("{{{{{k}}}}}"),
        ] {
            if result.contains(&pattern) {
                result = result.replace(&pattern, v);
            }
        }
    }
    result
}
