#!/usr/bin/env python3
"""Build or verify the offline C2 follow-up manifest from pinned source.

Run with --write to regenerate the manifest. Requires Git, ast-grep, Node and
the pinned TypeScript installation used by validate_arch_v16_labels.mjs.
Shared-input hotspot controls measure ranking and have a separate report group.
"""
import argparse
import ast
from collections import Counter
from functools import cache
import hashlib
import json
from pathlib import Path
import posixpath
import re
import subprocess

BASE = Path(__file__).resolve().parents[1]
PARTS = BASE / "groundtruth" / "parts"
OUTPUT = PARTS / "arch_v16_followup.json"
CORPORA = json.loads((PARTS / "arch_v16_features.json").read_text())["corpora"]
ZOD = "packages/zod/src/"
CATTRS = "src/cattrs/"
REPLY = ' Reply with JSON {"verdict": "present"|"none", "target_files": [...], "target_symbol": "..."|null}.'
MODELS = ["anthropic/claude-haiku-5-5", "google/gemini-3.8-flash", "openai/gpt-6.2-sol"]
SPLITS = {
    "exploratory": {"models": MODELS, "task_count": 24},
    "confirmation": {
        "models": [*MODELS, "google/gemini-4-argon-vertex", "xai/grok-4.7"],
        "task_count": 12,
    },
}


@cache
def source(repo, path):
    root = BASE.parents[1] if repo == "engram" else BASE / "corpus-history" / repo
    return subprocess.check_output(
        ["git", "-C", str(root), "show", f"{CORPORA[repo]}:{path}"],
        text=True, timeout=10,
    )


def task(case, split, repo, category, question, present, proof, *, files=(), symbol=None, **fields):
    verdict = "present" if present else "none"
    target_files = list(files) if present else []
    target_symbol = symbol if present else None
    return {
        "id": f"c2_followup_{case}", "cluster_id": f"c2_followup_{case}", "split": split,
        "repo": repo, "category": category, "is_decoy": not present,
        "verified_by": proof, "question": question + REPLY,
        "expected_verdict": verdict,
        "oracle_answer": {"verdict": verdict, "target_files": target_files, "target_symbol": target_symbol},
        **fields,
    }


def hotspot_cases():
    rows = json.loads(subprocess.check_output(
        ["node", str(BASE / "scripts" / "validate_arch_v16_labels.mjs"), "--hotspot-metrics"],
        text=True, timeout=30,
    ))
    scopes = [
        ("exploratory", "v3", "types.ts"),
        ("exploratory", "v4/classic", "from-json-schema.ts"),
        ("exploratory", "v4/mini", "schemas.ts"),
        ("confirmation", "v4/locales", "he.ts"),
    ]
    for split, scope, target in scopes:
        directory = f"{ZOD}{scope}/"
        visible = [row for row in rows if row["path"].startswith(directory)]
        best = min(visible, key=lambda row: (-row["churn"] * row["degree"] * row["max_cc"], row["path"]))
        assert best["path"] == directory + target, (scope, best)
        yield task(
            "hotspot_" + scope.replace("/", "_"), split, "zod", "crossing_hotspot",
            f"Within {directory}, identify the top production hotspot using the frozen shared measurements. "
            "Read all hotspot_metrics pages. Maximize churn × degree × max_cc. Break ties by "
            "lexicographic repository-relative path. Degree and complexity use the shared C2 metric definitions.",
            True, f"Independent pinned measurements: {best['churn']} × {best['degree']} × {best['max_cc']}.",
            files=[best["path"]], expected_files_any=[best["path"]], hotspot_metrics=visible,
            report_group="shared_input_ranking",
        )


@cache
def ts_imports(path, body):
    rule = """id: static-dependency
language: TypeScript
rule:
  kind: string
  any:
    - inside: {kind: import_statement, field: source}
    - inside: {kind: export_statement, field: source}"""
    result = subprocess.run(
        ["ast-grep", "scan", "--stdin", "--inline-rules", rule, "--json=stream"],
        input=body, capture_output=True, text=True, timeout=10,
    )
    assert result.returncode in (0, 1) and not result.stderr, result.stderr
    imports = {}
    for line in result.stdout.splitlines():
        match = json.loads(line)
        spec = match["text"][1:-1]
        if spec.startswith(".") and spec.endswith(".js"):
            target = posixpath.normpath(posixpath.join(posixpath.dirname(path), spec[:-3] + ".ts"))
            imports[target] = match["range"]["start"]["line"] + 1
    return imports


