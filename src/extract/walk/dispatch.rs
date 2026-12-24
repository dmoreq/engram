//! AST node traversal dispatch, language visitors, and symbol definitions.

use super::*;

/// One pending traversal step. `Visit` dispatches a node; the restore steps
/// run AFTER every step pushed above them, so a scope push in a match arm can
/// be paired with its pop without recursion: the arm pushes `Pop*` first and
/// the body's children second, and the LIFO order replays the old
/// push/walk/pop sequence (R6d Blocker 1, iterative form).
pub(crate) enum Step<'a> {
    Visit(Node<'a>),
    PopFunc,
    PopClass,
    PopMod,
    RestoreTest(bool),
}

/// Queue `node`'s children for visiting in source order (reversed push).
pub(super) fn push_children_rev<'a>(
    work: &mut Vec<Step<'a>>,
    cursor: &mut tree_sitter::TreeCursor<'a>,
    node: Node<'a>,
) {
    if node.child_count() == 0 {
        return;
    }
    let base = work.len();
    cursor.reset(node);
    for child in node.children(cursor) {
        work.push(Step::Visit(child));
    }
    work[base..].reverse();
}

/// Entry point for one subtree. The traversal is heap-bound: `run_steps` owns
/// the only loop, and `visit_node` must only QUEUE children on that same stack
/// (`push_children_rev`), never call back into this function. A recursive
/// re-entry would make depth stack-bound and abort the build on deeply nested
/// calls (stack overflow, not catchable by `catch_unwind`).
pub(crate) fn walk_children(
    node: Node<'_>,
    src: &[u8],
    fx: &mut FileExtraction,
    ctx: &mut WalkCtx,
) {
    let mut work: Vec<Step<'_>> = Vec::new();
    let mut cursor = node.walk();
    push_children_rev(&mut work, &mut cursor, node);
    run_steps(&mut work, &mut cursor, src, fx, ctx);
}

fn run_steps<'a>(
    work: &mut Vec<Step<'a>>,
    cursor: &mut tree_sitter::TreeCursor<'a>,
    src: &[u8],
    fx: &mut FileExtraction,
    ctx: &mut WalkCtx,
) {
    while let Some(step) = work.pop() {
        match step {
            Step::Visit(node) => {
                let mut w = Walker {
                    node,
                    src,
                    fx: &mut *fx,
                    ctx: &mut *ctx,
                    work: &mut *work,
                    cursor: &mut *cursor,
                };
                visit_node(&mut w);
            }
            Step::PopFunc => {
                ctx.func_stack.pop();
            }
            Step::PopClass => {
                ctx.class_stack.pop();
            }
            Step::PopMod => {
                ctx.mod_stack.pop();
            }
            Step::RestoreTest(was) => {
                ctx.test_scope = was;
            }
        }
    }
}

/// Dispatch one node by language, then handle the kinds every language shares.
/// The per-language matches keep the original arm precedence: overlapping
/// kinds (`import_statement`, `mod_item`) are separated by language here.
fn visit_node<'a>(w: &mut Walker<'a, '_, '_>) {
    shadow::record_pattern_bindings(w);
    let handled = match w.fx.lang {
        Lang::Rust => rust::visit_rust_node(w),
        Lang::Python => python::visit_python_node(w),
        Lang::TypeScript | Lang::Tsx | Lang::JavaScript => typescript::visit_ts_node(w),
        // Web grammars are extracted by their own whole-document passes, not
        // through the step-stack walker.
        Lang::Html | Lang::Svg | Lang::Css => true,
    };
    if handled {
        return;
    }
    match w.node.kind() {
        "call" | "call_expression" => visit_call(w),
        "pair" | "keyword_argument" => {
            if let Some(value) = w.node.child_by_field_name("value") {
                record_callback(value, w.src, w.fx, w.ctx);
            }
            push_children_rev(w.work, w.cursor, w.node);
        }
        "shorthand_property_identifier" => record_callback(w.node, w.src, w.fx, w.ctx),
        _ => push_children_rev(w.work, w.cursor, w.node),
    }
}

