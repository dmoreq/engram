//! TypeScript/TSX/JavaScript extraction: classes, interfaces, methods,
//! arrow functions, exports, imports, and module resolution.

use super::*;

mod imports;

pub(crate) use imports::resolve_ts_module;
pub(super) use imports::{push_ts_module_edge, record_export_ts, record_import_ts};

pub(super) fn collect_heritage(
    node: Node<'_>,
    src: &[u8],
    fx: &mut FileExtraction,
    class_idx: usize,
) {
    // Only outer type nodes are bases. Descending into every identifier turns
    // `Base<Arg>` into a base `Arg` and `std::error::Error` into `std`/`error`.
    let mut stack = vec![node];
    while let Some(n) = stack.pop() {
        match n.kind() {
            "type" => {
                let mut c = n.walk();
                if let Some(inner) = n.named_children(&mut c).next() {
                    stack.push(inner);
                };
            }
            "class_heritage"
            | "extends_clause"
            | "implements_clause"
            | "extends_type_clause"
            | "trait_bounds"
            | "bounds"
            | "argument_list" => push_clause_children(n, &mut stack),
            "call_expression" => record_mixin_base(n, src, fx, class_idx),
            "generic_type"
            | "type_identifier"
            | "identifier"
            | "member_expression"
            | "nested_type_identifier"
            | "scoped_type_identifier"
            | "attribute"
            | "subscript" => record_leaf_base(n, src, fx, class_idx),
            _ => {}
        }
    }
}

/// The clause arms: push every named child back onto the heritage stack.
fn push_clause_children<'a>(n: Node<'a>, stack: &mut Vec<Node<'a>>) {
    let mut c = n.walk();
    let children: Vec<_> = n.named_children(&mut c).collect();
    for child in children.into_iter().rev() {
        stack.push(child);
    }
}

/// The `call_expression` arm: `extends mixin(Base, Other)` records the mixin
/// arguments as bases; a non-resolvable mixin name stays unresolved.
fn record_mixin_base(n: Node<'_>, src: &[u8], fx: &mut FileExtraction, class_idx: usize) {
    if let Some(name) = mixin_bases(n, src, fx, class_idx) {
        if matches!(fx.lang, Lang::TypeScript | Lang::Tsx | Lang::JavaScript) {
            fx.unresolved_inherits
                .push((name, n.start_position().row + 1));
        }
    }
}

/// The leaf arms: the node IS a base name — resolve its dotted chain.
fn record_leaf_base(n: Node<'_>, src: &[u8], fx: &mut FileExtraction, class_idx: usize) {
    if let Some(chain) = dotted_chain(n, src) {
        fx.inherits.push((class_idx, chain));
    }
}

/// `extends mixin(Base, Other)`: only the first identifier argument. Returns
/// the fallback name when no identifier argument resolved.
fn mixin_bases(
    node: Node<'_>,
    src: &[u8],
    fx: &mut FileExtraction,
    class_idx: usize,
) -> Option<String> {
    if let Some(args) = node.child_by_field_name("arguments") {
        let mut cursor = args.walk();
        for arg in args.named_children(&mut cursor) {
            if matches!(
                arg.kind(),
                "identifier" | "type_identifier" | "member_expression" | "scoped_type_identifier"
            ) {
                if let Some(chain) = dotted_chain(arg, src) {
                    fx.inherits.push((class_idx, chain));
                }
                return None;
            }
        }
    }
    Some(
        node.child_by_field_name("function")
            .map(|f| text(f, src))
            .unwrap_or_else(|| text(node, src)),
    )
}

pub(super) fn define_method_ts<'a>(w: &mut Walker<'a, '_, '_>) {
    // method_definition: name field is a property_identifier inside a class body.
    let Some(name_node) = w.node.child_by_field_name("name") else {
        push_children_rev(w.work, w.cursor, w.node);
        return;
    };
    // Object-literal method shorthand `{ foo() { bar(); } }` is not a class
    // member: descend into the body so its call sites are traversed instead
    // of silently dropping them.
    if w.node.parent().map(|p| p.kind()) != Some("class_body") {
        push_children_rev(w.work, w.cursor, w.node);
        return;
    }
    let Some(class_qn) = w.ctx.class_stack.last().cloned() else {
        push_children_rev(w.work, w.cursor, w.node);
        return;
    };
    let name = text(name_node, w.src);
    let qualname = format!("{class_qn}.{name}");
    if let Some(rt) = w.node.child_by_field_name("return_type") {
        if let Some(chain) = type_dotted_chain(rt, w.src) {
            w.fx.bindings.return_types.push((qualname.clone(), chain));
        }
    }
    let spec = w.callable_spec(SymbolKind::Method, &name, &qualname);
    apply_jsdoc(w.fx, w.node, w.src, &qualname);
    define_callable(w, &spec);
}

