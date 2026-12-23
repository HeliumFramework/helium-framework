use super::{child_text, last_ident_segment, ExtractContext, LanguageExtractor};
use crate::model::{EdgeKind, SymbolKind, Visibility};
use tree_sitter::Node;

pub struct JavaExtractor;

impl LanguageExtractor for JavaExtractor {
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
        "import_declaration" => handle_import(node, scope, ctx),
        "class_declaration" => handle_type(node, SymbolKind::Class, scope, ctx),
        "interface_declaration" => handle_type(node, SymbolKind::Interface, scope, ctx),
        "enum_declaration" => handle_type(node, SymbolKind::Enum, scope, ctx),
        "record_declaration" => handle_type(node, SymbolKind::Record, scope, ctx),
        "method_declaration" => handle_callable(node, SymbolKind::Method, scope, ctx),
        "constructor_declaration" => handle_callable(node, SymbolKind::Constructor, scope, ctx),
        "method_invocation" => handle_method_invocation(node, scope, ctx),
        "object_creation_expression" => handle_object_creation(node, scope, ctx),
        _ => walk_children(node, scope, ctx),
    }
}

fn walk_children(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_node(child, scope, ctx);
    }
}

fn handle_type(node: Node<'_>, kind: SymbolKind, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        walk_children(node, scope, ctx);
        return;
    };
    let vis = java_visibility(node, ctx);
    let is_test = name.ends_with("Test") || name.ends_with("Tests");
    let id = ctx.push_symbol(
        node,
        kind,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        vis,
        is_test,
    );
    extract_java_heritage(node, &id, ctx);

    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn extract_java_heritage(node: Node<'_>, symbol_id: &str, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        let edge_kind = match child.kind() {
            "superclass" | "extends_interfaces" => EdgeKind::Extends,
            "super_interfaces" => EdgeKind::Implements,
            _ => continue,
        };
        let line = child.start_position().row as u32 + 1;
        collect_type_identifiers(child, symbol_id, edge_kind, line, ctx);
    }
}

fn collect_type_identifiers(
    node: Node<'_>,
    symbol_id: &str,
    edge_kind: EdgeKind,
    line: u32,
    ctx: &mut ExtractContext<'_>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if matches!(child.kind(), "type_identifier" | "scoped_type_identifier") {
            ctx.push_ref(
                symbol_id,
                last_ident_segment(ctx.text(child)),
                edge_kind,
                line,
            );
            continue;
        }
        if child.kind() == "generic_type" {
            if let Some(base) = child.child(0) {
                ctx.push_ref(
                    symbol_id,
                    last_ident_segment(ctx.text(base)),
                    edge_kind,
                    line,
                );
            }
            continue;
        }
        collect_type_identifiers(child, symbol_id, edge_kind, line, ctx);
    }
}

fn handle_callable(node: Node<'_>, kind: SymbolKind, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let vis = java_visibility(node, ctx);
    let is_test = has_java_test_annotation(node, ctx);
    let id = ctx.push_symbol(
        node,
        kind,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        vis,
        is_test,
    );
    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn handle_import(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    let raw = ctx
        .text(node)
        .trim()
        .trim_start_matches("import")
        .trim()
        .trim_start_matches("static")
        .trim()
        .trim_end_matches(';');
    let seg = last_ident_segment(raw);
    if !seg.is_empty() && seg != "*" {
        ctx.push_ref(&scope.parent_id, seg, EdgeKind::Imports, line);
    }
}

fn handle_method_invocation(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    if let Some(name) = child_text(node, "name", ctx) {
        ctx.push_ref(&scope.parent_id, name, EdgeKind::Calls, line);
    }
    walk_children(node, scope, ctx);
}

fn handle_object_creation(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    if let Some(ty) = node.child_by_field_name("type") {
        let seg = last_ident_segment(ctx.text(ty));
        if !seg.is_empty() {
            ctx.push_ref(&scope.parent_id, seg, EdgeKind::Calls, line);
        }
    }
    walk_children(node, scope, ctx);
}

fn java_visibility(node: Node<'_>, ctx: &ExtractContext<'_>) -> Visibility {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "modifiers" {
            continue;
        }
        let txt = ctx.text(child);
        if txt.contains("public") {
            return Visibility::Public;
        }
        if txt.contains("private") {
            return Visibility::Private;
        }
        return Visibility::Internal;
    }
    Visibility::Internal
}

fn has_java_test_annotation(node: Node<'_>, ctx: &ExtractContext<'_>) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "modifiers" {
            continue;
        }
        let txt = ctx.text(child);
        if txt.contains("@Test") || txt.contains("@ParameterizedTest") {
            return true;
        }
    }
    false
}

fn join_container(parent: Option<&str>, name: &str) -> Option<String> {
    match parent {
        Some(p) if !p.is_empty() => Some(format!("{p}.{name}")),
        _ => Some(name.to_string()),
    }
}