/// Define a class-shaped symbol and collect its heritage. Shared by the TS
/// family (`class_declaration`, `interface_declaration`) and Rust
/// (`struct_item`/`enum_item`/`trait_item`): `typescript::collect_heritage`
/// walks both the TS clause kinds and the Rust `trait_bounds` kind.
pub(super) fn define_class_symbol<'a>(w: &mut Walker<'a, '_, '_>, kind: SymbolKind) {
    let Some(name_node) = w.node.child_by_field_name("name") else {
        return;
    };
    let name = text(name_node, w.src);
    let parent_qn = w.ctx.enclosing_scope(&w.fx.module);
    let qualname = format!("{parent_qn}.{name}");
    let sym_idx = w.fx.symbols.len();
    w.fx.push_symbol(NewSymbol::from_node(
        w,
        kind,
        name.clone(),
        qualname.clone(),
        w.node,
        w.node,
        is_test_item(w.fx, w.ctx, &name),
    ));
    // Heritage: extends X / implements Y / trait bounds.
    collect_type_heritage(w.node, w.src, w.fx, sym_idx);
    // `export default class Foo` binds the "default" alias like functions do.
    bind_default_export(w, &name);
    if let Some(body) = w.node.child_by_field_name("body") {
        w.ctx.class_stack.push(qualname);
        w.work.push(Step::PopClass);
        push_children_rev(w.work, w.cursor, body);
    }
}

fn collect_type_heritage(node: Node<'_>, src: &[u8], fx: &mut FileExtraction, sym_idx: usize) {
    let mut cursor = node.walk();
    for child in node.children(&mut cursor) {
        match child.kind() {
            "class_heritage" | "implements_clause" | "extends_type_clause" => {
                typescript::collect_heritage(child, src, fx, sym_idx);
            }
            _ => {}
        }
    }
    if let Some(bases) = node.child_by_field_name("superclasses") {
        let mut bases_cursor = bases.walk();
        for b in bases.named_children(&mut bases_cursor) {
            if let Some(chain) = dotted_chain(b, src) {
                fx.inherits.push((sym_idx, chain));
            }
        }
    }
    if let Some(bounds) = node.child_by_field_name("bounds") {
        typescript::collect_heritage(bounds, src, fx, sym_idx);
    }
}

/// Register one module/namespace scope symbol.
pub(super) fn push_scope_symbol(
    fx: &mut FileExtraction,
    node: Node<'_>,
    src: &[u8],
    name: String,
    qualname: &str,
    is_test: bool,
) {
    let lang = fx.lang;
    fx.push_symbol(NewSymbol {
        kind: SymbolKind::Module,
        name,
        qualname: qualname.to_string(),
        file_idx: fx.file_idx,
        signature: String::new(),
        doc_summary: doc::doc_summary_for(node, src, lang),
        line_start: node.start_position().row + 1,
        line_end: node.end_position().row + 1,
        is_test,
        return_type: String::new(),
        ..Default::default()
    });
}

/// True when an item inherits the test flag from its file, scope, or name.
pub(super) fn is_test_item(fx: &FileExtraction, ctx: &WalkCtx, name: &str) -> bool {
    fx.is_test_file || ctx.test_scope || crate::extract::is_test_name(name)
}

fn visit_call<'a>(w: &mut Walker<'a, '_, '_>) {
    record_call(w.node, w.src, w.fx, w.ctx);
    let ts_test_call = matches!(w.fx.lang, Lang::TypeScript | Lang::Tsx | Lang::JavaScript)
        && w.node
            .child_by_field_name("function")
            .map(|f| node_str(f, w.src))
            .is_some_and(|callee| {
                let root = callee.split('.').next().unwrap_or(callee);
                matches!(root, "describe" | "it" | "test" | "suite")
            });
    if ts_test_call {
        let was_test_scope = w.ctx.test_scope;
        w.ctx.test_scope = true;
        w.work.push(Step::RestoreTest(was_test_scope));
        push_children_rev(w.work, w.cursor, w.node);
    } else {
        push_children_rev(w.work, w.cursor, w.node);
    }
}

