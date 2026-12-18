#!/usr/bin/env python3
"""Deterministic N=120 Clone & Hard-Decoy Matrix + N=9 YAGNI Positive Controls.

Breakdown per language (python, rust, typescript):
  Positives (24/lang = 72 total):
    - 4 type1: exact copy with renamed function
    - 6 type2: full AST alpha-renamed function + variables (0 shared name tokens)
    - 6 type3_zero_callee: control-flow/guard-mutated helper with 0 internal callees
    - 4 subfunction: 10-line copy-paste block embedded inside a 60-line function
    - 4 type4: algorithmic rewrite (loop vs comprehension/iterator, iterative vs recursive)
  Hard Decoys (16/lang = 48 total):
    - 6 decoy_mutant: single-site behavioral mutant (< vs <=, GET vs DELETE, -1 vs 1, && vs ||)
    - 4 decoy_sibling: semantic-neighbor sibling (serialize vs deserialize, mutable_seq vs mapping)
    - 3 decoy_orchestrator: cleanly refactored shared-callee orchestrator
    - 3 decoy_facade: legitimate typed/visibility facade (negative)
  Separate YAGNI Positive Controls (3/lang = 9 total, slice="yagni_diff"):
    - 1 yagni_wrapper: trivial 1-caller pass-through wrapper
    - 1 yagni_orphan: 0-caller dead helper
    - 1 yagni_single_impl: single-implementation trait/interface/ABC
"""

from __future__ import annotations

from dataclasses import dataclass
from typing import Any


@dataclass(frozen=True)
class Suite1Case:
    case_id: str
    language: str
    repo: str
    slice: str  # "clone_detection" or "yagni_diff"
    category: str
    expected: bool
    canonical_symbol: str
    injected_rel_path: str
    injected_symbol: str
    content: str

    def to_dict(self) -> dict[str, Any]:
        return {
            "case_id": self.case_id,
            "language": self.language,
            "repo": self.repo,
            "slice": self.slice,
            "category": self.category,
            "expected": self.expected,
            "canonical_symbol": self.canonical_symbol,
            "injected_rel_path": self.injected_rel_path,
            "injected_symbol": self.injected_symbol,
        }


def _pad_py_lines(prefix_lines: list[str], body_lines: list[str], suffix_lines: list[str], idx: int) -> str:
    """Build a ~60-line Python function containing a 10-line embedded block."""
    out = [
        f"def _eval_subfn_py_{idx}(items: list[dict], threshold: int) -> dict:",
        "    summary = {'accepted': 0, 'rejected': 0, 'items': []}",
        "    for idx_pos, entry in enumerate(items):",
        "        key_name = str(entry.get('name', f'item_{idx_pos}'))",
        "        raw_score = int(entry.get('score', 0))",
        "        if raw_score < 0:",
        "            summary['rejected'] += 1",
        "            continue",
        "        normalized = raw_score * 2 if entry.get('boost') else raw_score",
        "        if normalized < threshold:",
        "            summary['rejected'] += 1",
        "            continue",
    ]
    out.extend("        " + ln for ln in prefix_lines)
    out.extend("        " + ln for ln in body_lines)
    out.extend("        " + ln for ln in suffix_lines)
    while len(out) < 58:
        n = len(out)
        out.append(f"        step_{n} = normalized + {n}")
    out.append("    return summary")
    return "\n".join(out) + "\n"


def _pad_rs_lines(body_lines: list[str], idx: int) -> str:
    """Build a ~60-line Rust function containing a 10-line embedded block."""
    out = [
        f"pub fn eval_subfn_rs_{idx}(entries: &[(&str, i64)], limit: i64) -> Vec<String> {{",
        "    let mut out = Vec::new();",
        "    let mut rejected = 0usize;",
        "    let mut total_score = 0i64;",
        "    for (label, raw) in entries {",
        "        if *raw < 0 {",
        "            rejected += 1;",
        "            continue;",
        "        }",
        "        let scaled = if *raw > limit { *raw - limit } else { *raw };",
        "        total_score += scaled;",
        "        if total_score > limit * 10 {",
        "            break;",
        "        }",
    ]
    out.extend("        " + ln for ln in body_lines)
    while len(out) < 56:
        n = len(out)
        out.append(f"        let _pad_{n} = scaled + {n};")
    out.extend([
        "        out.push(format!(\"{}:{}:{}\", label, scaled, rejected));",
        "    }",
        "    out",
        "}",
    ])
    return "\n".join(out) + "\n"


def _pad_ts_lines(body_lines: list[str], idx: int) -> str:
    """Build a ~60-line TypeScript function containing a 10-line embedded block."""
    out = [
        f"export function evalSubfnTs{idx}(entries: Array<{{ name: string; score: number }}>, limit: number): string[] {{",
        "  const out: string[] = [];",
        "  let rejected = 0;",
        "  let totalScore = 0;",
        "  for (const entry of entries) {",
        "    if (entry.score < 0) {",
        "      rejected += 1;",
        "      continue;",
        "    }",
        "    const scaled = entry.score > limit ? entry.score - limit : entry.score;",
        "    totalScore += scaled;",
        "    if (totalScore > limit * 10) {",
        "      break;",
        "    }",
    ]
    out.extend("    " + ln for ln in body_lines)
    while len(out) < 56:
        n = len(out)
        out.append(f"    const pad_{n} = scaled + {n};")
    out.extend([
        "    out.push(`${entry.name}:${scaled}:${rejected}`);",
        "  }",
        "  return out;",
        "}",
    ])
    return "\n".join(out) + "\n"


