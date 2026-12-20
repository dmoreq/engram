#!/usr/bin/env node
// Offline preflight. Requires TypeScript 6.0.3 and ast-grep on PATH.
// Set TYPESCRIPT_MODULE to the installed TypeScript package directory if needed.
// Pass --hotspot-metrics to emit the shared, unscored observation as JSON.
// Both benchmark arms read these rows. Treat this task as a ranking control
// when reporting navigation gains.
import assert from "node:assert/strict";
import { execFileSync } from "node:child_process";
import { createHash } from "node:crypto";
import { mkdtempSync, readFileSync, rmSync } from "node:fs";
import { createRequire } from "node:module";
import { tmpdir } from "node:os";
import { join, posix, relative } from "node:path";
import { fileURLToPath } from "node:url";

const require = createRequire(import.meta.url);
const evaluationRoot = fileURLToPath(new URL("..", import.meta.url));
const engramRoot = fileURLToPath(new URL("../../..", import.meta.url));
const zodRoot = join(evaluationRoot, "corpus-history", "zod");
const manifest = JSON.parse(readFileSync(
  join(evaluationRoot, "groundtruth", "parts", "arch_v16_features.json"), "utf8",
));
const args = process.argv.slice(2);
const metricsOnly = args.length === 1 && args[0] === "--hotspot-metrics";
assert(args.length === 0 || metricsOnly, "usage: validate_arch_v16_labels.mjs [--hotspot-metrics]");

function run(program, args, options = {}) {
  return execFileSync(program, args, { timeout: 30000, maxBuffer: 32 * 1024 * 1024, ...options });
}

function git(root, ...args) {
  return run("git", ["-C", root, ...args], { encoding: "utf8" });
}

function pinnedFiles(root, commit, scope, suffix) {
  return git(root, "ls-tree", "-rz", "--name-only", commit, "--", scope)
    .split("\0").filter((file) => file.endsWith(suffix));
}

function productionTypeScript(file) {
  return !file.split("/").some((part) => /^(tests?|__tests__|benchmarks?|__snapshots__)$/.test(part))
    && !/\.(test|spec|d)\.ts$/.test(file);
}

function loadTypeScript() {
  const modulePath = process.env.TYPESCRIPT_MODULE;
  const ts = require(modulePath || join(
    run("npm", ["root", "--global"], { encoding: "utf8" }).trim(), "typescript",
  ));
  assert.equal(ts.version, "6.0.3", "use TypeScript 6.0.3 for the frozen measurements");
  return ts;
}

function readChurn(commit, files) {
  assert.equal(git(zodRoot, "rev-list", "--count", "-n", "500", commit).trim(), "500");
  const churn = new Map(files.map((file) => [file, 0]));
  const history = git(zodRoot, "log", "-n", "500", "--format=%x1e", "--name-only", commit);
  for (const entry of history.split("\x1e")) {
    for (const file of new Set(entry.trim().split("\n"))) {
      if (churn.has(file)) churn.set(file, churn.get(file) + 1);
    }
  }
  return churn;
}

function complexity(ts, source, recordImport) {
  // Each function starts at one and counts its own decisions. Nested
  // functions contribute their own score and leave the parent's score alone.
  const decisions = new Set([
    ts.SyntaxKind.IfStatement, ts.SyntaxKind.ConditionalExpression, ts.SyntaxKind.CatchClause,
    ts.SyntaxKind.CaseClause, ts.SyntaxKind.ForStatement, ts.SyntaxKind.ForOfStatement,
    ts.SyntaxKind.ForInStatement, ts.SyntaxKind.WhileStatement, ts.SyntaxKind.DoStatement,
  ]);
  const shortCircuit = new Set([
    ts.SyntaxKind.AmpersandAmpersandToken, ts.SyntaxKind.BarBarToken, ts.SyntaxKind.QuestionQuestionToken,
  ]);
  let max = 1;
  function visit(node, parent) {
    if (ts.isFunctionLike(node)) {
      const current = { count: 1 };
      ts.forEachChild(node, (child) => visit(child, current));
      max = Math.max(max, current.count);
      return;
    }
    if (ts.isImportDeclaration(node) || ts.isExportDeclaration(node)) {
      const target = node.moduleSpecifier?.text;
      if (target?.startsWith(".")) recordImport(target);
    }
    if (parent && (decisions.has(node.kind) ||
      (ts.isBinaryExpression(node) && shortCircuit.has(node.operatorToken.kind)))) parent.count++;
    ts.forEachChild(node, (child) => visit(child, parent));
  }
  visit(source, null);
  return max;
}