pub(super) fn record_call(node: Node<'_>, src: &[u8], fx: &mut FileExtraction, ctx: &mut WalkCtx) {
    let f = node
        .child_by_field_name("function")
        .or_else(|| node.child_by_field_name("constructor"));
    let Some(f) = f else { return };
    record_dom_refs(node, src, fx, ctx);
    if let Some(args) = node.child_by_field_name("arguments") {
        let mut cursor = args.walk();
        for arg in args.named_children(&mut cursor) {
            record_callback(arg, src, fx, ctx);
        }
    }
    if try_ts_module_import(node, f, src, fx, ctx) {
        return;
    }
    if let Some(callee) = callee_for(f, src, fx.lang) {
        fx.calls.push(call_site(node, ctx, callee));
    }
}

fn callee_for(node: Node<'_>, src: &[u8], lang: Lang) -> Option<Callee> {
    let mut chain = dotted_chain(node, src)?;
    if chain.len() == 1 {
        return chain.pop().map(Callee::Name);
    }
    if lang == Lang::Rust && node.kind() == "scoped_identifier" {
        match chain.first().map(String::as_str) {
            Some("self") => chain[0] = "self::".to_string(),
            Some("super") => chain[0] = "super::".to_string(),
            _ => {}
        }
    }
    Some(Callee::Attr(chain))
}

fn call_site(node: Node<'_>, ctx: &WalkCtx, callee: Callee) -> CallSite {
    CallSite {
        line: node.start_position().row + 1,
        scope_func: ctx.scope_func(),
        scope_class: ctx.class_stack.last().cloned(),
        scope_mod: ctx.mod_stack.last().cloned(),
        callee,
    }
}

pub(super) fn record_callback(node: Node<'_>, src: &[u8], fx: &mut FileExtraction, ctx: &WalkCtx) {
    let value = if node.kind() == "reference_expression" {
        let Some(value) = node.child_by_field_name("value") else {
            return;
        };
        value
    } else {
        node
    };
    let callee = match value.kind() {
        "identifier" | "shorthand_property_identifier" => Callee::Name(text(value, src)),
        "scoped_identifier" | "attribute" | "member_expression" => {
            let Some(callee) = callee_for(value, src, fx.lang) else {
                return;
            };
            callee
        }
        _ => return,
    };
    fx.bindings
        .callback_refs
        .push(call_site(value, ctx, callee));
}

fn try_ts_module_import(
    node: Node<'_>,
    f: Node<'_>,
    src: &[u8],
    fx: &mut FileExtraction,
    ctx: &WalkCtx,
) -> bool {
    if !matches!(fx.lang, Lang::TypeScript | Lang::Tsx | Lang::JavaScript) {
        return false;
    }
    let callee = node_str(f, src);
    if callee != "require" && callee != "import" {
        return false;
    }
    let Some(arg) = node
        .child_by_field_name("arguments")
        .and_then(|args| args.named_child(0))
        .filter(|arg| arg.kind() == "string")
    else {
        return false;
    };
    let line = node.start_position().row + 1;
    let module = typescript::push_ts_module_edge(fx, src, arg, line);
    if callee == "require" {
        bind_commonjs_require(node, &module, line, src, fx, &ctx.scope_func());
    }
    true
}

