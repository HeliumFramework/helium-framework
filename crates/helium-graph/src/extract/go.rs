use super::{child_text, last_ident_segment, ExtractContext, LanguageExtractor};
use crate::model::{EdgeKind, SymbolKind, Visibility};
use tree_sitter::Node;

pub struct GoExtractor;

impl LanguageExtractor for GoExtractor {
    fn extract(&self, root: Node<'_>, ctx: &mut ExtractContext<'_>) {
        let scope = Scope {
            container: None,
            parent_id: ctx.file_node_id.clone(),
        };
        walk_node(root, &scope, ctx);
    }
}

#[derive(Clone)]
struct Scope {
    container: Option<String>,
    parent_id: String,
}

fn walk_node(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    match node.kind() {
        "type_spec" => handle_type_spec(node, scope, ctx),
        "function_declaration" => handle_function(node, scope, ctx),
        "method_declaration" => handle_method(node, scope, ctx),
        "import_spec" => handle_import(node, scope, ctx),
        "call_expression" => handle_call(node, scope, ctx),
        _ => walk_children(node, scope, ctx),
    }
}

fn walk_children(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_node(child, scope, ctx);
    }
}

fn handle_type_spec(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let kind = match node.child_by_field_name("type").map(|n| n.kind()) {
        Some("struct_type") => SymbolKind::Struct,
        Some("interface_type") => SymbolKind::Interface,
        _ => SymbolKind::TypeAlias,
    };
    ctx.push_symbol(
        node,
        kind,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        go_visibility(name),
        false,
    );
}

fn handle_function(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let is_test = name.starts_with("Test") || name.starts_with("Benchmark");
    let id = ctx.push_symbol(
        node,
        SymbolKind::Function,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        go_visibility(name),
        is_test,
    );
    let next_scope = Scope {
        container: Some(name.to_string()),
        parent_id: id,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn handle_method(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let receiver = extract_receiver_type(node, ctx);
    let id = ctx.push_symbol(
        node,
        SymbolKind::Method,
        name,
        receiver.as_deref().or(scope.container.as_deref()),
        Some(&scope.parent_id),
        go_visibility(name),
        false,
    );
    let next_scope = Scope {
        container: receiver.or_else(|| Some(name.to_string())),
        parent_id: id,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn extract_receiver_type(node: Node<'_>, ctx: &ExtractContext<'_>) -> Option<String> {
    let recv = node.child_by_field_name("receiver")?;
    let mut cursor = recv.walk();
    for child in recv.children(&mut cursor) {
        if child.kind() != "parameter_declaration" {
            continue;
        }
        let ty = child.child_by_field_name("type")?;
        let cleaned = ctx.text(ty).trim().trim_start_matches('*');
        let seg = last_ident_segment(cleaned);
        if !seg.is_empty() {
            return Some(seg.to_string());
        }
    }
    None
}

fn handle_import(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(path) = child_text(node, "path", ctx) else {
        return;
    };
    let line = node.start_position().row as u32 + 1;
    let stem = last_ident_segment(path);
    if !stem.is_empty() {
        ctx.push_ref(&scope.parent_id, stem, EdgeKind::Imports, line);
    }
}

fn handle_call(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    if let Some(func) = node.child_by_field_name("function") {
        let name = match func.kind() {
            "identifier" => ctx.text(func).trim(),
            "selector_expression" => func
                .child_by_field_name("field")
                .map(|n| ctx.text(n).trim())
                .unwrap_or(""),
            _ => "",
        };
        if !name.is_empty() {
            ctx.push_ref(&scope.parent_id, name, EdgeKind::Calls, line);
        }
    }
    walk_children(node, scope, ctx);
}

fn go_visibility(name: &str) -> Visibility {
    let is_exported = name.chars().next().is_some_and(char::is_uppercase);
    if is_exported {
        Visibility::Public
    } else {
        Visibility::Internal
    }
}
