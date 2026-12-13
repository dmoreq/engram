//! Lightweight JSDoc typing for vanilla JavaScript.
//!
//! Plain `.js` has no annotations, so receiver typing has to come from the
//! comments the project already writes. Only three tags matter for static
//! resolution: `@param {Type} name`, `@returns {Type}` / `@return {Type}`,
//! and `@type {Type}`. Everything else (descriptions, `@see`, `@example`) is
//! ignored, and any type that is not a single dotted class name is dropped:
//! guessing through unions or generics would manufacture wrong edges.

use tree_sitter::Node;

/// Tags read from one declaration's doc comment.
#[derive(Debug, Default)]
pub(super) struct DocTags {
    /// `@param {Type} name` pairs whose type is a single simple class name.
    pub params: Vec<(String, Vec<String>)>,
    /// `@returns {Type}` / `@return {Type}` chain.
    pub returns: Option<Vec<String>>,
    /// `@type {Type}` chain (variable or class field).
    pub ty: Option<Vec<String>>,
}

impl DocTags {
    pub(super) fn is_empty(&self) -> bool {
        self.params.is_empty() && self.returns.is_none() && self.ty.is_none()
    }
}

/// Read the `/** ... */` comment attached to `node` (or to the wrapping
/// `export_statement`) and parse its typing tags. `None` when there is no
/// JSDoc or it carries no usable type.
pub(super) fn tags_before(node: Node<'_>, src: &[u8]) -> Option<DocTags> {
    let text = doc_text(node, src)?;
    let tags = parse_tags(&text);
    (!tags.is_empty()).then_some(tags)
}

/// The raw text of the attached JSDoc block, if any.
pub(super) fn doc_text<'a>(node: Node<'a>, src: &'a [u8]) -> Option<String> {
    // A declaration can be wrapped by `export` and by the lexical declaration
    // that owns the `const`/`let` token, so the comment sits before the whole
    // statement, not before the declarator.
    let mut anchor = node;
    while let Some(parent) = anchor.parent() {
        match parent.kind() {
            "export_statement" | "lexical_declaration" | "variable_declaration" => {
                anchor = parent;
            }
            _ => break,
        }
    }
    let prev = anchor.prev_sibling()?;
    if prev.kind() != "comment" {
        return None;
    }
    let raw = prev.utf8_text(src).ok()?;
    raw.trim_start().starts_with("/**").then(|| raw.to_string())
}

fn parse_tags(text: &str) -> DocTags {
    let mut tags = DocTags::default();
    for line in text.lines() {
        let line = line.trim_start_matches(|c: char| c.is_whitespace() || c == '*' || c == '/');
        if let Some(rest) = line.strip_prefix("@param") {
            if let Some((ty, name)) = split_type_and_name(rest) {
                if let Some(chain) = clean_type(&ty) {
                    tags.params.push((name, chain));
                }
            }
        } else if line.starts_with("@returns") || line.starts_with("@return") {
            let rest = line
                .trim_start_matches("@returns")
                .trim_start_matches("@return");
            if let Some(ty) = braced(rest) {
                tags.returns = clean_type(&ty);
            }
        } else if let Some(rest) = line.strip_prefix("@type") {
            if let Some(ty) = braced(rest) {
                tags.ty = clean_type(&ty);
            }
        }
    }
    tags
}

/// `{Type} name` / `{Type} [name]` / `{Type} [name=default]`.
fn split_type_and_name(rest: &str) -> Option<(String, String)> {
    let ty = braced(rest)?;
    let after = rest.trim_start().strip_prefix('{')?;
    let close = after.find('}')?;
    let name = after[close + 1..]
        .split_whitespace()
        .next()?
        .trim_matches(|c| c == '[' || c == ']')
        .split('=')
        .next()?
        .to_string();
    (!name.is_empty()).then_some((ty, name))
}

/// The `{...}` payload at the start of `rest`, if present.
fn braced(rest: &str) -> Option<String> {
    let rest = rest.trim_start();
    let inner = rest.strip_prefix('{')?;
    let close = inner.find('}')?;
    Some(inner[..close].to_string())
}

/// Reduce one JSDoc type to a dotted class chain, or `None` when it is not a
/// single simple name. `Sim | null` keeps `Sim`; `A | B`, generics, function
/// types, arrays, and primitives all drop.
pub(super) fn clean_type(raw: &str) -> Option<Vec<String>> {
    let mut ty = raw.trim();
    for prefix in ['?', '!'] {
        ty = ty.strip_prefix(prefix).unwrap_or(ty);
    }
    ty = ty.strip_suffix('=').unwrap_or(ty).trim();
    ty = ty.strip_prefix("...").unwrap_or(ty).trim();
    if ty.is_empty()
        || ty
            .chars()
            .any(|c| matches!(c, '<' | '>' | '{' | '}' | '(' | ')' | '[' | ']' | '=' | ','))
    {
        return None;
    }
    let mut parts = ty.split('|').map(str::trim).filter(|p| !p.is_empty());
    let first = parts.next()?;
    let chain = match (parts.next(), parts.next()) {
        (None, None) => first,
        (Some(second), None) if is_nullish(first) => second,
        (Some(second), None) if is_nullish(second) => first,
        _ => return None,
    };
    if is_primitive(chain)
        || !chain
            .chars()
            .all(|c| c.is_alphanumeric() || matches!(c, '_' | '$' | '.'))
    {
        return None;
    }
    Some(chain.split('.').map(str::to_string).collect())
}

fn is_nullish(ty: &str) -> bool {
    matches!(ty, "null" | "undefined" | "void")
}

fn is_primitive(ty: &str) -> bool {
    matches!(
        ty.to_ascii_lowercase().as_str(),
        "number"
            | "string"
            | "boolean"
            | "void"
            | "any"
            | "unknown"
            | "object"
            | "symbol"
            | "bigint"
            | "never"
            | "null"
            | "undefined"
            | "this"
            | "true"
            | "false"
    )
}

#[cfg(test)]
mod tests {
    use super::clean_type;

    #[test]
    fn simple_and_nullable_types_keep_the_class() {
        assert_eq!(clean_type("Sim"), Some(vec!["Sim".to_string()]));
        assert_eq!(
            clean_type("Sim | null"),
            Some(vec!["Sim".to_string()]),
            "single nullable class must survive"
        );
        assert_eq!(
            clean_type("!AudioContext"),
            Some(vec!["AudioContext".into()])
        );
        assert_eq!(
            clean_type("app.Sim"),
            Some(vec!["app".to_string(), "Sim".to_string()])
        );
    }

    #[test]
    fn unions_generics_and_primitives_drop() {
        assert_eq!(clean_type("A | B"), None);
        assert_eq!(clean_type("Record<string, A>"), None);
        assert_eq!(clean_type("number"), None);
        assert_eq!(clean_type("(x: number) => void"), None);
        assert_eq!(clean_type("Sim[]"), None);
    }
}
