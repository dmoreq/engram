//! Names introduced by binding patterns outside plain assignments: loop
//! variables, `with`/`except` aliases, walrus targets, destructuring,
//! `if let`, match arms, lambdas, and closures. Each one hides a same-named
//! outer function or typed variable, so a call through it must stay
//! unresolved instead of binding to the outer symbol.

use super::*;

/// Fields that hold a type, default value, or guard: never a bound name.
const NON_BINDING_FIELDS: [&str; 4] = ["type", "value", "right", "condition"];

/// Collect every name a binding pattern introduces. Expression-shaped targets
/// (`self.x`, `a[i]`) and path or type positions bind nothing.
pub(super) fn pattern_idents(node: Node<'_>, src: &[u8], out: &mut Vec<String>) {
    match node.kind() {
        "identifier" | "shorthand_property_identifier_pattern" | "shorthand_field_identifier" => {
            out.push(text(node, src));
        }
        "attribute"
        | "subscript"
        | "member_expression"
        | "subscript_expression"
        | "scoped_identifier"
        | "call"
        | "call_expression"
        | "type_identifier"
        | "field_identifier"
        | "property_identifier" => {}
        "pair_pattern" => recurse_field(node, &["value"], src, out),
        "field_pattern" => recurse_field(node, &["pattern", "name"], src, out),
        "assignment_pattern" | "object_assignment_pattern" => {
            recurse_field(node, &["left"], src, out);
        }
        "default_parameter" | "typed_default_parameter" => {
            recurse_field(node, &["name"], src, out);
        }
        _ => recurse_children(node, src, out),
    }
}

/// Recurse into the first present field of `fields`.
fn recurse_field(node: Node<'_>, fields: &[&str], src: &[u8], out: &mut Vec<String>) {
    let child = fields.iter().find_map(|f| node.child_by_field_name(f));
    if let Some(child) = child {
        pattern_idents(child, src, out);
    }
}

fn recurse_children(node: Node<'_>, src: &[u8], out: &mut Vec<String>) {
    let skipped: Vec<usize> = NON_BINDING_FIELDS
        .iter()
        .filter_map(|f| node.child_by_field_name(f))
        .map(|n| n.id())
        .collect();
    let mut cursor = node.walk();
    for child in node.named_children(&mut cursor) {
        if !skipped.contains(&child.id()) {
            pattern_idents(child, src, out);
        }
    }
}

/// Every name one parameter node binds (`x`, `{ a, b }`, `(a, b): T`).
pub(super) fn param_bindings(p: Node<'_>, src: &[u8]) -> Vec<String> {
    let mut out = Vec::new();
    pattern_idents(p, src, &mut out);
    if out.is_empty() {
        out.extend(param_binding(p, src));
    }
    out
}

/// Untyped bindings visible from the pattern's line to the end of the scope.
fn shadow_from_line(w: &mut Walker<'_, '_, '_>, pattern: Option<Node<'_>>) {
    let Some(pattern) = pattern else {
        return;
    };
    let mut vars = Vec::new();
    pattern_idents(pattern, w.src, &mut vars);
    let line = pattern.start_position().row + 1;
    for var in vars {
        push_assignment(w.fx, var, Vec::new(), w.ctx, line);
    }
}

/// Untyped bindings visible only inside `range` (a lambda, closure,
/// comprehension, or match arm).
fn shadow_in_range(w: &mut Walker<'_, '_, '_>, pattern: Option<Node<'_>>, range: Node<'_>) {
    let Some(pattern) = pattern else {
        return;
    };
    let mut vars = Vec::new();
    pattern_idents(pattern, w.src, &mut vars);
    let scope_func = w.ctx.scope_func();
    for var in vars {
        w.fx.bindings.arrow_params.push(ArrowParam {
            var,
            scope_func: scope_func.clone(),
            start_line: range.start_position().row + 1,
            end_line: range.end_position().row + 1,
        });
    }
}

/// Record the shadowing bindings of the walked node. Traversal is unchanged:
/// the language visitors still decide which children are walked.
pub(super) fn record_pattern_bindings(w: &mut Walker<'_, '_, '_>) {
    let node = w.node;
    let field = |name: &str| node.child_by_field_name(name);
    match (w.fx.lang, node.kind()) {
        (Lang::Python, "for_statement") => shadow_from_line(w, field("left")),
        (Lang::Python, "as_pattern_target") => shadow_from_line(w, Some(node)),
        (Lang::Python, "except_clause") => shadow_from_line(w, field("alias")),
        (Lang::Python, "named_expression") => shadow_from_line(w, field("name")),
        (Lang::Python, "for_in_clause") => {
            shadow_in_range(w, field("left"), node.parent().unwrap_or(node));
        }
        (Lang::Python, "lambda") => shadow_in_range(w, field("parameters"), node),
        (Lang::TypeScript | Lang::Tsx | Lang::JavaScript, "for_in_statement") => {
            shadow_from_line(w, field("left"));
        }
        (Lang::TypeScript | Lang::Tsx | Lang::JavaScript, "catch_clause") => {
            shadow_from_line(w, field("parameter"));
        }
        (Lang::TypeScript | Lang::Tsx | Lang::JavaScript, "variable_declarator") => {
            shadow_ts_destructuring(w);
        }
        (Lang::Rust, "for_expression") => shadow_from_line(w, field("pattern")),
        (Lang::Rust, "let_condition") => shadow_from_line(w, field("pattern")),
        (Lang::Rust, "let_declaration") => {
            // `record_rust_let` owns the single-name form and its typing.
            let pattern = field("pattern").filter(|p| p.kind() != "identifier");
            shadow_from_line(w, pattern);
        }
        (Lang::Rust, "match_arm") => shadow_in_range(w, field("pattern"), node),
        (Lang::Rust, "closure_expression") => shadow_in_range(w, field("parameters"), node),
        _ => {}
    }
}

/// `const { save } = opts` / `const [a, b] = pair`. A destructured `require`
/// or dynamic `import` is an import binding and is left to the import pass.
fn shadow_ts_destructuring(w: &mut Walker<'_, '_, '_>) {
    let Some(name) = w.node.child_by_field_name("name") else {
        return;
    };
    if !matches!(name.kind(), "object_pattern" | "array_pattern") {
        return;
    }
    let value = w.node.child_by_field_name("value").map(|v| text(v, w.src));
    let is_import = value
        .as_deref()
        .is_some_and(|v| v.starts_with("require(") || v.contains("import("));
    if !is_import {
        shadow_from_line(w, Some(name));
    }
}