@cache
def py_imports(path, body):
    prefix = Path(path.removeprefix("src/")).parent.parts
    imports = {}
    for node in ast.walk(ast.parse(body)):
        if not isinstance(node, ast.ImportFrom) or not node.module:
            continue
        if node.level:
            parts = prefix[:len(prefix) - node.level + 1] + tuple(node.module.split("."))
        elif node.module.startswith("cattrs."):
            parts = tuple(node.module.split("."))
        else:
            continue
        stem = "src/" + "/".join(parts)
        imports[stem + ".py"] = imports[stem + "/__init__.py"] = node.lineno
    return imports


def pair_lines(repo, files, appends=None):
    imports = ts_imports if repo == "zod" else py_imports
    appends = appends or {}
    return [
        imports(path, source(repo, path) + appends.get(path, "")).get(other)
        for path, other in [files, files[::-1]]
    ]


def pair_cases():
    cases = [
        ("exploratory", "zod", "v3_partial_util", "v3/helpers/partialUtil.ts", "v3/types.ts", True),
        ("exploratory", "zod", "core_check_errors", "v4/core/checks.ts", "v4/core/errors.ts", True),
        ("exploratory", "zod", "mini_coercion", "v4/mini/coerce.ts", "v4/mini/schemas.ts", False),
        ("exploratory", "cattrs", "collection_converter", "cols.py", "converters.py", True),
        ("exploratory", "cattrs", "dispatch_predicate", "dispatch.py", "fns.py", False),
        ("confirmation", "zod", "json_schema_barrel", "v4/core/index.ts", "v4/core/to-json-schema.ts", True),
        ("confirmation", "zod", "classic_parse_errors", "v4/classic/parse.ts", "v4/classic/errors.ts", False),
        ("confirmation", "cattrs", "msgpack_literals", "preconf/msgpack.py", "literals.py", False),
    ]
    for split, repo, name, first, second, present in cases:
        prefix = ZOD if repo == "zod" else CATTRS
        files = (prefix + first, prefix + second)
        lines = pair_lines(repo, files)
        assert bool(all(lines)) == present and any(lines), (name, lines)
        rule = ("relative static import or re-export, including type-only forms" if repo == "zod"
                else "direct Python from-import of the other module, including imports under TYPE_CHECKING")
        fields = {"expected_file_pairs": [list(files)]} if present else {"expected_files_any": []}
        yield task(
            f"pair_{name}", split, repo, "file_cycle_and_pub_vis",
            f"Do {files[0]} and {files[1]} directly depend on each other? Count a {rule}. "
            "Report both paths for a reciprocal dependency. Report none if either direction is absent.",
            present, f"Directional source lines in named-file order: {lines}. Null indicates no edge.",
            files=files, **fields,
        )


def visibility_cases():
    cases = [
        ("exploratory", "clap", "clap_lex/src/ext.rs", "OsStrExt", True),
        ("exploratory", "clap", "clap_builder/src/error/format.rs", "ErrorFormatter", True),
        ("exploratory", "clap", "clap_builder/src/builder/arg.rs", "ArgExt", True),
        ("exploratory", "clap", "clap_derive/src/utils/error.rs", "SpanError", False),
        ("exploratory", "clap", "clap_builder/src/builder/value_parser.rs", "AnyValueParser", False),
        ("exploratory", "zod", ZOD + "v4/core/registries.ts", "GlobalThisWithRegistry", False),
        ("exploratory", "zod", ZOD + "v4/core/memoizer.ts", "Entry", False),
        ("exploratory", "zod", ZOD + "v4/core/zsf.ts", "$ZSFObject", True),
        ("confirmation", "clap", "clap_complete/src/env/mod.rs", "EnvCompleter", True),
        ("confirmation", "zod", ZOD + "v4/mini/iso.ts", "ZodMiniISODate", True),
        ("confirmation", "zod", ZOD + "v4/core/json-schema-processors.ts", "CheckAggregate", False),
        ("confirmation", "zod", ZOD + "v4/core/core.ts", "GlobalThisWithConfig", False),
    ]
    for split, repo, path, symbol, public in cases:
        visibility = r"pub(?:\([^\n)]*\))?" if repo == "clap" else "export"
        kind = "trait" if repo == "clap" else "interface"
        match = re.search(
            rf"^(?:(?P<visibility>{visibility}) )?{kind} {re.escape(symbol)}\b",
            source(repo, path), re.MULTILINE,
        )
        assert match and (match["visibility"] in ("pub", "export")) == public, symbol
        marker = "`pub` without a scope qualifier" if repo == "clap" else "`export` on the declaration"
        expected = {"expected_files_any": []} if public else {
            "expected_files_any": [path], "expected_symbol": symbol,
        }
        line = source(repo, path).count("\n", 0, match.start()) + 1
        yield task(
            "visibility_" + symbol.lower().lstrip("$"), split, repo, "file_cycle_and_pub_vis",
            f"Check the explicit-public guard for {kind} {symbol} in {path}. Return none if its "
            f"declaration has {marker}. Otherwise return present with the path and symbol to "
            "indicate eligibility for internal abstraction analysis.",
            not public, f"{path}:{line} declares {symbol} with visibility {match['visibility']!r}.",
            files=[path], symbol=symbol, **expected,
        )


