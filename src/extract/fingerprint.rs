//! Single-pass Tree-sitter AST structural fingerprinting for code symbols.
//!
//! Computes:
//! - `ast_minhash`: 16 x u32 LE (64 bytes) MinHash over bottom-up Merkle subtree
//!   hashes of height 2..=4 (empty when `ast_nodes < 6`).
//! - `stmt_hashes`: up to 16 x u64 LE winnowed hashes over sliding 6-statement
//!   windows in the callable body.
//! - `ast_nodes`: count of non-trivia AST nodes in the symbol subtree.
//! - `ast_flags`: bitmask (`AST_FLAG_TRIVIAL_PASSTHROUGH`,
//!   `AST_FLAG_ROOT_PUBLIC_EXPORT`, `AST_FLAG_INLINE_SCRIPT`,
//!   `AST_FLAG_CALLBACK_REF`, `AST_FLAG_PUBLIC_VIS`).

use std::collections::HashSet;

use tree_sitter::Node;

use crate::extract::SymbolKind;
use crate::parse::Lang;

mod visibility;

pub const AST_FLAG_TRIVIAL_PASSTHROUGH: u32 = 1 << 0;
pub const AST_FLAG_ROOT_PUBLIC_EXPORT: u32 = 1 << 1;
pub const AST_FLAG_INLINE_SCRIPT: u32 = 1 << 2;
pub const AST_FLAG_CALLBACK_REF: u32 = 1 << 3;
pub const AST_FLAG_PUBLIC_VIS: u32 = 1 << 4;

const MINHASH_K: usize = 16;
const STMT_WINDOW: usize = 6;
const STMT_MAX_HASHES: usize = 16;

const MINHASH_SEEDS: [u64; MINHASH_K] = [
    0x9e37_79b9_7f4a_7c15,
    0xbf58_476d_1ce4_e5b9,
    0x94d0_49bb_1331_11eb,
    0x2545_f491_4f6c_dd1d,
    0x517c_c1b7_2722_0a95,
    0x6a09_e667_f3bc_c908,
    0xbb67_ae85_84ca_a73b,
    0x3c6e_f372_fe94_f82b,
    0xa54f_f53a_5f1d_36f1,
    0x510e_527f_ade6_82d1,
    0x9b05_688c_2b3e_6c1f,
    0x1f83_d9ab_fb41_bd6b,
    0x5be0_cd19_137e_2179,
    0x85eb_ca6b_c2b2_ae35,
    0xc2b2_ae3d_27d4_eb4f,
    0x1656_67b1_9e37_79f9,
];

#[derive(Debug, Clone)]
pub struct AstFingerprint {
    pub ast_minhash: Vec<u8>,
    pub stmt_hashes: Vec<u8>,
    pub ast_nodes: u32,
    pub ast_flags: u32,
    pub cyclomatic: u32,
}

impl Default for AstFingerprint {
    fn default() -> Self {
        Self {
            ast_minhash: Vec::new(),
            stmt_hashes: Vec::new(),
            ast_nodes: 0,
            ast_flags: 0,
            cyclomatic: 1,
        }
    }
}