def _build_python_cases() -> list[Suite1Case]:
    cases: list[Suite1Case] = []
    repo = "cattrs"
    lang = "python"

    # 4 Type-1 exact copies
    type1_specs = [
        (
            "src.cattrs.cols.is_any_set",
            "from cattrs._compat import is_frozenset, is_set\n\ndef _dup_any_set(type) -> bool:\n    return is_set(type) or is_frozenset(type)\n",
            "_dup_any_set",
        ),
        (
            "src.cattrs.cols.is_abstract_set",
            "from collections.abc import Set as AbcSet\n\ndef _dup_abstract_set(type) -> bool:\n    return type is AbcSet or (getattr(type, '__origin__', None) is AbcSet)\n",
            "_dup_abstract_set",
        ),
        (
            "src.cattrs.cols.is_namedtuple",
            "from typing import Any, NamedTuple\nfrom cattrs._compat import is_subclass\n\ndef _dup_namedtuple(type: Any) -> bool:\n    if is_subclass(type, tuple):\n        for cl in type.mro():\n            orig_bases = cl.__dict__.get('__orig_bases__', ())\n            if NamedTuple in orig_bases:\n                return True\n    return False\n",
            "_dup_namedtuple",
        ),
        (
            "src.cattrs.disambiguators.is_supported_union",
            "from typing import Any, get_origin\nfrom cattrs._compat import NoneType, has, is_union_type\n\ndef _dup_supported_union(typ: Any) -> bool:\n    return is_union_type(typ) and all(\n        e is NoneType or has(get_origin(e) or e) for e in typ.__args__\n    )\n",
            "_dup_supported_union",
        ),
    ]
    for i, (canon, code, sym) in enumerate(type1_specs, 1):
        cases.append(Suite1Case(f"py_t1_{i}", lang, repo, "clone_detection", "type1", True, canon, f"src/cattrs/_eval_t1_{i}.py", sym, code))

    # 6 Type-2 full AST alpha-renamed (0 shared name tokens with canonical)
    type2_specs = [
        (
            "src.cattrs.cols.is_any_set",
            "from cattrs._compat import is_frozenset as _fz, is_set as _ms\n\ndef check_collection_kind(candidate_cls) -> bool:\n    return _ms(candidate_cls) or _fz(candidate_cls)\n",
            "check_collection_kind",
        ),
        (
            "src.cattrs.cols.is_abstract_set",
            "from collections.abc import Set as _BaseCollection\n\ndef matches_base_collection(target_obj) -> bool:\n    return target_obj is _BaseCollection or (getattr(target_obj, '__origin__', None) is _BaseCollection)\n",
            "matches_base_collection",
        ),
        (
            "src.cattrs.cols.is_namedtuple",
            "from typing import Any as _AnyT, NamedTuple as _NT\nfrom cattrs._compat import is_subclass as _sub\n\ndef detects_record_tuple(probe: _AnyT) -> bool:\n    if _sub(probe, tuple):\n        for ancestor in probe.mro():\n            bases_meta = ancestor.__dict__.get('__orig_bases__', ())\n            if _NT in bases_meta:\n                return True\n    return False\n",
            "detects_record_tuple",
        ),
        (
            "src.cattrs.disambiguators.is_supported_union",
            "from typing import Any as _AnyT, get_origin as _origin\nfrom cattrs._compat import NoneType as _NType, has as _has_attrs, is_union_type as _is_u\n\ndef valid_sum_annotation(annotation: _AnyT) -> bool:\n    return _is_u(annotation) and all(\n        member is _NType or _has_attrs(_origin(member) or member) for member in annotation.__args__\n    )\n",
            "valid_sum_annotation",
        ),
        (
            "src.cattrs.cols._is_passthrough",
            "from cattrs._compat import identity as _id_fn\n\ndef all_fields_trivial(record_cls, conv_inst) -> bool:\n    return all(\n        conv_inst.get_unstructure_hook(field_t) == _id_fn\n        for field_t in record_cls.__annotations__.values()\n    )\n",
            "all_fields_trivial",
        ),
        (
            "src.cattrs.cols.is_defaultdict",
            "from collections import defaultdict as _dd\nfrom typing import Any as _AnyT\nfrom cattrs._compat import get_origin as _org, is_subclass as _sub\n\ndef detects_default_mapping(spec: _AnyT) -> bool:\n    return spec is _dd or _sub(_org(spec), _dd)\n",
            "detects_default_mapping",
        ),
    ]
    for i, (canon, code, sym) in enumerate(type2_specs, 1):
        cases.append(Suite1Case(f"py_t2_{i}", lang, repo, "clone_detection", "type2", True, canon, f"src/cattrs/_eval_t2_{i}.py", sym, code))

    # 6 Type-3 control-flow/guard-mutated helpers with 0 internal project callees
    type3_specs = [
        (
            "src.cattrs.cols.is_abstract_set",
            "from collections.abc import Set as _AbcSet\n\ndef _guard_abstract_set(t) -> bool:\n    if t is None:\n        return False\n    if t is _AbcSet:\n        return True\n    return getattr(t, '__origin__', None) is _AbcSet\n",
            "_guard_abstract_set",
        ),
        (
            "src.cattrs.cols.is_namedtuple",
            "from typing import Any, NamedTuple\n\ndef _guard_namedtuple(cls_obj: Any) -> bool:\n    if not isinstance(cls_obj, type) or not issubclass(cls_obj, tuple):\n        return False\n    for base in cls_obj.mro():\n        if NamedTuple in base.__dict__.get('__orig_bases__', ()):\n            return True\n    return False\n",
            "_guard_namedtuple",
        ),
        (
            "src.cattrs._compat.identity",
            "def _guard_identity(val):\n    if val is None:\n        return None\n    return val\n",
            "_guard_identity",
        ),
        (
            "src.cattrs.cols.is_any_set",
            "def _guard_any_set(obj) -> bool:\n    if obj is None:\n        return False\n    origin = getattr(obj, '__origin__', obj)\n    return origin in (set, frozenset)\n",
            "_guard_any_set",
        ),
        (
            "src.cattrs.cols.is_defaultdict",
            "from collections import defaultdict\n\ndef _guard_defaultdict(typ) -> bool:\n    if typ is defaultdict:\n        return True\n    origin = getattr(typ, '__origin__', None)\n    return isinstance(origin, type) and issubclass(origin, defaultdict)\n",
            "_guard_defaultdict",
        ),
        (
            "src.cattrs.disambiguators.is_supported_union",
            "from typing import get_origin\n\ndef _guard_union(tp) -> bool:\n    args = getattr(tp, '__args__', None)\n    if not args:\n        return False\n    return all(a is type(None) or hasattr(get_origin(a) or a, '__attrs_attrs__') for a in args)\n",
            "_guard_union",
        ),
    ]
    for i, (canon, code, sym) in enumerate(type3_specs, 1):
        cases.append(Suite1Case(f"py_t3_{i}", lang, repo, "clone_detection", "type3_zero_callee", True, canon, f"src/cattrs/_eval_t3_{i}.py", sym, code))

    # 4 Sub-function 10-line copy-paste blocks inside 60-line functions
    subfn_blocks = [
        (
            "src.cattrs.cols.is_namedtuple",
            [
                "matched_nt = False",
                "if isinstance(entry.get('type'), type) and issubclass(entry['type'], tuple):",
                "    for base_cls in entry['type'].mro():",
                "        orig_bases = base_cls.__dict__.get('__orig_bases__', ())",
                "        if NamedTuple in orig_bases:",
                "            matched_nt = True",
                "            break",
                "if matched_nt:",
                "    summary['accepted'] += 1",
                "    summary['items'].append(key_name)",
            ],
            "from typing import NamedTuple\n\n",
        ),
        (
            "src.cattrs.disambiguators.is_supported_union",
            [
                "typ = entry.get('type')",
                "ok_union = False",
                "if is_union_type(typ):",
                "    ok_union = all(e is NoneType or has(get_origin(e) or e) for e in typ.__args__)",
                "if ok_union:",
                "    summary['accepted'] += 1",
                "    summary['items'].append(key_name)",
                "else:",
                "    summary['rejected'] += 1",
                "    continue",
            ],
            "from typing import get_origin\nfrom cattrs._compat import NoneType, has, is_union_type\n\n",
        ),
        (
            "src.cattrs.cols.is_any_set",
            [
                "typ = entry.get('type')",
                "is_set_like = is_set(typ) or is_frozenset(typ)",
                "if is_set_like:",
                "    summary['accepted'] += 1",
                "    summary['items'].append(key_name)",
                "else:",
                "    summary['rejected'] += 1",
                "    if normalized > 10:",
                "        summary['items'].append('skip')",
                "    continue",
            ],
            "from cattrs._compat import is_frozenset, is_set\n\n",
        ),
        (
            "src.cattrs.cols.is_abstract_set",
            [
                "typ = entry.get('type')",
                "is_abc = typ is AbcSet or (getattr(typ, '__origin__', None) is AbcSet)",
                "if is_abc:",
                "    summary['accepted'] += 1",
                "    summary['items'].append(key_name)",
                "else:",
                "    summary['rejected'] += 1",
                "    if normalized > 5:",
                "        summary['items'].append('other')",
                "    continue",
            ],
            "from collections.abc import Set as AbcSet\n\n",
        ),
    ]
    for i, (canon, block, header) in enumerate(subfn_blocks, 1):
        code = header + _pad_py_lines(["# subfn block"], block, ["summary['accepted'] += 0"], i)
        cases.append(Suite1Case(f"py_sub_{i}", lang, repo, "clone_detection", "subfunction", True, canon, f"src/cattrs/_eval_sub_{i}.py", f"_eval_subfn_py_{i}", code))

    # 4 Type-4 algorithmic rewrites
    type4_specs = [
        (
            "src.cattrs.cols._is_passthrough",
            "from cattrs._compat import identity\n\ndef _iter_passthrough(cls_t, conv) -> bool:\n    for field_type in cls_t.__annotations__.values():\n        if conv.get_unstructure_hook(field_type) != identity:\n            return False\n    return True\n",
            "_iter_passthrough",
        ),
        (
            "src.cattrs.disambiguators.is_supported_union",
            "from typing import Any, get_origin\nfrom cattrs._compat import NoneType, has, is_union_type\n\ndef _loop_supported_union(typ: Any) -> bool:\n    if not is_union_type(typ):\n        return False\n    for elem in typ.__args__:\n        if elem is not NoneType and not has(get_origin(elem) or elem):\n            return False\n    return True\n",
            "_loop_supported_union",
        ),
        (
            "src.cattrs.cols.is_namedtuple",
            "from typing import Any, NamedTuple\nfrom cattrs._compat import is_subclass\n\ndef _any_namedtuple(tp: Any) -> bool:\n    return is_subclass(tp, tuple) and any(\n        NamedTuple in base.__dict__.get('__orig_bases__', ()) for base in tp.mro()\n    )\n",
            "_any_namedtuple",
        ),
        (
            "src.cattrs.cols.is_any_set",
            "from cattrs._compat import is_frozenset, is_set\n\ndef _table_any_set(tp) -> bool:\n    return any(pred(tp) for pred in (is_set, is_frozenset))\n",
            "_table_any_set",
        ),
    ]
    for i, (canon, code, sym) in enumerate(type4_specs, 1):
        cases.append(Suite1Case(f"py_t4_{i}", lang, repo, "clone_detection", "type4", True, canon, f"src/cattrs/_eval_t4_{i}.py", sym, code))

    # 6 Hard Decoy: single-site behavioral mutants (expected=False)
    mutants = [
        ("src.cattrs.cols.is_any_set", "from cattrs._compat import is_frozenset, is_set\n\ndef _only_mutable_set(type) -> bool:\n    return is_set(type) and not is_frozenset(type)\n", "_only_mutable_set"),
        ("src.cattrs.cols.is_abstract_set", "from collections.abc import Set as AbcSet\n\ndef _not_abstract_set(type) -> bool:\n    return type is not AbcSet and (getattr(type, '__origin__', None) is not AbcSet)\n", "_not_abstract_set"),
        ("src.cattrs.cols.is_namedtuple", "from typing import Any, NamedTuple\nfrom cattrs._compat import is_subclass\n\ndef _not_namedtuple(type: Any) -> bool:\n    if is_subclass(type, tuple):\n        for cl in type.mro():\n            if NamedTuple not in cl.__dict__.get('__orig_bases__', ()):\n                return True\n    return False\n", "_not_namedtuple"),
        ("src.cattrs.disambiguators.is_supported_union", "from typing import Any, get_origin\nfrom cattrs._compat import NoneType, has, is_union_type\n\ndef _any_supported_union(typ: Any) -> bool:\n    return is_union_type(typ) and any(\n        e is NoneType or has(get_origin(e) or e) for e in typ.__args__\n    )\n", "_any_supported_union"),
        ("src.cattrs.cols._is_passthrough", "from cattrs._compat import identity\n\ndef _has_non_passthrough(type, converter) -> bool:\n    return any(\n        converter.get_unstructure_hook(t) != identity\n        for t in type.__annotations__.values()\n    )\n", "_has_non_passthrough"),
        ("src.cattrs.cols.is_defaultdict", "from collections import defaultdict\nfrom typing import Any\nfrom cattrs._compat import get_origin, is_subclass\n\ndef _is_plain_dict(type: Any) -> bool:\n    return type is dict and not is_subclass(get_origin(type), defaultdict)\n", "_is_plain_dict"),
    ]
    for i, (canon, code, sym) in enumerate(mutants, 1):
        cases.append(Suite1Case(f"py_dec_mut_{i}", lang, repo, "clone_detection", "decoy_mutant", False, canon, f"src/cattrs/_eval_mut_{i}.py", sym, code))

    # 4 Hard Decoy: semantic-neighbor siblings (expected=False)
    siblings = [
        ("src.cattrs.cols.is_any_set", "from collections.abc import MutableMapping\n\ndef is_mutable_mapping(tp) -> bool:\n    return tp is MutableMapping or getattr(tp, '__origin__', None) is MutableMapping\n", "is_mutable_mapping"),
        ("src.cattrs.cols.is_namedtuple", "from dataclasses import is_dataclass\n\ndef is_typed_dataclass(tp) -> bool:\n    return isinstance(tp, type) and is_dataclass(tp)\n", "is_typed_dataclass"),
        ("src.cattrs.cols._is_passthrough", "def has_required_fields(cls) -> bool:\n    return len(getattr(cls, '__annotations__', {})) > 0\n", "has_required_fields"),
        ("src.cattrs.disambiguators.is_supported_union", "from typing import Any, get_origin\n\ndef is_optional_generic(tp: Any) -> bool:\n    return get_origin(tp) is not None and type(None) in getattr(tp, '__args__', ())\n", "is_optional_generic"),
    ]
    for i, (canon, code, sym) in enumerate(siblings, 1):
        cases.append(Suite1Case(f"py_dec_sib_{i}", lang, repo, "clone_detection", "decoy_sibling", False, canon, f"src/cattrs/_eval_sib_{i}.py", sym, code))

    # 3 Hard Decoy: cleanly refactored shared-callee orchestrators (expected=False)
    orchestrators = [
        ("src.cattrs.cols.namedtuple_structure_factory", "from cattrs.cols import _namedtuple_to_attrs\n\ndef inspect_namedtuple_fields(cl) -> list[str]:\n    attrs = _namedtuple_to_attrs(cl)\n    return [a.name for a in attrs]\n", "inspect_namedtuple_fields"),
        ("src.cattrs.cols.list_structure_factory", "from cattrs._compat import adapted_fields, has\n\ndef summarize_attrs_shape(cl) -> int:\n    if not has(cl):\n        return 0\n    return len(adapted_fields(cl))\n", "summarize_attrs_shape"),
        ("src.cattrs.disambiguators.create_default_dis_func", "from cattrs._compat import adapted_fields, is_literal\n\ndef count_literal_fields(cl) -> int:\n    return sum(1 for a in adapted_fields(cl) if is_literal(a.type))\n", "count_literal_fields"),
    ]
    for i, (canon, code, sym) in enumerate(orchestrators, 1):
        cases.append(Suite1Case(f"py_dec_orch_{i}", lang, repo, "clone_detection", "decoy_orchestrator", False, canon, f"src/cattrs/_eval_orch_{i}.py", sym, code))

    # 3 Hard Decoy: legitimate typed/visibility facades (expected=False)
    facades = [
        ("src.cattrs.cols.is_any_set", "from typing import TypeGuard\nfrom cattrs.cols import is_any_set\n\ndef check_set_type(tp: object) -> TypeGuard[set | frozenset]:\n    return is_any_set(tp)\n", "check_set_type"),
        ("src.cattrs.disambiguators.is_supported_union", "from typing import Any\nfrom cattrs.disambiguators import is_supported_union\n\n__all__ = ['validate_union_target']\n\ndef validate_union_target(tp: Any) -> bool:\n    return is_supported_union(tp)\n", "validate_union_target"),
        ("src.cattrs.cols.is_namedtuple", "from typing import Any\nfrom cattrs.cols import is_namedtuple\n\nclass TupleInspector:\n    def accepts(self, tp: Any) -> bool:\n        return is_namedtuple(tp)\n", "TupleInspector.accepts"),
    ]
    for i, (canon, code, sym) in enumerate(facades, 1):
        cases.append(Suite1Case(f"py_dec_fac_{i}", lang, repo, "clone_detection", "decoy_facade", False, canon, f"src/cattrs/_eval_fac_{i}.py", sym, code))

    # 3 YAGNI positive controls (slice="yagni_diff", expected=True)
    yagni = [
        ("yagni_wrapper", "src.cattrs.cols.is_any_set", "from cattrs.cols import is_any_set\n\ndef _wrap_any_set(x):\n    return is_any_set(x)\n\ndef _single_caller(x):\n    return _wrap_any_set(x)\n", "_wrap_any_set"),
        ("yagni_orphan", "src.cattrs.cols.is_namedtuple", "def _unused_helper_py(items: list[str]) -> list[str]:\n    return [i.strip() for i in items if i]\n", "_unused_helper_py"),
        ("yagni_single_impl", "src.cattrs.cols.is_abstract_set", "from abc import ABC, abstractmethod\n\nclass _SingleSpec(ABC):\n    @abstractmethod\n    def run(self, x: int) -> int: ...\n\nclass _OnlyImpl(_SingleSpec):\n    def run(self, x: int) -> int:\n        return x + 1\n", "_SingleSpec"),
    ]
    for i, (cat, canon, code, sym) in enumerate(yagni, 1):
        cases.append(Suite1Case(f"py_yagni_{i}", lang, repo, "yagni_diff", cat, True, canon, f"src/cattrs/_eval_yagni_{i}.py", sym, code))

    return cases


