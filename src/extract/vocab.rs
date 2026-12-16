//! Shared vocabularies for extraction and resolution: the schema-kind enums
//! (`builtins.rs` owns the name tables and the dropped-callee gate).

mod builtins;

pub(crate) use builtins::{is_builtin, is_stdlib_module};

/// Generate the shared lexical-vocabulary impl for one enum: the `VARIANTS`
/// table plus a `parse` that derives accepted spellings from `as_str` (defined
/// beside each enum), so a new variant cannot drift between the write and read
/// boundaries. One body replaces the per-enum copies; `as_str` stays per enum
/// because the spellings differ per vocabulary.
macro_rules! lexical_parse {
    ($name:ident { $($variant:ident),+ $(,)? }) => {
        impl $name {
            /// Every variant, in declaration order.
            const VARIANTS: &'static [$name] = &[$($name::$variant),+];

            /// Read boundary: `None` for foreign spellings, so carried rows
            /// with unknown spellings stay dropped.
            pub(crate) fn parse(kind: &str) -> Option<Self> {
                Self::VARIANTS
                    .iter()
                    .find(|variant| variant.as_str() == kind)
                    .copied()
            }
        }
    };
}

/// Symbol vocabulary stored in `symbols.kind` (schema contract). DB rows spell
/// kinds through `as_str()` at the bind boundary and parse back through
/// `parse` at the read boundary; in-memory comparisons use the variants so a
/// misspelled kind is a compile error instead of a silent wrong filter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum SymbolKind {
    #[default]
    Module,
    Class,
    Function,
    Method,
    Trait,
    Interface,
    /// HTML/SVG element anchors: `#id` and `.class` declarations in markup.
    Element,
    /// CSS selector anchors: `#id` and `.class` rules.
    Selector,
    /// CSS custom properties (`--token`) and `@keyframes` names.
    StyleVar,
}

impl SymbolKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Module => "module",
            Self::Class => "class",
            Self::Function => "function",
            Self::Method => "method",
            Self::Trait => "trait",
            Self::Interface => "interface",
            Self::Element => "element",
            Self::Selector => "selector",
            Self::StyleVar => "style_var",
        }
    }
}

lexical_parse!(SymbolKind {
    Module,
    Class,
    Function,
    Method,
    Trait,
    Interface,
    Element,
    Selector,
    StyleVar,
});

/// One cross-language reference recorded by the web extractors: a JS DOM/CSS
/// lookup, an HTML id/class declaration, or a CSS custom-property/keyframes
/// use. `src_qualname` names the owning symbol; resolution maps `target` onto
/// the matching Element/Selector/StyleVar symbol in the merged tables.
#[derive(Debug, Clone)]
pub struct WebRef {
    pub line: usize,
    pub src_qualname: String,
    /// Which grammar recorded the reference. Inline `<script>`/`<style>`
    /// blocks are merged into the host HTML file, so the destination table
    /// cannot be derived from the file language.
    pub origin: WebOrigin,
    pub kind: WebRefKind,
    pub target: String,
    /// Optional module the target must live in (SVG `<use href="x.svg#id">`
    /// names an element inside the referenced sprite, not any same-named one).
    pub scope: Option<String>,
}

impl WebRef {
    pub fn new(
        line: usize,
        src_qualname: String,
        origin: WebOrigin,
        kind: WebRefKind,
        target: String,
    ) -> Self {
        Self {
            line,
            src_qualname,
            origin,
            kind,
            target,
            scope: None,
        }
    }

    /// Restrict resolution to symbols declared in `module`.
    pub fn in_module(mut self, module: String) -> Self {
        self.scope = Some(module);
        self
    }
}

/// Recording grammar of a [`WebRef`], which selects the resolution direction:
/// scripts look up markup then styles, markup looks up styles then markup, and
/// styles look up only their own custom properties/keyframes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebOrigin {
    Script,
    Markup,
    Style,
}

/// Direction family of a [`WebRef`]. The four spellings cover every web
/// wiring the extractors emit; resolution picks the destination table by
/// (source language, kind).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum WebRefKind {
    /// `#id`: JS `getElementById`/selectors, HTML `id`, SVG `<use>#id`.
    DomId,
    /// `.class`: JS `classList`/selectors, HTML `class`.
    DomClass,
    /// `--token`: CSS `var()` use, JS `getPropertyValue`/`setProperty`.
    CssVar,
    /// `@keyframes` name used by `animation`/`animation-name`.
    CssKeyframe,
}

/// Edge vocabulary stored in `edges.kind`. No surface reads or emits
/// `contains` rows (`db::edge_kinds_sql` omits it, matching the dead-code
/// and gap-heal semantics).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum EdgeKind {
    Calls,
    Imports,
    Inherits,
    TypeRef,
}

impl EdgeKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Calls => "calls",
            Self::Imports => "imports",
            Self::Inherits => "inherits",
            Self::TypeRef => "type_ref",
        }
    }
}

lexical_parse!(EdgeKind {
    Calls,
    Imports,
    Inherits,
    TypeRef,
});

/// Edge confidence vocabulary stored in `edges.confidence` (schema contract).
/// DB rows spell confidences through `as_str()` at the bind boundary; SQL
/// filters render the spelling from the variant, and in-memory comparisons
/// use the variants so a misspelled confidence is a compile error instead of
/// a silent wrong filter.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Confidence {
    Extracted,
    Ambiguous,
}

impl Confidence {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Extracted => "EXTRACTED",
            Self::Ambiguous => "AMBIGUOUS",
        }
    }
}

lexical_parse!(Confidence {
    Extracted,
    Ambiguous,
});

/// Unresolved-site vocabulary stored in `unresolved_calls.kind` (schema
/// contract). Same boundary discipline as `SymbolKind`/`EdgeKind`: rows spell
/// kinds through `as_str()` at the bind boundary and in-memory comparisons
/// use the variants.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeSiteKind {
    Call,
    Import,
    Inherit,
}

impl EdgeSiteKind {
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Call => "call",
            Self::Import => "import",
            Self::Inherit => "inherit",
        }
    }
}

/// Symbols loaded from the previous index's fast-path files.
#[derive(Debug, Clone, Default)]
pub struct CarriedSymbol {
    pub row_id: i64,
    pub kind: SymbolKind,
    pub name: String,
    pub qualname: String,
    pub module: String,
    pub return_type: String,
    pub ast_minhash: Vec<u8>,
    pub stmt_hashes: Vec<u8>,
    pub ast_nodes: u32,
    pub ast_flags: u32,
}

/// Inheritance pairs read from the previous index (subclass qualname, base qualname).
pub type CarriedInherits = Vec<(String, String)>;

/// Previous-index state joined into resolution (fast path).
#[derive(Debug, Clone, Default)]
pub struct CarriedIndex {
    pub symbols: Vec<CarriedSymbol>,
    pub inherits: CarriedInherits,
    pub class_fields: Vec<(String, String, String)>,
    pub reexports: Vec<(String, String, i64)>,
    pub module_stars: Vec<(String, String)>,
}

#[derive(Debug, Clone)]
pub struct ResolvedModuleExport {
    pub file_idx: usize,
    pub module_qualname: String,
    pub exported_name: String,
    pub target_sym_idx: usize,
}

#[derive(Debug, Clone)]
pub struct ResolvedModuleStar {
    pub file_idx: usize,
    pub module_qualname: String,
    pub star_module: String,
}