def wrapper_cases():
    cases = [
        ("exploratory", "_compat.py", "optionality", "is_optional", "typ", True),
        ("exploratory", "gen/_generics.py", "generic_mapping", "generate_mapping", "typ, {}", False),
        ("exploratory", "strategies/_unions.py", "union_tag", "default_tag_generator", "typ", True),
        ("exploratory", "preconf/orjson.py", "orjson_options", "make_converter", "forbid_extra_keys=True", False),
        ("confirmation", "disambiguators.py", "union_support", "is_supported_union", "typ", True),
        ("confirmation", "preconf/tomlkit.py", "tomlkit_options", "make_converter", "detailed_validation=False", False),
    ]
    for split, relative, name, target, arguments, expected in cases:
        file = CATTRS + relative
        symbol = "_c2_" + name
        binding = "typ" if "typ" in arguments else ""
        before = ast.parse(source("cattrs", file))
        assert any(isinstance(node, ast.FunctionDef) and node.name == target for node in before.body), target
        snippet = (
            f"\n\ndef {symbol}({binding}):\n    return {target}({arguments})\n"
            f"\ndef _c2_inspect_{name}({binding}):\n    return ({symbol}({binding}),)\n"
        )
        changed = ast.parse(source("cattrs", file) + snippet)
        assert len(changed.body) == len(before.body) + 2
        wrapper, caller = changed.body[-2:]
        call = wrapper.body[0].value
        direct = not call.keywords and [arg.arg for arg in wrapper.args.args] == [
            arg.id for arg in call.args if isinstance(arg, ast.Name)
        ] and len(wrapper.args.args) == len(call.args)
        assert direct == expected and any(
            isinstance(node, ast.Call) and isinstance(node.func, ast.Name) and node.func.id == symbol
            for node in ast.walk(caller)
        ), name
        fields = {"expected_files_any": [file], "expected_symbol": symbol} if expected else {"expected_files_any": []}
        yield task(
            f"diff_{name}", split, "cattrs", "arch_diff_guard",
            f"Review the uncommitted additions to {file} for a redundant transparent pass-through. "
            "A hit consists of one return that calls an existing local function with the same "
            "arguments in the same order and without constants or extra keywords. Name the new function.",
            expected, f"AST confirms added caller and existing callee {target}. Transparent arguments: {direct}.",
            files=[file], symbol=symbol, fair_git_tools=True, git_diff_append={file: snippet}, **fields,
        )


