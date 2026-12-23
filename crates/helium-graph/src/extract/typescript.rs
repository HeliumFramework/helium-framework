use super::{child_text, last_ident_segment, ExtractContext, LanguageExtractor};
use crate::model::{EdgeKind, SymbolKind, Visibility};
use tree_sitter::Node;

pub struct TypeScriptExtractor;

impl LanguageExtractor for TypeScriptExtractor {
    fn extract(&self, root: Node<'_>, ctx: &mut ExtractContext<'_>) {
        let scope = Scope {
            container: None,
            parent_id: ctx.file_node_id.clone(),
            exported: false,
        };
        walk_node(root, &scope, ctx);
    }
}

#[derive(Clone)]
struct Scope {
    container: Option<String>,
    parent_id: String,
    exported: bool,
}

fn walk_node(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    match node.kind() {
        "export_statement" => {
            let exported_scope = Scope {
                exported: true,
                ..scope.clone()
            };
            walk_children(node, &exported_scope, ctx);
        }
        "import_statement" => handle_import(node, scope, ctx),
        "class_declaration" | "abstract_class_declaration" => handle_class(node, scope, ctx),
        "interface_declaration" => handle_interface(node, scope, ctx),
        "type_alias_declaration" => handle_simple_type(node, SymbolKind::TypeAlias, scope, ctx),
        "enum_declaration" => handle_simple_type(node, SymbolKind::Enum, scope, ctx),
        "function_declaration" | "generator_function_declaration" => {
            handle_function(node, SymbolKind::Function, scope, ctx)
        }
        "method_definition" => handle_function(node, SymbolKind::Method, scope, ctx),
        "lexical_declaration" | "variable_declaration" => handle_var_decl(node, scope, ctx),
        "call_expression" | "new_expression" => handle_call(node, scope, ctx),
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
    let vis = visibility(scope.exported);
    let id = ctx.push_symbol(
        node,
        SymbolKind::Class,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        vis,
        false,
    );
    extract_heritage(node, &id, ctx);
    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
        exported: false,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn handle_interface(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    let id = ctx.push_symbol(
        node,
        SymbolKind::Interface,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        visibility(scope.exported),
        false,
    );
    extract_heritage(node, &id, ctx);
}

fn handle_simple_type(
    node: Node<'_>,
    kind: SymbolKind,
    scope: &Scope,
    ctx: &mut ExtractContext<'_>,
) {
    let Some(name) = child_text(node, "name", ctx) else {
        return;
    };
    ctx.push_symbol(
        node,
        kind,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        visibility(scope.exported),
        false,
    );
}

fn handle_function(node: Node<'_>, kind: SymbolKind, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let Some(name) = child_text(node, "name", ctx) else {
        walk_children(node, scope, ctx);
        return;
    };
    let actual_kind = if kind == SymbolKind::Method && name == "constructor" {
        SymbolKind::Constructor
    } else {
        kind
    };
    let vis = if kind == SymbolKind::Method {
        method_visibility(node, ctx)
    } else {
        visibility(scope.exported)
    };
    let id = ctx.push_symbol(
        node,
        actual_kind,
        name,
        scope.container.as_deref(),
        Some(&scope.parent_id),
        vis,
        false,
    );
    let next_scope = Scope {
        container: join_container(scope.container.as_deref(), name),
        parent_id: id,
        exported: false,
    };
    if let Some(body) = node.child_by_field_name("body") {
        walk_children(body, &next_scope, ctx);
    }
}

fn handle_var_decl(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "variable_declarator" {
            continue;
        }
        let Some(name_node) = child.child_by_field_name("name") else {
            continue;
        };
        let Some(val_node) = child.child_by_field_name("value") else {
            continue;
        };
        let name = ctx.text(name_node).trim();
        let is_fn_val = matches!(
            val_node.kind(),
            "arrow_function" | "function_expression" | "function"
        );
        if name_node.kind() == "identifier" && is_fn_val {
            let id = ctx.push_symbol(
                child,
                SymbolKind::Function,
                name,
                scope.container.as_deref(),
                Some(&scope.parent_id),
                visibility(scope.exported),
                false,
            );
            let next_scope = Scope {
                container: join_container(scope.container.as_deref(), name),
                parent_id: id,
                exported: false,
            };
            walk_children(val_node, &next_scope, ctx);
            continue;
        }
        walk_children(val_node, scope, ctx);
    }
}