function hotspotMetrics(commit) {
  const ts = loadTypeScript();
  const files = pinnedFiles(zodRoot, commit, "packages/zod/src", ".ts").filter(productionTypeScript);
  const churn = readChurn(commit, files);
  const neighbors = new Map(files.map((file) => [file, new Set()]));
  const maxComplexity = new Map();
  for (const file of files) {
    const body = git(zodRoot, "show", `${commit}:${file}`);
    const source = ts.createSourceFile(file, body, ts.ScriptTarget.Latest, true);
    maxComplexity.set(file, complexity(ts, source, (target) => {
      const stem = posix.join(posix.dirname(file), target.replace(/\.[cm]?js$/, ""));
      const resolved = [stem, `${stem}.ts`, `${stem}/index.ts`].find((path) => neighbors.has(path));
      if (resolved && resolved !== file) {
        neighbors.get(file).add(resolved);
        neighbors.get(resolved).add(file);
      }
    }));
  }
  return files.map((file) => ({
    path: file, churn: churn.get(file), degree: neighbors.get(file).size, max_cc: maxComplexity.get(file),
  })).sort((a, b) => comparePaths(a.path, b.path));
}

function comparePaths(first, second) {
  return first < second ? -1 : Number(first > second);
}

function importPaths(declaration) {
  const tokens = declaration.replace(/^[\s\S]*?\buse\s+/, "").match(/\w+|[{}*,;]/g) || [];
  const paths = [];
  let offset = 0;
  function readBranch(prefix) {
    const parts = [...prefix];
    while (tokens[offset] && ![",", "}", ";"].includes(tokens[offset])) {
      const token = tokens[offset++];
      if (token === "{") {
        while (tokens[offset] !== "}") {
          assert(tokens[offset], declaration);
          readBranch(parts);
          if (tokens[offset] === ",") offset++;
          else assert.equal(tokens[offset], "}", declaration);
        }
        offset++;
        return;
      }
      if (token === "as") {
        offset++;
        break;
      }
      parts.push(token);
    }
    paths.push(parts);
  }
  readBranch([]);
  return paths;
}

function importTarget(parts, sourceModule, modules) {
  // This benchmark counts a named use of a member of an in-scope module.
  // A wildcard import does not prove a named reference to a specific file.
  let base = sourceModule;
  if (parts[0] === "crate") {
    base = [];
    parts.shift();
  } else if (parts[0] === "self") {
    parts.shift();
  } else {
    while (parts[0] === "super") {
      base = base.slice(0, -1);
      parts.shift();
    }
  }
  if (parts.at(-1) === "*") return null;
  const importedModule = [...base, ...parts.slice(0, -1)].join("/");
  return modules.get(importedModule);
}

function manifestJson(value) {
  if (Array.isArray(value)) return `[${value.map(manifestJson).join(", ")}]`;
  if (value && typeof value === "object") {
    const entries = Object.keys(value).sort()
      .map((key) => `${JSON.stringify(key)}: ${manifestJson(value[key])}`);
    return `{${entries.join(", ")}}`;
  }
  return JSON.stringify(value);
}