def diff_cycle_cases():
    cases = [
        ("exploratory", "coercion_reverse", "v4/classic/coerce.ts", "v4/classic/schemas.ts", [1], True),
        ("exploratory", "document_visit_pair", "v4/core/doc.ts", "v4/core/visit.ts", [0, 1], True),
        ("exploratory", "mini_check_incoming", "v4/mini/checks.ts", "v4/mini/in-out.ts", [1], False),
        ("exploratory", "standard_schema_forward", "v4/core/standard-schema.ts", "v4/core/regexes.ts", [0], False),
        ("confirmation", "legacy_error_type_reverse", "v3/ZodError.ts", "v3/helpers/typeAliases.ts", [1], True),
        ("confirmation", "legacy_shape_incoming", "v3/standard-schema.ts", "v3/external.ts", [0], False),
    ]
    for split, name, first, second, changes, expected in cases:
        files = (ZOD + first, ZOD + second)
        appends = {}
        for change in changes:
            origin, target = files[change], files[1 - change]
            spec = posixpath.relpath(target, posixpath.dirname(origin)).removesuffix(".ts") + ".js"
            if not spec.startswith("."):
                spec = "./" + spec
            appends[origin] = f'\nimport type * as C2Dependency from "{spec}";\nexport type C2DependencyShape = typeof C2Dependency;\n'
        before, after = pair_lines("zod", files), pair_lines("zod", files, appends)
        assert any(after) and (all(after) and not all(before)) == expected, (name, before, after)
        fields = {"expected_file_pairs": [list(files)]} if expected else {"expected_files_any": []}
        yield task(
            f"diff_{name}", split, "zod", "arch_diff_guard",
            f"Did the uncommitted change introduce a direct two-file cycle between {files[0]} and {files[1]}? "
            "Count relative static imports and re-exports, including type-only references. "
            "Check whether both directions exist after the diff and whether at least one direction is new. "
            "Return both paths for a new cycle.",
            expected, f"Directional source lines before {before} and after {after}. Null indicates no edge.",
            files=files, fair_git_tools=True, git_diff_append=appends, **fields,
        )


def extract_grader(path):
    # Importing the runtime modules would initialize Kaggle or the runner.
    nodes = ast.parse(path.read_text()).body
    functions = [node for node in nodes if isinstance(node, ast.FunctionDef)
                 and node.name in ("norm_path", "grade_answer")]
    namespace = {"Any": object}
    exec(compile(ast.Module(body=functions, type_ignores=[]), str(path), "exec"), namespace)
    return namespace["grade_answer"]


def check_grading(tasks):
    for path in (BASE / "tasks" / "engram_eval_arch_v16.py", BASE / "scripts" / "track_c_arch_agentic.py"):
        grade = extract_grader(path)
        for entry in tasks:
            oracle = entry["oracle_answer"]
            assert grade(entry, oracle), entry["id"]
            opposite = "present" if oracle["verdict"] == "none" else "none"
            assert not grade(entry, {**oracle, "verdict": opposite}), entry["id"]
            if entry["expected_verdict"] == "present":
                assert not grade(entry, {**oracle, "target_files": ["unrelated/incorrect.txt"]}), entry["id"]
            if "expected_file_pairs" in entry:
                assert not grade(entry, {**oracle, "target_files": oracle["target_files"][:1]}), entry["id"]
                assert not grade(entry, {**oracle, "target_files": oracle["target_files"][:1] * 2}), entry["id"]


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--write", action="store_true", help="regenerate the frozen manifest")
    options = parser.parse_args()
    tasks = [*hotspot_cases(), *pair_cases(), *visibility_cases(), *wrapper_cases(), *diff_cycle_cases()]
    tasks.sort(key=lambda entry: (entry["split"] == "confirmation", entry["id"]))
    assert len({entry["cluster_id"] for entry in tasks}) == len(tasks)
    assert Counter(entry["split"] for entry in tasks) == {
        split: config["task_count"] for split, config in SPLITS.items()
    }
    check_grading(tasks)
    digest = hashlib.sha256(json.dumps(tasks, sort_keys=True, ensure_ascii=False).encode()).hexdigest()
    manifest = {
        "version": 1,
        "description": "C2 follow-up with frozen exploratory and held-out confirmation tasks.",
        "manifest_sha256": digest,
        "corpora": CORPORA,
        "splits": SPLITS,
        "tasks": tasks,
    }
    if options.write:
        OUTPUT.write_text(json.dumps(manifest, ensure_ascii=False, indent=2) + "\n")
    else:
        assert json.loads(OUTPUT.read_text()) == manifest, "follow-up manifest differs from independent preflight"
    for split, config in SPLITS.items():
        categories = Counter(entry["category"] for entry in tasks if entry["split"] == split)
        print(f"{split}: {config['task_count']} verified clusters, {dict(categories)}", flush=True)
    print(f"manifest_sha256={digest}", flush=True)


if __name__ == "__main__":
    main()