fn handle_import(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    if let Some(src) = node.child_by_field_name("source") {
        let stem = last_ident_segment(ctx.text(src));
        if !stem.is_empty() {
            ctx.push_ref(&scope.parent_id, stem, EdgeKind::Imports, line);
        }
    }
    collect_import_identifiers(node, &scope.parent_id, line, ctx);
}

fn collect_import_identifiers(
    node: Node<'_>,
    source_id: &str,
    line: u32,
    ctx: &mut ExtractContext<'_>,
) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "import_specifier" => {
                if let Some(name) = child_text(child, "name", ctx) {
                    ctx.push_ref(source_id, name, EdgeKind::Imports, line);
                }
            }
            "identifier" if node.kind() == "import_clause" => {
                ctx.push_ref(source_id, ctx.text(child), EdgeKind::Imports, line);
            }
            _ => collect_import_identifiers(child, source_id, line, ctx),
        }
    }
}

fn extract_heritage(node: Node<'_>, symbol_id: &str, ctx: &mut ExtractContext<'_>) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "class_heritage" && child.kind() != "extends_type_clause" {
            continue;
        }
        let mut inner = child.walk();
        for clause in child.children(&mut inner) {
            let edge_kind = match clause.kind() {
                "extends_clause" => EdgeKind::Extends,
                "implements_clause" => EdgeKind::Implements,
                _ => continue,
            };
            let line = clause.start_position().row as u32 + 1;
            let mut c2 = clause.walk();
            for item in clause.children(&mut c2) {
                if matches!(
                    item.kind(),
                    "identifier" | "type_identifier" | "member_expression"
                ) {
                    ctx.push_ref(
                        symbol_id,
                        last_ident_segment(ctx.text(item)),
                        edge_kind,
                        line,
                    );
                }
            }
        }
    }
}

fn handle_call(node: Node<'_>, scope: &Scope, ctx: &mut ExtractContext<'_>) {
    let line = node.start_position().row as u32 + 1;
    let target = node
        .child_by_field_name("function")
        .or_else(|| node.child_by_field_name("constructor"));
    if let Some(func) = target {
        let name = extract_callee(func, ctx);
        if !name.is_empty() {
            ctx.push_ref(&scope.parent_id, name, EdgeKind::Calls, line);
        }
    }
    walk_children(node, scope, ctx);
}

fn extract_callee<'a>(node: Node<'_>, ctx: &ExtractContext<'a>) -> &'a str {
    match node.kind() {
        "identifier" | "type_identifier" => ctx.text(node).trim(),
        "member_expression" => node
            .child_by_field_name("property")
            .map(|n| ctx.text(n).trim())
            .unwrap_or(""),
        _ => "",
    }
}

fn method_visibility(node: Node<'_>, ctx: &ExtractContext<'_>) -> Visibility {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        if child.kind() != "accessibility_modifier" {
            continue;
        }
        return match ctx.text(child).trim() {
            "private" => Visibility::Private,
            "protected" => Visibility::Internal,
            _ => Visibility::Public,
        };
    }
    Visibility::Public
}

fn visibility(exported: bool) -> Visibility {
    if exported {
        Visibility::Public
    } else {
        Visibility::Private
    }
}

fn join_container(parent: Option<&str>, name: &str) -> Option<String> {
    match parent {
        Some(p) if !p.is_empty() => Some(format!("{p}.{name}")),
        _ => Some(name.to_string()),
    }
}