/// Compute structural fingerprint and flags for a symbol's AST node.
pub(crate) fn compute_fingerprint(
    lang: Lang,
    rel_path: &str,
    kind: SymbolKind,
    name: &str,
    node: Node<'_>,
    src: &[u8],
) -> AstFingerprint {
    let mut flags = 0u32;
    if visibility::is_root_public_export(lang, rel_path, name, node, src) {
        flags |= AST_FLAG_ROOT_PUBLIC_EXPORT;
    }
    if visibility::is_public_vis(lang, name, node, src) {
        flags |= AST_FLAG_PUBLIC_VIS;
    }
    if !matches!(kind, SymbolKind::Function | SymbolKind::Method) {
        let ast_nodes = count_non_trivia(node);
        return AstFingerprint {
            ast_nodes,
            ast_flags: flags,
            ..Default::default()
        };
    }
    if is_trivial_passthrough(lang, node, src) {
        flags |= AST_FLAG_TRIVIAL_PASSTHROUGH;
    }
    let body = body_node(node).unwrap_or(node);
    let (ast_nodes, ast_minhash, stmt_hashes, cyclomatic) = walk_merkle(body, body, src);
    AstFingerprint {
        ast_minhash,
        stmt_hashes,
        ast_nodes,
        ast_flags: flags,
        cyclomatic,
    }
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9e37_79b9_7f4a_7c15);
    x = (x ^ (x >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    x ^ (x >> 31)
}

#[inline]
fn fnv1a_bytes(seed: u64, bytes: &[u8]) -> u64 {
    let mut h = seed;
    for &b in bytes {
        h ^= u64::from(b);
        h = h.wrapping_mul(0x0000_0100_0000_01b3);
    }
    h
}

fn is_trivia_leaf(node: Node<'_>, src: &[u8]) -> bool {
    let kind = node.kind();
    if kind.contains("comment") || kind == "ERROR" {
        return true;
    }
    if node.child_count() > 0 || node.is_named() {
        return false;
    }
    let text = node.utf8_text(src).unwrap_or("").trim();
    if text.is_empty() {
        return true;
    }
    matches!(
        text,
        "(" | ")" | "{" | "}" | "[" | "]" | "," | ";" | ":" | "." | "->" | "=>" | "'" | "\"" | "`"
    )
}

fn count_non_trivia(root: Node<'_>) -> u32 {
    let mut count = 0u32;
    let mut stack = vec![root];
    let mut cur = root.walk();
    while let Some(n) = stack.pop() {
        if n.kind().contains("comment") {
            continue;
        }
        if n.child_count() > 0 || n.is_named() {
            count = count.saturating_add(1);
        }
        cur.reset(n);
        if cur.goto_first_child() {
            loop {
                stack.push(cur.node());
                if !cur.goto_next_sibling() {
                    break;
                }
            }
        }
    }
    count
}

fn is_callee_ident(node: Node<'_>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    let pk = parent.kind();
    if matches!(pk, "call" | "call_expression") {
        return parent
            .child_by_field_name("function")
            .is_some_and(|f| f.id() == node.id());
    }
    if matches!(
        pk,
        "attribute" | "member_expression" | "field_expression" | "scoped_identifier"
    ) {
        let is_rhs = parent
            .child_by_field_name("attribute")
            .or_else(|| parent.child_by_field_name("property"))
            .or_else(|| parent.child_by_field_name("field"))
            .or_else(|| parent.child_by_field_name("name"))
            .is_some_and(|f| f.id() == node.id());
        if is_rhs {
            if let Some(gp) = parent.parent() {
                return matches!(gp.kind(), "call" | "call_expression")
                    && gp
                        .child_by_field_name("function")
                        .is_some_and(|f| f.id() == parent.id());
            }
        }
    }
    false
}

fn is_scoped_variant_rhs(node: Node<'_>) -> bool {
    let Some(parent) = node.parent() else {
        return false;
    };
    parent.kind() == "scoped_identifier"
        && parent
            .child_by_field_name("name")
            .is_some_and(|f| f.id() == node.id())
}

fn leaf_token(node: Node<'_>, src: &[u8]) -> &'static str {
    let kind = node.kind();
    if matches!(
        kind,
        "identifier" | "shorthand_property_identifier" | "shorthand_property_identifier_pattern"
    ) && !is_callee_ident(node)
        && !is_scoped_variant_rhs(node)
    {
        return "VAR";
    }
    let _ = src;
    ""
}

fn hash_leaf(node: Node<'_>, src: &[u8]) -> u64 {
    let kind = node.kind();
    let h = fnv1a_bytes(0xcbf2_9ce4_8422_2325, kind.as_bytes());
    let norm = leaf_token(node, src);
    let val = if norm.is_empty() {
        node.utf8_text(src).unwrap_or("").as_bytes()
    } else {
        norm.as_bytes()
    };
    splitmix64(fnv1a_bytes(h ^ 0xff, val))
}

fn is_branch_node(node: Node<'_>, src: &[u8]) -> bool {
    match node.kind() {
        "if_statement"
        | "if_expression"
        | "elif_clause"
        | "match_arm"
        | "switch_case"
        | "for_statement"
        | "for_expression"
        | "for_in_statement"
        | "while_statement"
        | "while_expression"
        | "loop_expression"
        | "conditional_expression"
        | "ternary_expression"
        | "except_clause"
        | "catch_clause"
        | "try_expression" => true,
        "binary_expression" | "boolean_operator" => node
            .child_by_field_name("operator")
            .and_then(|op| op.utf8_text(src).ok())
            .is_some_and(|op| matches!(op, "&&" | "||" | "and" | "or")),
        _ => false,
    }
}

fn walk_merkle(root: Node<'_>, body: Node<'_>, src: &[u8]) -> (u32, Vec<u8>, Vec<u8>, u32) {
    let body_id = body.id();
    let mut stack: Vec<(Node<'_>, Option<usize>)> = Vec::with_capacity(64);
    let mut vals: Vec<(usize, u32, u64)> = Vec::with_capacity(64);
    let mut child_buf: Vec<Node<'_>> = Vec::with_capacity(16);
    let mut cur = root.walk();
    let mut minhash = [u32::MAX; MINHASH_K];
    let mut stmt_seq: Vec<u64> = Vec::new();
    let mut ast_nodes = 0u32;
    let mut cyclomatic = 1u32;

    stack.push((root, None));
    while let Some((node, visited)) = stack.pop() {
        if let Some(expected) = visited {
            ast_nodes = ast_nodes.saturating_add(1);
            reduce_merkle_node(
                node,
                expected,
                body_id,
                &mut vals,
                &mut minhash,
                &mut stmt_seq,
            );
            continue;
        }
        if is_trivia_leaf(node, src) {
            continue;
        }
        if is_branch_node(node, src) {
            cyclomatic = cyclomatic.saturating_add(1);
        }
        if node.child_count() == 0 {
            ast_nodes = ast_nodes.saturating_add(1);
            vals.push((node.id(), 1, hash_leaf(node, src)));
            continue;
        }
        push_merkle_children(&mut stack, &mut cur, &mut child_buf, node, src);
    }

    (
        ast_nodes,
        encode_minhash(ast_nodes, &minhash),
        winnow_statements(&stmt_seq),
        cyclomatic,
    )
}

fn push_merkle_children<'a>(
    stack: &mut Vec<(Node<'a>, Option<usize>)>,
    cur: &mut tree_sitter::TreeCursor<'a>,
    child_buf: &mut Vec<Node<'a>>,
    node: Node<'a>,
    src: &[u8],
) {
    child_buf.clear();
    cur.reset(node);
    if cur.goto_first_child() {
        loop {
            let ch = cur.node();
            if !is_trivia_leaf(ch, src) {
                child_buf.push(ch);
            }
            if !cur.goto_next_sibling() {
                break;
            }
        }
    }
    let expected = child_buf.len();
    stack.push((node, Some(expected)));
    for &ch in child_buf.iter().rev() {
        stack.push((ch, None));
    }
}

fn reduce_merkle_node(
    node: Node<'_>,
    expected: usize,
    body_id: usize,
    vals: &mut Vec<(usize, u32, u64)>,
    minhash: &mut [u32; MINHASH_K],
    stmt_seq: &mut Vec<u64>,
) {
    let start = vals.len().saturating_sub(expected);
    let mut max_h = 0u32;
    let mut h = fnv1a_bytes(0xcbf2_9ce4_8422_2325, node.kind().as_bytes());
    let is_body = node.id() == body_id;
    for &(_, ch_height, ch_hash) in &vals[start..] {
        max_h = max_h.max(ch_height);
        h = splitmix64(h ^ ch_hash);
        if is_body && ch_height >= 1 {
            stmt_seq.push(ch_hash);
        }
    }
    vals.truncate(start);
    let height = max_h.saturating_add(1);
    if (2..=4).contains(&height) {
        for (slot, &seed) in minhash.iter_mut().zip(MINHASH_SEEDS.iter()) {
            let perm = splitmix64(h ^ seed) as u32;
            if perm < *slot {
                *slot = perm;
            }
        }
    }
    vals.push((node.id(), height, h));
}

fn encode_minhash(ast_nodes: u32, minhash: &[u32; MINHASH_K]) -> Vec<u8> {
    if ast_nodes < 6 {
        return Vec::new();
    }
    let mut out = Vec::with_capacity(MINHASH_K * 4);
    for &v in minhash {
        out.extend_from_slice(&v.to_le_bytes());
    }
    out
}

fn winnow_statements(stmts: &[u64]) -> Vec<u8> {
    if stmts.len() < STMT_WINDOW {
        return Vec::new();
    }
    let mut windows: Vec<u64> = Vec::with_capacity(stmts.len() - STMT_WINDOW + 1);
    for win in stmts.windows(STMT_WINDOW) {
        let mut h = 0xcbf2_9ce4_8422_2325_u64;
        for &s in win {
            h = splitmix64(h ^ s);
        }
        windows.push(h);
    }
    windows.sort_unstable();
    windows.dedup();
    windows.truncate(STMT_MAX_HASHES);
    let mut out = Vec::with_capacity(windows.len() * 8);
    for w in windows {
        out.extend_from_slice(&w.to_le_bytes());
    }
    out
}

fn body_node(node: Node<'_>) -> Option<Node<'_>> {
    node.child_by_field_name("body").or_else(|| {
        let mut cur = node.walk();
        let found = node
            .children(&mut cur)
            .find(|c| matches!(c.kind(), "block" | "statement_block" | "compound_statement"));
        found
    })
}

fn collect_param_names<'a>(node: Node<'_>, src: &'a [u8]) -> HashSet<&'a str> {
    let mut names = HashSet::new();
    let Some(params) = node.child_by_field_name("parameters") else {
        return names;
    };
    let mut stack = vec![params];
    while let Some(n) = stack.pop() {
        if matches!(
            n.kind(),
            "identifier" | "shorthand_property_identifier_pattern"
        ) {
            let parent_kind = n.parent().map(|p| p.kind()).unwrap_or("");
            if !matches!(parent_kind, "type" | "type_identifier" | "generic_type") {
                if let Ok(t) = n.utf8_text(src) {
                    if !matches!(t, "self" | "cls" | "this") {
                        names.insert(t);
                    }
                }
            }
            continue;
        }
        if matches!(n.kind(), "type_annotation" | "type") {
            continue;
        }
        let mut cur = n.walk();
        for ch in n.children(&mut cur) {
            stack.push(ch);
        }
    }
    names
}

fn is_trivial_passthrough(lang: Lang, node: Node<'_>, src: &[u8]) -> bool {
    let _ = lang;
    let Some(body) = body_node(node) else {
        return false;
    };
    let mut cur = body.walk();
    let stmts: Vec<Node<'_>> = body
        .named_children(&mut cur)
        .filter(|c| !c.kind().contains("comment"))
        .collect();
    if stmts.len() != 1 {
        return false;
    }
    let stmt = stmts[0];
    let call = match stmt.kind() {
        "return_statement" | "expression_statement" => {
            let mut c2 = stmt.walk();
            let found = stmt
                .named_children(&mut c2)
                .find(|c| matches!(c.kind(), "call" | "call_expression"));
            found
        }
        "call" | "call_expression" => Some(stmt),
        _ => None,
    };
    let Some(call_node) = call else {
        return false;
    };
    let Some(args) = call_node.child_by_field_name("arguments") else {
        return false;
    };
    let params = collect_param_names(node, src);
    let mut ac = args.walk();
    for arg in args.named_children(&mut ac) {
        if arg.kind() != "identifier" {
            return false;
        }
        let Ok(name) = arg.utf8_text(src) else {
            return false;
        };
        if !params.contains(name) {
            return false;
        }
    }
    true
}

#[cfg(test)]
mod tests;
