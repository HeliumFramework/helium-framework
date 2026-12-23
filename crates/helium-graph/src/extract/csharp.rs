use super::{child_text, last_ident_segment, ExtractContext, LanguageExtractor};
use crate::model::{EdgeKind, SymbolKind, Visibility};
use tree_sitter::Node;

pub struct CSharpExtractor;

impl LanguageExtractor for CSharpExtractor {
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
        "using_directive" => handle_using(node, scope, ctx),
        "namespace_declaration" | "file_scoped_namespace_declaration" => {
            handle_namespace(node, scope, ctx)
        }
        "class_declaration" => handle_type(node, SymbolKind::Class, scope, ctx),
        "interface_declaration" => handle_type(node, SymbolKind::Interface, scope, ctx),
        "struct_declaration" => handle_type(node, SymbolKind::Struct, scope, ctx),
        "record_declaration" => handle_type(node, SymbolKind::Record, scope, ctx),
        "enum_declaration" => handle_type(node, SymbolKind::Enum, scope, ctx),
        "method_declaration" => handle_callable(node, SymbolKind::Method, scope, ctx),
        "constructor_declaration" => handle_callable(node, SymbolKind::Constructor, scope, ctx),
        "property_declaration" => handle_property(node, scope, ctx),
        "invocation_expression" => handle_invocation(node, scope, ctx),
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

fn handle_namespace(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        walk_children(node, scope, ctx);
        return;
    };
    let id = ctx.push_symbol(
        node,
        SymbolKind::Namespace,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        Visibility::Public,
        false,
    );
    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
    };
    walk_children(node, &next_scope, ctx);
}

fn handle_type(node: Node<'_>, kind: SymbolKind, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        walk_children(node, scope, ctx);
        return;
    };
    let vis = csharp_visibility(node, ctx);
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
    extract_base_list(node, &id, ctx);

    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn extract_base_list(node: Node<'_>, symbol_id: &str, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "base_list" {
            continue;
        }
        let line = child.start_position().row as u32 + 1;
        let mut inner = child.walk();
        for item in child.children(&mut inner) {
            if matches!(
                item.kind(),
                "identifier" | "qualified_name" | "generic_name" | "simple_base_type"
            ) {
                let seg = last_ident_segment(ctx.text(item));
                if seg.is_empty() {
                    continue;
                }
                let edge_kind =
                    if seg.starts_with('I') && seg.chars().nth(1).is_some_and(char::is_uppercase) {
                        EdgeKind::Implements
                    } else {
                        EdgeKind::Extends
                    };
                ctx.push_ref(symbol_id, seg, edge_kind, line);
            }
        }
    }
}

fn handle_callable(node: Node<'_>, kind: SymbolKind, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let vis = csharp_visibility(node, ctx);
    let is_test = has_csharp_test_attribute(node, ctx);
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

fn handle_property(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    ctx.push_symbol(
        node,
        SymbolKind::Property,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        csharp_visibility(node, ctx),
        false,
    );
}

fn handle_using(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    let raw = ctx
        .text(node)
        .trim()
        .trim_start_matches("global")
        .trim()
        .trim_start_matches("using")
        .trim()
        .trim_start_matches("static")
        .trim()
        .trim_end_matches(';');
    let target = raw.split('=').next_back().unwrap_or(raw).trim();
    let seg = last_ident_segment(target);
    if !seg.is_empty() {
        ctx.push_ref(&scope.parent_id, seg, EdgeKind::Imports, line);
    }
}

fn handle_invocation(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    if let Some(func) = node.child_by_field_name("function") {
        let name = match func.kind() {
            "identifier" => ctx.text(func).trim(),
            "member_access_expression" => func
                .child_by_field_name("name")
                .map(|n| ctx.text(n).trim())
                .unwrap_or(""),
            "generic_name" => func.child(0).map(|n| ctx.text(n).trim()).unwrap_or(""),
            _ => "",
        };
        if !name.is_empty() {
            ctx.push_ref(&scope.parent_id, name, EdgeKind::Calls, line);
        }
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

fn csharp_visibility(node: Node<'_>, ctx: &ExtractContext<'_>) -> Visibility {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "modifier" {
            continue;
        }
        match ctx.text(child).trim() {
            "public" => return Visibility::Public,
            "internal" | "protected" => return Visibility::Internal,
            "private" => return Visibility::Private,
            _ => {}
        }
    }
    Visibility::Private
}

fn has_csharp_test_attribute(node: Node<'_>, ctx: &ExtractContext<'_>) -> bool {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "attribute_list" {
            continue;
        }
        let txt = ctx.text(child);
        if txt.contains("Fact")
            || txt.contains("Theory")
            || txt.contains("Test")
            || txt.contains("TestMethod")
        {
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
