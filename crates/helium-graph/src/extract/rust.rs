use super::{child_text, last_ident_segment, ExtractContext, LanguageExtractor};
use crate::model::{EdgeKind, SymbolKind, Visibility};
use tree_sitter::Node;

pub struct RustExtractor;

impl LanguageExtractor for RustExtractor {
    fn extract(&self, root: Node<'_>, ctx: &mut ExtractContext<'_>) {
        let scope = Scope {
            container: None,
            parent_id: ctx.file_node_id.clone(),
            in_test_mod: false,
        };
        walk_node(root, &scope, ctx);
    }
}

#[derive(Clone)]
struct Scope {
    container: Option<String>,
    parent_id: String,
    in_test_mod: bool,
}

fn walk_node(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    match node.kind() {
        "mod_item" => handle_mod(node, scope, ctx),
        "struct_item" => handle_type_def(node, SymbolKind::Struct, scope, ctx),
        "enum_item" => handle_type_def(node, SymbolKind::Enum, scope, ctx),
        "trait_item" => handle_type_def(node, SymbolKind::Trait, scope, ctx),
        "type_item" => handle_type_def(node, SymbolKind::TypeAlias, scope, ctx),
        "const_item" | "static_item" => handle_type_def(node, SymbolKind::Constant, scope, ctx),
        "impl_item" => handle_impl(node, scope, ctx),
        "function_item" => handle_function(node, scope, ctx),
        "use_declaration" => handle_use(node, scope, ctx),
        "call_expression" => handle_call(node, scope, ctx),
        "macro_invocation" => handle_macro_invocation(node, scope, ctx),
        _ => walk_children(node, scope, ctx),
    }
}

fn walk_children(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        walk_node(child, scope, ctx);
    }
}

fn handle_mod(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        walk_children(node, scope, ctx);
        return;
    };
    let is_test = scope.in_test_mod || name == "tests" || has_test_attr(node, ctx);
    let vis = rust_visibility(node, ctx);
    let id = ctx.push_symbol(
        node,
        SymbolKind::Module,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        vis,
        is_test,
    );
    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
        in_test_mod: is_test,
    };
    walk_children(node, &next_scope, ctx);
}

fn handle_type_def(node: Node<'_>, kind: SymbolKind, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let vis = rust_visibility(node, ctx);
    let id = ctx.push_symbol(
        node,
        kind,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        vis,
        scope.in_test_mod,
    );
    if kind == SymbolKind::Trait {
        let next_scope = Scope {
            container: join_container(scope.container.as_deref(), name),
            parent_id: id,
            in_test_mod: scope.in_test_mod,
        };
        walk_children(node, &next_scope, ctx);
    }
}

fn handle_impl(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let ty_name = node
        .child_by_field_name("type")
        .map(|n| last_ident_segment(ctx.text(n)).to_string());
    let trait_name = node
        .child_by_field_name("trait")
        .map(|n| last_ident_segment(ctx.text(n)).to_string());

    if let (Some(ty), Some(tr)) = (ty_name.as_deref(), trait_name.as_deref()) {
        let line = node.start_position().row as u32 + 1;
        ctx.push_ref(&scope.parent_id, tr, EdgeKind::Implements, line);
        ctx.push_ref(&scope.parent_id, ty, EdgeKind::References, line);
    }

    let next_container = match ty_name.as_deref() {
        Some(ty) if !ty.is_empty() => join_container(scope.container.as_deref(), ty),
        _ => scope.container.clone(),
    };
    let next_scope = Scope {
        container: next_container,
        parent_id: scope.parent_id.clone(),
        in_test_mod: scope.in_test_mod,
    };
    walk_children(node, &next_scope, ctx);
}