fn bind_require_object_pattern(
    lhs: Node<'_>,
    module: &str,
    line: usize,
    src: &[u8],
    fx: &mut FileExtraction,
    scope: &str,
) {
    let mut cur = lhs.walk();
    for child in lhs.children(&mut cur) {
        let (orig, bound) = match child.kind() {
            "shorthand_property_identifier_pattern" => {
                let name = text(child, src);
                (name.clone(), name)
            }
            "pair_pattern" => {
                let (Some(k), Some(v)) = (
                    child.child_by_field_name("key"),
                    child.child_by_field_name("value"),
                ) else {
                    continue;
                };
                if v.kind() != "identifier" {
                    continue;
                }
                (text(k, src), text(v, src))
            }
            _ => continue,
        };
        fx.bindings.aliases.push((
            scope.to_string(),
            bound,
            ImportTarget::Symbol {
                module: module.to_string(),
                name: orig.clone(),
            },
        ));
        fx.import_edges
            .push(ImportEdgeCandidate::symbol(line, module.to_string(), orig));
    }
}

fn bind_commonjs_require(
    call_node: Node<'_>,
    module: &str,
    line: usize,
    src: &[u8],
    fx: &mut FileExtraction,
    scope: &str,
) {
    let Some(parent) = call_node.parent() else {
        return;
    };
    if parent.kind() != "variable_declarator"
        || parent
            .child_by_field_name("value")
            .is_none_or(|v| v.id() != call_node.id())
    {
        return;
    }
    let Some(lhs) = parent.child_by_field_name("name") else {
        return;
    };
    match lhs.kind() {
        "identifier" => {
            fx.bindings.aliases.push((
                scope.to_string(),
                text(lhs, src),
                ImportTarget::ModuleRoot {
                    path: module.to_string(),
                },
            ));
        }
        "object_pattern" => bind_require_object_pattern(lhs, module, line, src, fx, scope),
        _ => {}
    }
}

pub(super) fn define_scoped_function<'a>(w: &mut Walker<'a, '_, '_>) {
    let parent_qn = w.ctx.enclosing_scope(&w.fx.module);
    let kind = if w.ctx.class_stack.last().map(|s| s.as_str()) == Some(parent_qn) {
        SymbolKind::Method
    } else {
        SymbolKind::Function
    };
    define_function(w, kind);
}

pub(super) fn define_function<'a>(w: &mut Walker<'a, '_, '_>, kind: SymbolKind) {
    let Some(name_node) = w.node.child_by_field_name("name") else {
        return;
    };
    let name = text(name_node, w.src);
    let qualname = format!("{}.{name}", w.ctx.enclosing_scope(&w.fx.module));
    let mut spec = w.callable_spec(kind, &name, &qualname);
    if w.fx.lang == Lang::Rust && rust::has_test_attr(w.node, w.src) {
        spec.is_test = true;
    }
    if let Some(rt) = w.node.child_by_field_name("return_type") {
        let ty = if w.fx.lang == Lang::Rust {
            unwrap_ref_type(rt)
        } else {
            rt
        };
        if let Some(chain) = type_dotted_chain(ty, w.src) {
            w.push_return_type(qualname.clone(), chain);
        }
    }
    typescript::apply_jsdoc(w.fx, w.node, w.src, &qualname);
    w.push_callable(&spec);
    bind_default_export(w, &name);
    w.finish_callable(&spec);
}

pub(super) fn define_callable<'a>(w: &mut Walker<'a, '_, '_>, spec: &CallableSpec<'_>) {
    w.push_callable(spec);
    w.finish_callable(spec);
}

fn bind_default_export<'a>(w: &mut Walker<'a, '_, '_>, name: &str) {
    if !matches!(w.fx.lang, Lang::TypeScript | Lang::Tsx | Lang::JavaScript) {
        return;
    }
    if !typescript::ts_default_export_ancestor(w.node) {
        return;
    }
    let module = w.fx.module.clone();
    w.push_alias(
        "",
        "default".to_string(),
        ImportTarget::Symbol {
            module,
            name: name.to_string(),
        },
    );
}