def _build_rust_cases() -> list[Suite1Case]:
    cases: list[Suite1Case] = []
    repo = "engram-snap"
    lang = "rust"

    # 4 Type-1 exact copies
    type1_specs = [
        (
            "src.hash.fnv1a64",
            "pub const FNV_OFFSET: u64 = 0xcbf29ce484222325;\npub const FNV_PRIME: u64 = 0x100000001b3;\n\npub fn dup_fnv1a64(bytes: &[u8]) -> u64 {\n    let mut hash = FNV_OFFSET;\n    let (chunks, remainder) = bytes.as_chunks::<8>();\n    for chunk in chunks {\n        macro_rules! step {\n            ($i:expr) => {{\n                hash ^= u64::from(chunk[$i]);\n                hash = hash.wrapping_mul(FNV_PRIME);\n            }};\n        }\n        step!(0); step!(1); step!(2); step!(3); step!(4); step!(5); step!(6); step!(7);\n    }\n    for &b in remainder {\n        hash ^= u64::from(b);\n        hash = hash.wrapping_mul(FNV_PRIME);\n    }\n    hash\n}\n",
            "dup_fnv1a64",
        ),
        (
            "src.query.staleness.hash_file_matches",
            "use std::path::Path;\nuse crate::hash::fnv1a64;\n\npub fn dup_hash_file_matches(abs: &Path, stored_hash: i64) -> Option<bool> {\n    let bytes = std::fs::read(abs).ok()?;\n    Some(fnv1a64(&bytes) as i64 == stored_hash)\n}\n",
            "dup_hash_file_matches",
        ),
        (
            "src.time.unix_now_secs",
            "use std::time::{SystemTime, UNIX_EPOCH};\n\npub fn dup_unix_now_secs() -> i64 {\n    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs() as i64).unwrap_or(0)\n}\n",
            "dup_unix_now_secs",
        ),
        (
            "src.query.scope.scope_pattern",
            "pub fn dup_scope_pattern(path: &str) -> String {\n    if path.ends_with('/') {\n        format!(\"{path}*\")\n    } else {\n        format!(\"{path}/*\")\n    }\n}\n",
            "dup_scope_pattern",
        ),
    ]
    for i, (canon, code, sym) in enumerate(type1_specs, 1):
        cases.append(Suite1Case(f"rs_t1_{i}", lang, repo, "clone_detection", "type1", True, canon, f"src/eval_t1_{i}.rs", sym, code))

    # 6 Type-2 full AST alpha-renamed (0 shared name tokens)
    type2_specs = [
        (
            "src.hash.fnv1a64",
            "const INIT_SEED: u64 = 0xcbf29ce484222325;\nconst MIX_MULT: u64 = 0x100000001b3;\n\npub fn compute_digest_u64(payload: &[u8]) -> u64 {\n    let mut acc = INIT_SEED;\n    let (blocks, tail) = payload.as_chunks::<8>();\n    for blk in blocks {\n        macro_rules! lane {\n            ($k:expr) => {{\n                acc ^= u64::from(blk[$k]);\n                acc = acc.wrapping_mul(MIX_MULT);\n            }};\n        }\n        lane!(0); lane!(1); lane!(2); lane!(3); lane!(4); lane!(5); lane!(6); lane!(7);\n    }\n    for &octet in tail {\n        acc ^= u64::from(octet);\n        acc = acc.wrapping_mul(MIX_MULT);\n    }\n    acc\n}\n",
            "compute_digest_u64",
        ),
        (
            "src.query.staleness.hash_file_matches",
            "use std::path::Path as _FsPath;\nuse crate::hash::fnv1a64 as _digest;\n\npub fn verify_disk_digest(target: &_FsPath, expected: i64) -> Option<bool> {\n    let raw = std::fs::read(target).ok()?;\n    Some(_digest(&raw) as i64 == expected)\n}\n",
            "verify_disk_digest",
        ),
        (
            "src.time.unix_now_secs",
            "use std::time::{SystemTime as _Clock, UNIX_EPOCH as _ORIGIN};\n\npub fn current_epoch_seconds() -> i64 {\n    _Clock::now().duration_since(_ORIGIN).map(|span| span.as_secs() as i64).unwrap_or(0)\n}\n",
            "current_epoch_seconds",
        ),
        (
            "src.query.scope.scope_pattern",
            "pub fn build_glob_prefix(prefix: &str) -> String {\n    if prefix.ends_with('/') {\n        format!(\"{prefix}*\")\n    } else {\n        format!(\"{prefix}/*\")\n    }\n}\n",
            "build_glob_prefix",
        ),
        (
            "src.query.staleness.file_changed",
            "pub fn detect_stale_entry(disk_len: u64, db_len: u64, disk_ts: i64, db_ts: i64) -> bool {\n    disk_len != db_len || disk_ts != db_ts\n}\n",
            "detect_stale_entry",
        ),
        (
            "src.hash.fnv1a64",
            "pub fn checksum_slice(data: &[u8]) -> u64 {\n    let mut state: u64 = 0xcbf29ce484222325;\n    for &item in data {\n        state ^= u64::from(item);\n        state = state.wrapping_mul(0x100000001b3);\n    }\n    state\n}\n",
            "checksum_slice",
        ),
    ]
    for i, (canon, code, sym) in enumerate(type2_specs, 1):
        cases.append(Suite1Case(f"rs_t2_{i}", lang, repo, "clone_detection", "type2", True, canon, f"src/eval_t2_{i}.rs", sym, code))

    # 6 Type-3 control-flow/guard-mutated with 0 internal callees
    type3_specs = [
        ("src.hash.fnv1a64", "pub fn guard_fnv(buf: &[u8]) -> u64 {\n    if buf.is_empty() {\n        return 0xcbf29ce484222325;\n    }\n    let mut h = 0xcbf29ce484222325u64;\n    for &b in buf {\n        h ^= b as u64;\n        h = h.wrapping_mul(0x100000001b3);\n    }\n    h\n}\n", "guard_fnv"),
        ("src.time.unix_now_secs", "use std::time::{SystemTime, UNIX_EPOCH};\n\npub fn guard_now_secs() -> i64 {\n    match SystemTime::now().duration_since(UNIX_EPOCH) {\n        Ok(d) => d.as_secs() as i64,\n        Err(_) => 0,\n    }\n}\n", "guard_now_secs"),
        ("src.query.scope.scope_pattern", "pub fn guard_scope(p: &str) -> String {\n    if p.is_empty() {\n        return \"*\".to_string();\n    }\n    if p.ends_with('/') { format!(\"{p}*\") } else { format!(\"{p}/*\") }\n}\n", "guard_scope"),
        ("src.query.staleness.hash_file_matches", "use std::path::Path;\n\npub fn guard_file_digest(p: &Path, expected: i64) -> Option<bool> {\n    if !p.exists() {\n        return None;\n    }\n    let data = std::fs::read(p).ok()?;\n    let mut h = 0xcbf29ce484222325u64;\n    for &b in &data { h ^= b as u64; h = h.wrapping_mul(0x100000001b3); }\n    Some(h as i64 == expected)\n}\n", "guard_file_digest"),
        ("src.hash.fnv1a64", "pub fn guard_fnv_chunks(buf: &[u8]) -> u64 {\n    let mut h = 0xcbf29ce484222325u64;\n    for chunk in buf.chunks(4) {\n        for &b in chunk {\n            h ^= u64::from(b);\n            h = h.wrapping_mul(0x100000001b3);\n        }\n    }\n    h\n}\n", "guard_fnv_chunks"),
        ("src.query.scope.scope_pattern", "pub fn guard_prefix_glob(raw: &str) -> String {\n    let trimmed = raw.trim_end_matches('/');\n    if trimmed.is_empty() { \"*\".to_string() } else { format!(\"{trimmed}/*\") }\n}\n", "guard_prefix_glob"),
    ]
    for i, (canon, code, sym) in enumerate(type3_specs, 1):
        cases.append(Suite1Case(f"rs_t3_{i}", lang, repo, "clone_detection", "type3_zero_callee", True, canon, f"src/eval_t3_{i}.rs", sym, code))

    # 4 Sub-function 10-line copy-paste blocks inside 60-line functions
    subfn_blocks = [
        ("src.hash.fnv1a64", [
            "let mut h: u64 = 0xcbf29ce484222325;",
            "let (chunks, rem) = label.as_bytes().as_chunks::<8>();",
            "for c in chunks {",
            "    for &b in c {",
            "        h ^= u64::from(b);",
            "        h = h.wrapping_mul(0x100000001b3);",
            "    }",
            "}",
            "for &b in rem { h ^= u64::from(b); h = h.wrapping_mul(0x100000001b3); }",
            "total_score += (h & 0xff) as i64;",
        ]),
        ("src.time.unix_now_secs", [
            "let ts = std::time::SystemTime::now()",
            "    .duration_since(std::time::UNIX_EPOCH)",
            "    .map(|d| d.as_secs() as i64)",
            "    .unwrap_or(0);",
            "if ts <= 0 {",
            "    rejected += 1;",
            "    continue;",
            "}",
            "total_score += ts % 100;",
            "out.push(format!(\"{}:{}\", label, ts));",
        ]),
        ("src.query.scope.scope_pattern", [
            "let pat = if label.ends_with('/') {",
            "    format!(\"{label}*\")",
            "} else {",
            "    format!(\"{label}/*\")",
            "};",
            "if pat.len() > 2 {",
            "    out.push(pat);",
            "} else {",
            "    rejected += 1;",
            "}",
        ]),
        ("src.hash.fnv1a64", [
            "let mut digest = 0xcbf29ce484222325u64;",
            "for &byte in label.as_bytes() {",
            "    digest ^= u64::from(byte);",
            "    digest = digest.wrapping_mul(0x100000001b3);",
            "}",
            "if digest == 0 {",
            "    rejected += 1;",
            "} else {",
            "    total_score += (digest % 17) as i64;",
            "}",
        ]),
    ]
    for i, (canon, block) in enumerate(subfn_blocks, 1):
        code = _pad_rs_lines(block, i)
        cases.append(Suite1Case(f"rs_sub_{i}", lang, repo, "clone_detection", "subfunction", True, canon, f"src/eval_sub_{i}.rs", f"eval_subfn_rs_{i}", code))

    # 4 Type-4 algorithmic rewrites
    type4_specs = [
        ("src.hash.fnv1a64", "pub fn fold_fnv1a64(bytes: &[u8]) -> u64 {\n    bytes.iter().fold(0xcbf29ce484222325u64, |acc, &b| {\n        (acc ^ u64::from(b)).wrapping_mul(0x100000001b3)\n    })\n}\n", "fold_fnv1a64"),
        ("src.query.scope.scope_pattern", "pub fn match_scope_pattern(path: &str) -> String {\n    match path.strip_suffix('/') {\n        Some(stem) => format!(\"{stem}/*\"),\n        None => format!(\"{path}/*\"),\n    }\n}\n", "match_scope_pattern"),
        ("src.time.unix_now_secs", "use std::time::{SystemTime, UNIX_EPOCH};\n\npub fn unix_now_unwrap() -> i64 {\n    SystemTime::now().duration_since(UNIX_EPOCH).unwrap_or_default().as_secs() as i64\n}\n", "unix_now_unwrap"),
        ("src.hash.fnv1a64", "pub fn rec_fnv1a64(bytes: &[u8], acc: u64) -> u64 {\n    match bytes.split_first() {\n        None => acc,\n        Some((&b, rest)) => rec_fnv1a64(rest, (acc ^ u64::from(b)).wrapping_mul(0x100000001b3)),\n    }\n}\n", "rec_fnv1a64"),
    ]
    for i, (canon, code, sym) in enumerate(type4_specs, 1):
        cases.append(Suite1Case(f"rs_t4_{i}", lang, repo, "clone_detection", "type4", True, canon, f"src/eval_t4_{i}.rs", sym, code))

    # 6 Hard Decoy: single-site behavioral mutants (expected=False)
    mutants = [
        ("src.hash.fnv1a64", "pub fn fnv_add_mutant(bytes: &[u8]) -> u64 {\n    let mut hash = 0xcbf29ce484222325u64;\n    for &b in bytes {\n        hash = hash.wrapping_add(u64::from(b));\n        hash = hash.wrapping_mul(0x100000001b3);\n    }\n    hash\n}\n", "fnv_add_mutant"),
        ("src.query.scope.scope_pattern", "pub fn exact_file_pattern(path: &str) -> String {\n    if path.ends_with('/') { format!(\"{path}\") } else { format!(\"{path}\") }\n}\n", "exact_file_pattern"),
        ("src.time.unix_now_secs", "use std::time::{SystemTime, UNIX_EPOCH};\n\npub fn unix_now_millis() -> i64 {\n    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as i64).unwrap_or(-1)\n}\n", "unix_now_millis"),
        ("src.query.staleness.hash_file_matches", "use std::path::Path;\nuse crate::hash::fnv1a64;\n\npub fn hash_file_differs(abs: &Path, stored_hash: i64) -> Option<bool> {\n    let bytes = std::fs::read(abs).ok()?;\n    Some(fnv1a64(&bytes) as i64 != stored_hash)\n}\n", "hash_file_differs"),
        ("src.query.staleness.file_changed", "pub fn file_unchanged(a_len: u64, b_len: u64, a_ts: i64, b_ts: i64) -> bool {\n    a_len == b_len && a_ts == b_ts\n}\n", "file_unchanged"),
        ("src.hash.fnv1a64", "pub fn fnv_32_mutant(bytes: &[u8]) -> u32 {\n    let mut hash = 0x811c9dc5u32;\n    for &b in bytes {\n        hash ^= u32::from(b);\n        hash = hash.wrapping_mul(0x01000193);\n    }\n    hash\n}\n", "fnv_32_mutant"),
    ]
    for i, (canon, code, sym) in enumerate(mutants, 1):
        cases.append(Suite1Case(f"rs_dec_mut_{i}", lang, repo, "clone_detection", "decoy_mutant", False, canon, f"src/eval_mut_{i}.rs", sym, code))

    # 4 Hard Decoy: semantic-neighbor siblings (expected=False)
    siblings = [
        ("src.hash.fnv1a64", "pub fn crc_like_sum(bytes: &[u8]) -> u64 {\n    bytes.iter().enumerate().map(|(i, &b)| (i as u64 + 1) * u64::from(b)).sum()\n}\n", "crc_like_sum"),
        ("src.query.scope.scope_pattern", "pub fn parent_dir_name(path: &str) -> &str {\n    path.rsplit('/').nth(1).unwrap_or(\"\")\n}\n", "parent_dir_name"),
        ("src.time.unix_now_secs", "pub fn format_duration_ms(ms: u64) -> String {\n    if ms >= 1000 { format!(\"{:.1}s\", ms as f64 / 1000.0) } else { format!(\"{ms}ms\") }\n}\n", "format_duration_ms"),
        ("src.query.staleness.hash_file_matches", "use std::path::Path;\n\npub fn file_byte_len(abs: &Path) -> Option<u64> {\n    std::fs::metadata(abs).ok().map(|m| m.len())\n}\n", "file_byte_len"),
    ]
    for i, (canon, code, sym) in enumerate(siblings, 1):
        cases.append(Suite1Case(f"rs_dec_sib_{i}", lang, repo, "clone_detection", "decoy_sibling", False, canon, f"src/eval_sib_{i}.rs", sym, code))

    # 3 Hard Decoy: cleanly refactored shared-callee orchestrators (expected=False)
    orchestrators = [
        ("src.query.staleness.hash_file_matches", "use std::path::Path;\nuse crate::hash::fnv1a64;\n\npub fn hash_two_files(a: &Path, b: &Path) -> Option<(u64, u64)> {\n    let ba = std::fs::read(a).ok()?;\n    let bb = std::fs::read(b).ok()?;\n    Some((fnv1a64(&ba), fnv1a64(&bb)))\n}\n", "hash_two_files"),
        ("src.time.unix_now_secs", "use crate::time::unix_now_secs;\n\npub fn elapsed_since(start_secs: i64) -> i64 {\n    unix_now_secs().saturating_sub(start_secs)\n}\n", "elapsed_since"),
        ("src.query.scope.scope_pattern", "use crate::query::scope::scope_pattern;\n\npub fn multi_scope_patterns(paths: &[&str]) -> Vec<String> {\n    paths.iter().map(|p| scope_pattern(p)).collect()\n}\n", "multi_scope_patterns"),
    ]
    for i, (canon, code, sym) in enumerate(orchestrators, 1):
        cases.append(Suite1Case(f"rs_dec_orch_{i}", lang, repo, "clone_detection", "decoy_orchestrator", False, canon, f"src/eval_orch_{i}.rs", sym, code))

    # 3 Hard Decoy: legitimate typed/visibility facades (expected=False)
    facades = [
        ("src.hash.fnv1a64", "use crate::hash::fnv1a64;\n\npub fn hash_str(s: &str) -> u64 {\n    fnv1a64(s.as_bytes())\n}\n", "hash_str"),
        ("src.time.unix_now_secs", "use crate::time::unix_now_secs;\n\npub fn timestamp_tag() -> String {\n    format!(\"ts={}\", unix_now_secs())\n}\n", "timestamp_tag"),
        ("src.query.scope.scope_pattern", "use crate::query::scope::scope_pattern;\n\npub(crate) fn scoped_glob(dir: &str) -> String {\n    scope_pattern(dir)\n}\n", "scoped_glob"),
    ]
    for i, (canon, code, sym) in enumerate(facades, 1):
        cases.append(Suite1Case(f"rs_dec_fac_{i}", lang, repo, "clone_detection", "decoy_facade", False, canon, f"src/eval_fac_{i}.rs", sym, code))

    # 3 YAGNI positive controls (slice="yagni_diff", expected=True)
    yagni = [
        ("yagni_wrapper", "src.hash.fnv1a64", "use crate::hash::fnv1a64;\n\nfn wrap_hash_rs(b: &[u8]) -> u64 {\n    fnv1a64(b)\n}\n\npub fn only_caller_rs(b: &[u8]) -> u64 {\n    wrap_hash_rs(b)\n}\n", "wrap_hash_rs"),
        ("yagni_orphan", "src.hash.fnv1a64", "pub fn unused_helper_rs(x: i32) -> i32 {\n    x.saturating_mul(3).saturating_add(1)\n}\n", "unused_helper_rs"),
        ("yagni_single_impl", "src.hash.fnv1a64", "pub trait SingleHasher {\n    fn digest(&self, data: &[u8]) -> u64;\n}\n\npub struct OnlyHasher;\n\nimpl SingleHasher for OnlyHasher {\n    fn digest(&self, data: &[u8]) -> u64 {\n        data.len() as u64\n    }\n}\n", "SingleHasher"),
    ]
    for i, (cat, canon, code, sym) in enumerate(yagni, 1):
        cases.append(Suite1Case(f"rs_yagni_{i}", lang, repo, "yagni_diff", cat, True, canon, f"src/eval_yagni_{i}.rs", sym, code))

    return cases