/// Fold a JavaScript declaration's JSDoc tags into the binding tables.
/// TypeScript/TSX already carry real annotations, so this is a no-op there.
pub(super) fn apply_jsdoc(fx: &mut FileExtraction, node: Node<'_>, src: &[u8], qualname: &str) {
    if fx.lang != Lang::JavaScript {
        return;
    }
    let Some(tags) = jsdoc::tags_before(node, src) else {
        return;
    };
    for (var, ann_dotted) in tags.params {
        fx.bindings.params.push(ParamType {
            var,
            ann_dotted,
            scope_func: qualname.to_string(),
        });
    }
    if let Some(chain) = tags.returns {
        fx.bindings.return_types.push((qualname.to_string(), chain));
    }
}

/// ES2022 class fields (`engine = new Engine()`, `onKeyDown = (e) => {...}`).
/// A function-valued field is a real method symbol so `this.onKeyDown` and
/// `Game.onKeyDown` resolve; any other field records its class for
/// `this.<field>.m()` receiver typing.
pub(super) fn define_field_ts<'a>(w: &mut Walker<'a, '_, '_>) {
    let name_node = w
        .node
        .child_by_field_name("property")
        .or_else(|| w.node.child_by_field_name("name"));
    let Some(name_node) = name_node else {
        push_children_rev(w.work, w.cursor, w.node);
        return;
    };
    let name = text(name_node, w.src);
    let value = w.node.child_by_field_name("value");
    let is_fn = value.is_some_and(|v| {
        matches!(
            v.kind(),
            "arrow_function" | "function" | "function_expression"
        )
    });
    let class_qn = w.ctx.class_stack.last().cloned();
    let Some(class_qn) = class_qn else {
        push_children_rev(w.work, w.cursor, w.node);
        return;
    };
    if is_fn {
        let Some(value) = value else { return };
        let qualname = format!("{class_qn}.{name}");
        let spec = w.callable_spec(SymbolKind::Method, &name, &qualname);
        w.push_callable(&spec);
        apply_jsdoc(w.fx, w.node, w.src, &qualname);
        collect_arrow_params(w, value, &qualname, None);
        w.ctx.func_stack.push(qualname);
        w.work.push(Step::PopFunc);
        push_children_rev(w.work, w.cursor, value);
        return;
    }
    let target = w
        .node
        .child_by_field_name("type")
        .and_then(|ty| dotted_chain(ty, w.src))
        .or_else(|| value.and_then(|v| direct_call_target(v, w.src)))
        .or_else(|| jsdoc_field_type(w.fx, w.node, w.src));
    if let Some(target_dotted) = target {
        w.fx.bindings.self_fields.push(SelfField {
            class_qn,
            field: name,
            target_dotted,
            site_line: w.node.start_position().row + 1,
        });
    }
    // The initializer can still hold call sites (`engine = buildEngine()`,
    // `list = [new Item()]`); traverse it without registering a symbol.
    if let Some(value) = value {
        push_children_rev(w.work, w.cursor, value);
    }
}

fn jsdoc_field_type(fx: &FileExtraction, node: Node<'_>, src: &[u8]) -> Option<Vec<String>> {
    if fx.lang != Lang::JavaScript {
        return None;
    }
    jsdoc::tags_before(node, src).and_then(|tags| tags.ty)
}

/// True when a TS declaration is the target of `export default`.
pub(super) fn ts_default_export_ancestor(node: Node<'_>) -> bool {
    let mut cur = node.parent();
    while let Some(n) = cur {
        if n.kind() == "export_statement" {
            let mut cursor = n.walk();
            return n.children(&mut cursor).any(|c| c.kind() == "default");
        }
        match n.kind() {
            "variable_declarator"
            | "lexical_declaration"
            | "variable_declaration"
            | "parenthesized_expression" => cur = n.parent(),
            _ => return false,
        }
    }
    false
}

/// Module-level `const X = () => {...}` / `= function() {...}` -> function
/// symbol (React components and hooks live here).
pub(super) fn record_ts_arrow_function<'a>(w: &mut Walker<'a, '_, '_>) -> bool {
    if !w.ctx.class_stack.is_empty() || !w.ctx.func_stack.is_empty() {
        return false; // nested functions are not indexed symbols
    }
    let Some(name_node) = w.node.child_by_field_name("name") else {
        return false;
    };
    let Some(value) = w.node.child_by_field_name("value") else {
        return false;
    };
    if !matches!(
        value.kind(),
        "arrow_function" | "function" | "function_expression"
    ) {
        return false;
    }
    let name = text(name_node, w.src);
    let qualname = format!("{}.{}", w.fx.module, name);
    if let Some(rt) = value.child_by_field_name("return_type") {
        if let Some(chain) = type_dotted_chain(rt, w.src) {
            w.fx.bindings.return_types.push((qualname.clone(), chain));
        }
    }
    w.fx.push_symbol(NewSymbol::from_node(
        w,
        SymbolKind::Function,
        name.clone(),
        qualname.clone(),
        w.node,
        value,
        is_test_item(w.fx, w.ctx, &name),
    ));
    apply_jsdoc(w.fx, w.node, w.src, &qualname);
    w.ctx.func_stack.push(qualname.clone());
    collect_arrow_params(w, value, &qualname, None);
    w.work.push(Step::PopFunc);
    push_children_rev(w.work, w.cursor, value);
    true
}