fn handle_function(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let is_method = node
        .parent()
        .is_some_and(|p| p.kind() == "declaration_list");
    let kind = if is_method {
        SymbolKind::Method
    } else {
        SymbolKind::Function
    };
    let is_test = scope.in_test_mod || has_test_attr(node, ctx);
    let vis = rust_visibility(node, ctx);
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
        in_test_mod: is_test,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn handle_use(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    let raw = ctx.text(node);
    for target in parse_rust_use_targets(raw) {
        ctx.push_ref(&scope.parent_id, &target, EdgeKind::Imports, line);
    }
}

fn handle_call(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    if let Some(func) = node.child_by_field_name("function") {
        let name = extract_callee_name(func, ctx);
        if !name.is_empty() {
            ctx.push_ref(&scope.parent_id, name, EdgeKind::Calls, line);
        }
    }
    walk_children(node, scope, ctx);
}

fn handle_macro_invocation(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() == "token_tree" {
            extract_calls_from_token_tree(child, scope, ctx);
        }
    }
}

fn extract_calls_from_token_tree(tree: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let count = tree.child_count();
    for idx in 0..count {
        let Some(child) = tree.child(idx) else {
            continue;
        };
        if child.kind() == "token_tree" {
            extract_calls_from_token_tree(child, scope, ctx);
            continue;
        }
        if child.kind() != "identifier" {
            continue;
        }
        let next_is_parens = tree
            .child(idx + 1)
            .is_some_and(|n| n.kind() == "token_tree" && ctx.text(n).starts_with('('));
        if next_is_parens {
            let name = ctx.text(child).trim();
            let line = child.start_position().row as u32 + 1;
            ctx.push_ref(&scope.parent_id, name, EdgeKind::Calls, line);
        }
    }
}

fn extract_callee_name<'a>(node: Node<'_>, ctx: &ExtractContext<'a>) -> &'a str {
    match node.kind() {
        "identifier" => ctx.text(node).trim(),
        "scoped_identifier" => node
            .child_by_field_name("name")
            .map(|n| ctx.text(n).trim())
            .unwrap_or_else(|| last_ident_segment(ctx.text(node))),
        "field_expression" => node
            .child_by_field_name("field")
            .map(|n| ctx.text(n).trim())
            .unwrap_or(""),
        "generic_function" => node
            .child_by_field_name("function")
            .map(|f| extract_callee_name(f, ctx))
            .unwrap_or(""),
        _ => "",
    }
}

fn rust_visibility(node: Node<'_>, ctx: &ExtractContext<'_>) -> Visibility {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "visibility_modifier" {
            continue;
        }
        let txt = ctx.text(child);
        return if txt.contains("crate") || txt.contains("super") {
            Visibility::Internal
        } else {
            Visibility::Public
        };
    }
    Visibility::Private
}

fn has_test_attr(node: Node<'_>, ctx: &ExtractContext<'_>) -> bool {
    let mut prev = node.prev_sibling();
    while let Some(sib) = prev {
        if sib.kind() != "attribute_item" {
            break;
        }
        let text = ctx.text(sib);
        if text.contains("test") {
            return true;
        }
        prev = sib.prev_sibling();
    }
    false
}

fn parse_rust_use_targets(raw: &str) -> Vec<String> {
    let cleaned = raw
        .trim()
        .trim_start_matches("pub")
        .trim()
        .trim_start_matches("use")
        .trim()
        .trim_end_matches(';');
    let mut out = Vec::new();
    if let (Some(open), Some(close)) = (cleaned.find('{'), cleaned.rfind('}')) {
        let inside = &cleaned[open + 1..close];
        for item in inside.split(',') {
            let ident = item.split(" as ").next().unwrap_or(item).trim();
            let seg = last_ident_segment(ident);
            if !seg.is_empty() && seg != "self" && seg != "*" {
                out.push(seg.to_string());
            }
        }
        return out;
    }
    let ident = cleaned.split(" as ").next().unwrap_or(cleaned).trim();
    let seg = last_ident_segment(ident);
    if !seg.is_empty() && seg != "*" {
        out.push(seg.to_string());
    }
    out
}

fn join_container(parent: Option<&str>, name: &str) -> Option<String> {
    match parent {
        Some(p) if !p.is_empty() => Some(format!("{p}.{name}")),
        _ => Some(name.to_string()),
    }
}