def _build_ts_cases() -> list[Suite1Case]:
    cases: list[Suite1Case] = []
    repo = "engram-snap"
    lang = "typescript"

    # 4 Type-1 exact copies
    type1_specs = [
        (
            "integrations.shared.format.formatTokens",
            "export function dupFormatTokens(n: number): string {\n  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`\n  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`\n  return String(n)\n}\n",
            "dupFormatTokens",
        ),
        (
            "integrations.shared.evidence.tokensOf",
            "const CHARS_PER_TOKEN = 4\nexport function dupTokensOf(chars: number): number {\n  return Math.round(chars / CHARS_PER_TOKEN)\n}\n",
            "dupTokensOf",
        ),
        (
            "integrations.shared.evidence.p50",
            "export function dupP50(xs: number[]): number | null {\n  return xs.length === 0 ? null : [...xs].sort((a, b) => a - b)[Math.floor((xs.length - 1) / 2)]!\n}\n",
            "dupP50",
        ),
        (
            "integrations.shared.evidence.ms",
            "export function dupMs(n: number | null): string {\n  return n === null ? '-' : n < 10 ? `${n.toFixed(1)} ms` : `${Math.round(n)} ms`\n}\n",
            "dupMs",
        ),
    ]
    for i, (canon, code, sym) in enumerate(type1_specs, 1):
        cases.append(Suite1Case(f"ts_t1_{i}", lang, repo, "clone_detection", "type1", True, canon, f"integrations/shared/_eval_t1_{i}.ts", sym, code))

    # 6 Type-2 full AST alpha-renamed (0 shared name tokens)
    type2_specs = [
        (
            "integrations.shared.format.formatTokens",
            "export function compactCountLabel(qty: number): string {\n  if (qty >= 1_000_000) return `${(qty / 1_000_000).toFixed(1)}M`\n  if (qty >= 1_000) return `${(qty / 1_000).toFixed(1)}k`\n  return String(qty)\n}\n",
            "compactCountLabel",
        ),
        (
            "integrations.shared.evidence.tokensOf",
            "const DIVISOR = 4\nexport function estimateUnits(len: number): number {\n  return Math.round(len / DIVISOR)\n}\n",
            "estimateUnits",
        ),
        (
            "integrations.shared.evidence.p50",
            "export function medianValue(samples: number[]): number | null {\n  return samples.length === 0 ? null : [...samples].sort((lhs, rhs) => lhs - rhs)[Math.floor((samples.length - 1) / 2)]!\n}\n",
            "medianValue",
        ),
        (
            "integrations.shared.evidence.ms",
            "export function renderDuration(elapsed: number | null): string {\n  return elapsed === null ? '-' : elapsed < 10 ? `${elapsed.toFixed(1)} ms` : `${Math.round(elapsed)} ms`\n}\n",
            "renderDuration",
        ),
        (
            "integrations.shared.evidence.sideOf",
            "const SKIP_SET = new Set(['session', 'usage', 'stats', 'doctor', 'dashboard', 'other', 'build'])\nexport function classifyTool(tag: string): 'engram' | 'discover' | 'read' | null {\n  if (tag.startsWith('eg:')) return SKIP_SET.has(tag.slice(3)) ? null : 'engram'\n  return tag === 'discover' ? 'discover' : tag === 'read' ? 'read' : null\n}\n",
            "classifyTool",
        ),
        (
            "integrations.shared.format.formatTokens",
            "export function humanizeMagnitude(amount: number): string {\n  if (amount >= 1_000_000) {\n    return `${(amount / 1_000_000).toFixed(1)}M`\n  }\n  if (amount >= 1_000) {\n    return `${(amount / 1_000).toFixed(1)}k`\n  }\n  return String(amount)\n}\n",
            "humanizeMagnitude",
        ),
    ]
    for i, (canon, code, sym) in enumerate(type2_specs, 1):
        cases.append(Suite1Case(f"ts_t2_{i}", lang, repo, "clone_detection", "type2", True, canon, f"integrations/shared/_eval_t2_{i}.ts", sym, code))

    # 6 Type-3 control-flow/guard-mutated with 0 internal callees
    type3_specs = [
        ("integrations.shared.format.formatTokens", "export function guardFormatTok(n: number): string {\n  if (!Number.isFinite(n) || n < 0) return '0'\n  if (n >= 1_000_000) return `${(n / 1_000_000).toFixed(1)}M`\n  if (n >= 1_000) return `${(n / 1_000).toFixed(1)}k`\n  return String(n)\n}\n", "guardFormatTok"),
        ("integrations.shared.evidence.p50", "export function guardMedian(xs: number[]): number | null {\n  if (xs.length === 0) return null\n  const sorted = [...xs].sort((a, b) => a - b)\n  return sorted[Math.floor((sorted.length - 1) / 2)] ?? null\n}\n", "guardMedian"),
        ("integrations.shared.evidence.ms", "export function guardMs(n: number | null): string {\n  if (n === null || Number.isNaN(n)) return '-'\n  if (n < 10) return `${n.toFixed(1)} ms`\n  return `${Math.round(n)} ms`\n}\n", "guardMs"),
        ("integrations.shared.evidence.tokensOf", "export function guardTokensOf(chars: number): number {\n  if (chars <= 0) return 0\n  return Math.round(chars / 4)\n}\n", "guardTokensOf"),
        ("integrations.shared.evidence.sideOf", "export function guardSideOf(k: string): string | null {\n  if (!k) return null\n  if (k.startsWith('eg:')) {\n    const sub = k.slice(3)\n    if (['session', 'usage', 'stats', 'doctor', 'dashboard', 'other', 'build'].includes(sub)) return null\n    return 'engram'\n  }\n  return k === 'discover' ? 'discover' : k === 'read' ? 'read' : null\n}\n", "guardSideOf"),
        ("integrations.shared.format.formatTokens", "export function guardCompactNum(v: number): string {\n  if (v >= 1_000_000) { return `${(v / 1_000_000).toFixed(1)}M` }\n  else if (v >= 1_000) { return `${(v / 1_000).toFixed(1)}k` }\n  else { return `${v}` }\n}\n", "guardCompactNum"),
    ]
    for i, (canon, code, sym) in enumerate(type3_specs, 1):
        cases.append(Suite1Case(f"ts_t3_{i}", lang, repo, "clone_detection", "type3_zero_callee", True, canon, f"integrations/shared/_eval_t3_{i}.ts", sym, code))

    # 4 Sub-function 10-line copy-paste blocks inside 60-line functions
    subfn_blocks = [
        ("integrations.shared.format.formatTokens", [
            "let label = String(scaled);",
            "if (scaled >= 1_000_000) {",
            "  label = `${(scaled / 1_000_000).toFixed(1)}M`;",
            "} else if (scaled >= 1_000) {",
            "  label = `${(scaled / 1_000).toFixed(1)}k`;",
            "}",
            "if (label.length > 0) {",
            "  out.push(label);",
            "} else {",
            "  rejected += 1;",
            "}",
        ]),
        ("integrations.shared.evidence.p50", [
            "const arr = [entry.score, scaled, totalScore];",
            "let mid: number | null = null;",
            "if (arr.length > 0) {",
            "  const ordered = [...arr].sort((a, b) => a - b);",
            "  mid = ordered[Math.floor((ordered.length - 1) / 2)]!;",
            "}",
            "if (mid !== null && mid > 0) {",
            "  out.push(String(mid));",
            "} else {",
            "  rejected += 1;",
            "}",
        ]),
        ("integrations.shared.evidence.ms", [
            "let dur = '-';",
            "if (scaled >= 0) {",
            "  if (scaled < 10) {",
            "    dur = `${scaled.toFixed(1)} ms`;",
            "  } else {",
            "    dur = `${Math.round(scaled)} ms`;",
            "  }",
            "}",
            "if (dur !== '-') out.push(dur);",
            "else rejected += 1;",
        ]),
        ("integrations.shared.evidence.sideOf", [
            "const diag = new Set(['session', 'usage', 'stats', 'doctor', 'dashboard', 'other', 'build']);",
            "let side: string | null = null;",
            "if (entry.name.startsWith('eg:')) {",
            "  side = diag.has(entry.name.slice(3)) ? null : 'engram';",
            "} else if (entry.name === 'discover' || entry.name === 'read') {",
            "  side = entry.name;",
            "}",
            "if (side) out.push(side);",
            "else rejected += 1;",
            "totalScore += 1;",
        ]),
    ]
    for i, (canon, block) in enumerate(subfn_blocks, 1):
        code = _pad_ts_lines(block, i)
        cases.append(Suite1Case(f"ts_sub_{i}", lang, repo, "clone_detection", "subfunction", True, canon, f"integrations/shared/_eval_sub_{i}.ts", f"evalSubfnTs{i}", code))

    # 4 Type-4 algorithmic rewrites
    type4_specs = [
        ("integrations.shared.format.formatTokens", "export function tableFormatTokens(n: number): string {\n  const units: Array<[number, string]> = [[1_000_000, 'M'], [1_000, 'k']]\n  for (const [div, suffix] of units) {\n    if (n >= div) return `${(n / div).toFixed(1)}${suffix}`\n  }\n  return String(n)\n}\n", "tableFormatTokens"),
        ("integrations.shared.evidence.p50", "export function switchP50(xs: number[]): number | null {\n  switch (xs.length) {\n    case 0: return null\n    case 1: return xs[0]!\n    default: return [...xs].sort((a, b) => a - b)[Math.floor((xs.length - 1) / 2)]!\n  }\n}\n", "switchP50"),
        ("integrations.shared.evidence.ms", "export function branchMs(n: number | null): string {\n  if (n === null) return '-'\n  const formatted = n < 10 ? n.toFixed(1) : String(Math.round(n))\n  return `${formatted} ms`\n}\n", "branchMs"),
        ("integrations.shared.evidence.tokensOf", "export function ceilTokensOf(chars: number): number {\n  return Math.round(chars * 0.25)\n}\n", "ceilTokensOf"),
    ]
    for i, (canon, code, sym) in enumerate(type4_specs, 1):
        cases.append(Suite1Case(f"ts_t4_{i}", lang, repo, "clone_detection", "type4", True, canon, f"integrations/shared/_eval_t4_{i}.ts", sym, code))

    # 6 Hard Decoy: single-site behavioral mutants (expected=False)
    mutants = [
        ("integrations.shared.format.formatTokens", "export function formatBytesMutant(n: number): string {\n  if (n >= 1_048_576) return `${(n / 1_048_576).toFixed(1)}MiB`\n  if (n >= 1_024) return `${(n / 1_024).toFixed(1)}KiB`\n  return `${n}B`\n}\n", "formatBytesMutant"),
        ("integrations.shared.evidence.p50", "export function p95Value(xs: number[]): number | null {\n  return xs.length === 0 ? null : [...xs].sort((a, b) => a - b)[Math.floor((xs.length - 1) * 0.95)]!\n}\n", "p95Value"),
        ("integrations.shared.evidence.ms", "export function secsFormat(n: number | null): string {\n  return n === null ? 'n/a' : n < 10 ? `${n.toFixed(2)} s` : `${Math.round(n)} s`\n}\n", "secsFormat"),
        ("integrations.shared.evidence.tokensOf", "export function charsFromTokens(tokens: number): number {\n  return Math.round(tokens * 4)\n}\n", "charsFromTokens"),
        ("integrations.shared.evidence.sideOf", "export function isDiagnosticEg(k: string): boolean {\n  return k.startsWith('eg:') && ['session', 'usage', 'stats'].includes(k.slice(3))\n}\n", "isDiagnosticEg"),
        ("integrations.shared.format.formatTokens", "export function formatSignedDelta(n: number): string {\n  if (n > 0) return `+${n}`\n  if (n < 0) return `${n}`\n  return '0'\n}\n", "formatSignedDelta"),
    ]
    for i, (canon, code, sym) in enumerate(mutants, 1):
        cases.append(Suite1Case(f"ts_dec_mut_{i}", lang, repo, "clone_detection", "decoy_mutant", False, canon, f"integrations/shared/_eval_mut_{i}.ts", sym, code))

    # 4 Hard Decoy: semantic-neighbor siblings (expected=False)
    siblings = [
        ("integrations.shared.format.formatTokens", "export function parseTokenCount(raw: string): number {\n  if (raw.endsWith('M')) return Number(raw.slice(0, -1)) * 1_000_000\n  if (raw.endsWith('k')) return Number(raw.slice(0, -1)) * 1_000\n  return Number(raw) || 0\n}\n", "parseTokenCount"),
        ("integrations.shared.evidence.p50", "export function meanValue(xs: number[]): number | null {\n  if (xs.length === 0) return null\n  return xs.reduce((a, b) => a + b, 0) / xs.length\n}\n", "meanValue"),
        ("integrations.shared.evidence.ms", "export function formatPct(ratio: number | null): string {\n  return ratio === null ? '-' : `${Math.round(ratio * 100)}%`\n}\n", "formatPct"),
        ("integrations.shared.evidence.tokensOf", "export function clampPositive(n: number): number {\n  return n < 0 ? 0 : n\n}\n", "clampPositive"),
    ]
    for i, (canon, code, sym) in enumerate(siblings, 1):
        cases.append(Suite1Case(f"ts_dec_sib_{i}", lang, repo, "clone_detection", "decoy_sibling", False, canon, f"integrations/shared/_eval_sib_{i}.ts", sym, code))

    # 3 Hard Decoy: cleanly refactored shared-callee orchestrators (expected=False)
    orchestrators = [
        ("integrations.shared.format.formatTokens", "import { formatTokens } from './format.ts'\n\nexport function formatTokenPair(a: number, b: number): string {\n  return `${formatTokens(a)} / ${formatTokens(b)}`\n}\n", "formatTokenPair"),
        ("integrations.shared.format.formatTokens", "import { formatTokens } from './format.ts'\n\nexport function formatTotalAndAvg(total: number, count: number): string {\n  const avg = count > 0 ? Math.round(total / count) : 0\n  return `${formatTokens(avg)} (${formatTokens(total)})`\n}\n", "formatTotalAndAvg"),
        ("integrations.shared.format.formatTokens", "import { formatTokens } from './format.ts'\n\nexport function summarizeBucket(label: string, tokens: number): string {\n  return `${label}: ${formatTokens(tokens)}`\n}\n", "summarizeBucket"),
    ]
    for i, (canon, code, sym) in enumerate(orchestrators, 1):
        cases.append(Suite1Case(f"ts_dec_orch_{i}", lang, repo, "clone_detection", "decoy_orchestrator", False, canon, f"integrations/shared/_eval_orch_{i}.ts", sym, code))

    # 3 Hard Decoy: legitimate typed/visibility facades (expected=False)
    facades = [
        ("integrations.shared.format.formatTokens", "import { formatTokens } from './format.ts'\n\nexport type FormattedCount = string & { readonly __brand: 'FormattedCount' }\n\nexport function brandTokenCount(n: number): FormattedCount {\n  return formatTokens(n) as FormattedCount\n}\n", "brandTokenCount"),
        ("integrations.shared.format.formatTokens", "import { formatTokens } from './format.ts'\n\nexport function formatOptionalTokens(n: number | null): string {\n  return n === null ? '-' : formatTokens(n)\n}\n", "formatOptionalTokens"),
        ("integrations.shared.format.formatTokens", "import { formatTokens } from './format.ts'\n\nexport const TOKEN_FORMATTER = (n: number): string => formatTokens(n)\n", "TOKEN_FORMATTER"),
    ]
    for i, (canon, code, sym) in enumerate(facades, 1):
        cases.append(Suite1Case(f"ts_dec_fac_{i}", lang, repo, "clone_detection", "decoy_facade", False, canon, f"integrations/shared/_eval_fac_{i}.ts", sym, code))

    # 3 YAGNI positive controls (slice="yagni_diff", expected=True)
    yagni = [
        ("yagni_wrapper", "integrations.shared.format.formatTokens", "import { formatTokens } from './format.ts'\n\nfunction wrapFmt(n: number): string {\n  return formatTokens(n)\n}\n\nexport function callWrapFmt(n: number): string {\n  return wrapFmt(n)\n}\n", "wrapFmt"),
        ("yagni_orphan", "integrations.shared.format.formatTokens", "export function unusedHelperTs(n: number): number {\n  return (n * 3) + 1\n}\n", "unusedHelperTs"),
        ("yagni_single_impl", "integrations.shared.format.formatTokens", "export interface SingleFormatter {\n  render(n: number): string\n}\n\nexport class OnlyFormatter implements SingleFormatter {\n  render(n: number): string {\n    return String(n)\n  }\n}\n", "SingleFormatter"),
    ]
    for i, (cat, canon, code, sym) in enumerate(yagni, 1):
        cases.append(Suite1Case(f"ts_yagni_{i}", lang, repo, "yagni_diff", cat, True, canon, f"integrations/shared/_eval_yagni_{i}.ts", sym, code))

    return cases


def build_all_cases() -> list[Suite1Case]:
    return _build_python_cases() + _build_rust_cases() + _build_ts_cases()


if __name__ == "__main__":
    all_cases = build_all_cases()
    clone_cases = [c for c in all_cases if c.slice == "clone_detection"]
    yagni_cases = [c for c in all_cases if c.slice == "yagni_diff"]
    print(f"Total cases: {len(all_cases)} (clone_detection={len(clone_cases)}, yagni_diff={len(yagni_cases)})")
    print(f"Clone positives: {sum(1 for c in clone_cases if c.expected)}, decoys: {sum(1 for c in clone_cases if not c.expected)}")
