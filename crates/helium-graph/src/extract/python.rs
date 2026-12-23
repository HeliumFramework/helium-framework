use super::{child_text, last_ident_segment, ExtractContext, LanguageExtractor};
use crate::model::{EdgeKind, SymbolKind, Visibility};
use tree_sitter::Node;

pub struct PythonExtractor;

impl LanguageExtractor for PythonExtractor {
    fn extract(&self, root: Node<'_>, ctx: &mut ExtractContext<'_>) {
        let scope = Scope {
            container: None,
            parent_id: ctx.file_node_id.clone(),
            in_class: false,
        };
        walk_node(root, &scope, ctx);
    }
}

#[derive(Clone)]
struct Scope {
    container: Option<String>,
    parent_id: String,
    in_class: bool,
}

fn walk_node(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    match node.kind() {
        "class_definition" => handle_class(node, scope, ctx),
        "function_definition" => handle_function(node, scope, ctx),
        "import_statement" => handle_import(node, scope, ctx),
        "import_from_statement" => handle_import_from(node, scope, ctx),
        "call" => handle_call(node, scope, ctx),
        _ => walk_children(node, scope, ctx),
    }
}

fn walk_children(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_node(child, scope, ctx);
    }
}

fn handle_class(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        walk_children(node, scope, ctx);
        return;
    };
    let is_test = name.starts_with("Test");
    let id = ctx.push_symbol(
        node,
        SymbolKind::Class,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        python_visibility(name),
        is_test,
    );
    if let Some(supers) = node.child_by_field_name("superclasses") {
        let line = supers.start_position().row as u32 + 1;
        let mut cursor = supers.walk();
        for arg in supers.children(&mut cursor) {
            if matches!(arg.kind(), "identifier" | "attribute") {
                ctx.push_ref(
                    &id,
                    last_ident_segment(ctx.text(arg)),
                    EdgeKind::Extends,
                    line,
                );
            }
        }
    }
    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
        in_class: true,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn handle_function(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let kind = if scope.in_class {
        if name == "__init__" {
            SymbolKind::Constructor
        } else {
            SymbolKind::Method
        }
    } else {
        SymbolKind::Function
    };
    let is_test = name.starts_with("test_");
    let id = ctx.push_symbol(
        node,
        kind,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        python_visibility(name),
        is_test,
    );
    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
        in_class: false,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn handle_import(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "dotted_name" || child.kind() == "aliased_import" {
            let name = child
                .child_by_field_name("name")
                .map(|n| ctx.text(n))
                .unwrap_or_else(|| ctx.text(child));
            ctx.push_ref(
                &scope.parent_id,
                last_ident_segment(name),
                EdgeKind::Imports,
                line,
            );
        }
    }
}

fn handle_import_from(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    if let Some(module) = node.child_by_field_name("module_name") {
        let seg = last_ident_segment(ctx.text(module));
        if !seg.is_empty() {
            ctx.push_ref(&scope.parent_id, seg, EdgeKind::Imports, line);
        }
    }
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "dotted_name" || child.kind() == "aliased_import" {
            let target = child
                .child_by_field_name("name")
                .map(|n| ctx.text(n))
                .unwrap_or_else(|| ctx.text(child));
            ctx.push_ref(
                &scope.parent_id,
                last_ident_segment(target),
                EdgeKind::Imports,
                line,
            );
        }
    }
}

fn handle_call(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    if let Some(func) = node.child_by_field_name("function") {
        let name = match func.kind() {
            "identifier" => ctx.text(func).trim(),
            "attribute" => func
                .child_by_field_name("attribute")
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

fn python_visibility(name: &str) -> Visibility {
    if name.starts_with("__") && !name.ends_with("__") {
        Visibility::Private
    } else if name.starts_with('_') && !name.starts_with("__") {
        Visibility::Internal
    } else {
        Visibility::Public
    }
}

fn join_container(parent: Option<&str>, name: &str) -> Option<String> {
    match parent {
        Some(p) if !p.is_empty() => Some(format!("{p}.{name}")),
        _ => Some(name.to_string()),
    }
}