/// TS `const value = new C()` receiver binding. Unknown initializers emit an
/// empty shadow assignment so local bindings shadow outer/imported names.
pub(super) fn record_ts_variable_binding(
    node: Node<'_>,
    src: &[u8],
    fx: &mut FileExtraction,
    ctx: &mut WalkCtx,
) {
    let Some(name) = node
        .child_by_field_name("name")
        .and_then(|n| pattern_name(n, src))
    else {
        return;
    };
    let line = node.start_position().row + 1;
    let mut has_type = if let Some(ty) = node.child_by_field_name("type") {
        let chain = dotted_chain(ty, src);
        let ok = chain.is_some();
        push_param_type(fx, name.clone(), chain, &ctx.scope_func());
        ok
    } else {
        false
    };
    // JavaScript has no annotations: a JSDoc `@type {Engine}` on the
    // declaration types the variable exactly like a TS annotation.
    if !has_type && fx.lang == Lang::JavaScript {
        if let Some(chain) = jsdoc::tags_before(node, src).and_then(|t| t.ty) {
            push_param_type(fx, name.clone(), Some(chain), &ctx.scope_func());
            has_type = true;
        }
    }
    let Some(value) = node.child_by_field_name("value") else {
        if !has_type {
            push_assignment(fx, name, Vec::new(), ctx, line);
        }
        return;
    };
    // An explicit annotation (TS type or JSDoc `@type`) outranks whatever the
    // initializer suggests: the annotation is already recorded above.
    if has_type {
        return;
    }
    // Factory binding (`const sim = createSim()`) and constructor binding
    // (`const sim = new Sim()`) both type the receiver: `direct_call_target`
    // accepts a direct call or `new` expression, and return-type resolution
    // follows the factory's `@returns`/annotation.
    if let Some(chain) = direct_call_target(value, src) {
        push_assignment(fx, name, chain, ctx, line);
        return;
    }
    push_assignment(fx, name, Vec::new(), ctx, line);
}

/// TS/TSX/JSX static ESM imports. Relative sources resolve by module path;
/// bare/aliased sources bind as EXTERNAL (calls into them drop with the
/// builtin counter, not the unresolved counter).
pub(super) fn visit_ts_node<'a>(w: &mut Walker<'a, '_, '_>) -> bool {
    match w.node.kind() {
        "class_declaration"
        | "abstract_class_declaration"
        | "type_alias_declaration"
        | "enum_declaration" => {
            define_class_symbol(w, SymbolKind::Class);
        }
        "function_declaration" | "generator_function_declaration" => {
            define_function(w, SymbolKind::Function);
        }
        "interface_declaration" => define_class_symbol(w, SymbolKind::Interface),
        "method_definition" => define_method_ts(w),
        "field_definition" | "public_field_definition" => define_field_ts(w),
        "variable_declarator" => {
            if !record_ts_arrow_function(w) {
                record_ts_variable_binding(w.node, w.src, w.fx, w.ctx);
                push_children_rev(w.work, w.cursor, w.node);
            }
        }
        "arrow_function" | "function_expression" => {
            let start = w.node.start_position().row + 1;
            let end = w.node.end_position().row + 1;
            let node = w.node;
            let scope = w.ctx.scope_func();
            collect_arrow_params(w, node, &scope, Some((start, end)));
            push_children_rev(w.work, w.cursor, w.node);
        }
        "new_expression" => {
            record_call(w.node, w.src, w.fx, w.ctx);
            push_children_rev(w.work, w.cursor, w.node);
        }
        "import_statement" => record_import_ts(w.node, w.src, w.fx),
        "export_statement" => {
            record_export_ts(w.node, w.src, w.fx);
            push_children_rev(w.work, w.cursor, w.node);
        }
        "internal_module" | "module" => visit_internal_module(w),
        "assignment_expression" => {
            record_reassignment(w.node, w.src, w.fx, w.ctx);
            push_children_rev(w.work, w.cursor, w.node);
        }
        _ => return false,
    }
    true
}

fn visit_internal_module<'a>(w: &mut Walker<'a, '_, '_>) {
    let name = w
        .node
        .child_by_field_name("name")
        .map(|n| text(n, w.src))
        .unwrap_or_default();
    let parent = w.ctx.enclosing_scope(&w.fx.module);
    let qualname = format!("{parent}.{name}");
    let item_is_test = is_test_item(w.fx, w.ctx, &name);
    push_scope_symbol(w.fx, w.node, w.src, name, &qualname, item_is_test);
    w.ctx.mod_stack.push(qualname);
    let mut cursor = w.node.walk();
    let children: Vec<_> = w.node.children(&mut cursor).collect();
    w.work.push(Step::PopMod);
    for child in children.into_iter().rev() {
        if child.child_by_field_name("body").is_some() || child.kind() == "statement_block" {
            push_children_rev(w.work, w.cursor, child);
        }
    }
}