function rustImports(commit) {
  const files = pinnedFiles(engramRoot, commit, "src/query", ".rs")
    .filter((file) => !file.split("/").some((part) => /^tests?(\.rs)?$/.test(part)));
  const modules = new Map(files.map((file) => [
    file.slice(4, -3).replace(/\/mod$/, ""), file,
  ]));
  const scratch = mkdtempSync(join(tmpdir(), "arch-v16-labels-"));
  let matches;
  try {
    const archive = run("git", ["-C", engramRoot, "archive", commit, "src/query"]);
    run("tar", ["-xf", "-", "-C", scratch], { input: archive });
    const rule = `id: query-import
language: Rust
rule:
  kind: use_declaration
  not:
    inside:
      stopBy: end
      regex: '^mod tests?\\b'
      kind: mod_item`;
    matches = run("ast-grep", ["scan", "--inline-rules", rule, "--json=stream",
      ...files.map((file) => join(scratch, file))], { encoding: "utf8" });
  } finally {
    rmSync(scratch, { recursive: true, force: true });
  }
  const edges = new Map(files.map((file) => [file, new Map()]));
  for (const match of matches.trim().split("\n").map(JSON.parse)) {
    const file = relative(scratch, match.file);
    const sourceModule = file.slice(4, -3).replace(/\/mod$/, "").split("/");
    for (const parts of importPaths(match.text)) {
      const target = importTarget(parts, sourceModule, modules);
      if (target && target !== file && !edges.get(file).has(target)) {
        edges.get(file).set(target, match.range.start.line + 1);
      }
    }
  }
  const sharedGraph = "src/query/graph_csr.rs";
  for (const filename of ["arch.rs", "ppr.rs"]) {
    const file = `src/query/${filename}`;
    assert(edges.get(file).has(sharedGraph), `${file} must import ${sharedGraph}`);
    assert(!edges.get(sharedGraph).has(file), `${sharedGraph} must lack a reverse import to ${file}`);
  }
  const pairs = [];
  for (const file of files) {
    for (const [target, line] of edges.get(file)) {
      const reverse = edges.get(target).get(file);
      if (file < target && reverse) pairs.push([[file, target], [line, reverse]]);
    }
  }
  return pairs.sort(([first], [second]) => comparePaths(first[0], second[0]) || comparePaths(first[1], second[1]));
}

function zodCyclePairs(commit) {
  const ts = loadTypeScript();
  const files = pinnedFiles(zodRoot, commit, "packages/zod/src/v4/core", ".ts")
    .filter(productionTypeScript);
  const imports = new Map(files.map((file) => [file, new Set()]));
  for (const file of files) {
    const source = ts.createSourceFile(file, git(zodRoot, "show", `${commit}:${file}`), ts.ScriptTarget.Latest);
    complexity(ts, source, (target) => {
      const stem = posix.join(posix.dirname(file), target.replace(/\.[cm]?js$/, ""));
      const resolved = [stem, `${stem}.ts`, `${stem}/index.ts`].find((path) => imports.has(path));
      if (resolved && resolved !== file) imports.get(file).add(resolved);
    });
  }
  return files.sort(comparePaths).flatMap((file) => [...imports.get(file)].sort(comparePaths)
    .filter((target) => comparePaths(file, target) < 0 && imports.get(target).has(file))
    .map((target) => [file, target]));
}

try {
  const metrics = hotspotMetrics(manifest.corpora.zod);
  const visible = metrics.filter(({ churn, degree }) => churn > 0 && degree > 0);
  if (metricsOnly) {
    console.log(JSON.stringify(visible));
  } else {
    const score = ({ churn, degree, max_cc }) => churn * degree * max_cc;
    const best = metrics.sort((a, b) => score(b) - score(a) || comparePaths(a.path, b.path))[0];
    const pairs = rustImports(manifest.corpora.engram);
    const zodPairs = zodCyclePairs(manifest.corpora.zod);
    console.log(JSON.stringify({ best: { ...best, score: score(best) }, pairs, zodPairs }, null, 2));
    const [hotspot, cycle] = ["tc16_02_zod_hotspot", "tc16_10_engram_query_file_cycle"]
      .map((id) => manifest.tasks.find((task) => task.id === id));
    assert.deepEqual(hotspot.hotspot_metrics, visible);
    assert.deepEqual(hotspot.expected_files_any, [best.path]);
    assert.deepEqual(hotspot.oracle_answer.target_files, [best.path]);
    assert.deepEqual(cycle.expected_file_pairs, pairs.map(([files]) => files));
    assert(pairs.some(([files]) => JSON.stringify(files) === JSON.stringify(cycle.oracle_answer.target_files)));
    assert.equal(hotspot.oracle_answer.verdict, hotspot.expected_verdict);
    assert.equal(cycle.oracle_answer.verdict, cycle.expected_verdict);
    const zodCycle = manifest.tasks.find((task) => task.id === "tc16_09_zod_core_file_cycle");
    assert.deepEqual(zodCycle.expected_file_pairs, zodPairs);
    assert(zodPairs.some((files) => JSON.stringify(files) === JSON.stringify(zodCycle.oracle_answer.target_files)));
    const digest = createHash("sha256").update(manifestJson(manifest.tasks)).digest("hex");
    assert.equal(manifest.manifest_sha256, digest);
  }
} catch (error) {
  console.error(error.message);
  process.exitCode = 1;
}
