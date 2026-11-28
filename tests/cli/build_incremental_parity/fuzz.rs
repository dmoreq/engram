//! The 200-step seeded differential fuzzer (`0x5EED_B1B2`): every mutation
//! must leave the incremental database logically identical to `--force`.

use super::{build_relaxed, carried_of, check_parity_round};
use crate::common::*;

// The name is the plan's test identifier; the hex suffix is not Rust style.
#[allow(non_snake_case)]
#[test]
fn b1_seeded_200_step_multilang_fuzzer_0x5EED_B1B2() {
    // Deterministic differential fuzzer: after every mutation the incremental
    // database must be logically identical to a `--force` rebuild.
    let repo = fuzz_corpus();
    let (code, stdout, stderr) = build_relaxed_initial(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let mut rng = Rng::new(0x5EED_B1B2);
    let mut fast_path_steps = 0;
    for step in 0..200 {
        apply_mutation(&repo, step, &mut rng);
        let line = build_relaxed(&repo);
        if carried_of(&line) > 0 {
            fast_path_steps += 1;
        }
        check_parity_round(&repo);
    }
    // Parity on a corpus that always rebuilt in full would prove nothing: the
    // fast path must carry a real share of the steps.
    assert!(
        fast_path_steps >= 150,
        "only {fast_path_steps}/200 steps used the incremental path"
    );
}

/// Initial build with the relaxed parse gate.
fn build_relaxed_initial(repo: &Path) -> (i32, String, String) {
    let out = eg(repo)
        .args(["build", "--max-parse-error-rate", "1.0"])
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
        String::from_utf8_lossy(&out.stderr).into_owned(),
    )
}

/// Deterministic xorshift64*: no dependency, same sequence on every platform.
struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }
    fn next(&mut self) -> u64 {
        let mut x = self.0;
        x ^= x >> 12;
        x ^= x << 25;
        x ^= x >> 27;
        self.0 = x;
        x.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }
    fn pick(&mut self, len: usize) -> usize {
        (self.next() % len as u64) as usize
    }
}

/// A nine-file Python/TypeScript/Rust corpus with hubs, an MRO chain, a star
/// barrel, and a whole-module import.
fn fuzz_corpus() -> TempRepo {
    let repo = temp_repo("b1-fuzz");
    write(
        &repo,
        "py/base.py",
        "class Base:\n    def run(self):\n        return 1\n",
    );
    write(
        &repo,
        "py/mid.py",
        "from py.base import Base\n\nclass Mid(Base):\n    pass\n",
    );
    write(
        &repo,
        "py/hub.py",
        "from py.mid import Mid\n\n\ndef hub(value: int) -> int:\n    return value + 1\n\n\ndef other(value: int) -> int:\n    return hub(value) - 1\n",
    );
    write(
        &repo,
        "py/leaf.py",
        "from py.hub import hub\n\n\ndef leaf(value: int) -> int:\n    return hub(value)\n",
    );
    write(&repo, "py/barrel.py", "from py.hub import *\n");
    write(&repo, "py/pkg/__init__.py", "");
    write(&repo, "py/pkg/mod.py", "def deep():\n    return 1\n");
    write(
        &repo,
        "py/rootcaller.py",
        "import py.pkg.mod\n\n\ndef go():\n    return py.pkg.mod.deep()\n",
    );
    write(
        &repo,
        "ts/base.ts",
        "export class Base {\n  run(): number {\n    return 1;\n  }\n}\n",
    );
    write(
        &repo,
        "ts/hub.ts",
        "import { Base } from \"./base\";\n\nexport function hub(value: number): number {\n  return value + 1;\n}\n\nexport class Holder {\n  item: Base = new Base();\n}\n",
    );
    write(
        &repo,
        "ts/leaf.ts",
        "import { hub, Holder } from \"./hub\";\n\nexport function leaf(value: number): number {\n  return hub(value);\n}\n\nexport function use(h: Holder): number {\n  return h.item.run();\n}\n",
    );
    write(
        &repo,
        "rs/base.rs",
        "pub struct Base;\n\nimpl Base {\n    pub fn run(&self) -> i64 {\n        1\n    }\n}\n",
    );
    write(
        &repo,
        "rs/hub.rs",
        "use crate::base::Base;\n\npub fn hub(value: i64) -> i64 {\n    value + 1\n}\n",
    );
    write(
        &repo,
        "rs/leaf.rs",
        "use crate::hub::hub;\n\npub fn leaf(value: i64) -> i64 {\n    hub(value)\n}\n",
    );
    write(
        &repo,
        "rs/lib.rs",
        "pub mod base;\npub mod hub;\npub mod leaf;\n",
    );
    repo
}

/// One mutation per step. The sequence covers every shape the incremental
/// planner must handle: body, signature, return-type, rename, add/delete
/// symbol, add/delete file, MRO/class-field/barrel edits, and a syntax error
/// that is introduced and later fixed.
fn apply_mutation(repo: &Path, step: usize, rng: &mut Rng) {
    match step % 14 {
        0 => {
            // Body edit in a hub (zero propagation expected).
            write(
                repo,
                "py/hub.py",
                &format!(
                    "from py.mid import Mid\n\n\ndef hub(value: int) -> int:\n    # body {step}\n    return value + {}\n\n\ndef other(value: int) -> int:\n    return hub(value) - 1\n",
                    step % 7
                ),
            );
        }
        1 => {
            // Signature edit: a parameter with a default, interface unchanged.
            let extra = step % 3 + 1;
            write(
                repo,
                "py/hub.py",
                &format!(
                    "from py.mid import Mid\n\n\ndef hub(value: int, pad: int = {extra}) -> int:\n    return value + 1\n\n\ndef other(value: int) -> int:\n    return hub(value) - 1\n"
                ),
            );
        }
        2 => {
            // Return-type edit to another class: a real interface change.
            let target = if step.is_multiple_of(2) {
                "Mid"
            } else {
                "Base"
            };
            write(
                repo,
                "py/hub.py",
                &format!(
                    "from py.base import Base\nfrom py.mid import Mid\n\n\ndef hub(value: int) -> {target}:\n    return value + 1\n\n\ndef other(value: int) -> int:\n    return hub(value) - 1\n"
                ),
            );
        }
        3 => {
            // Rename the secondary hub symbol; callers keep their old name.
            let name = if step.is_multiple_of(2) {
                "other"
            } else {
                "renamed"
            };
            write(
                repo,
                "py/hub.py",
                &format!(
                    "from py.mid import Mid\n\n\ndef hub(value: int) -> int:\n    return value + 1\n\n\ndef {name}(value: int) -> int:\n    return hub(value) - 1\n"
                ),
            );
        }
        4 => {
            // Add a symbol to the base class: multi-hop MRO propagation.
            let extra = if step.is_multiple_of(2) {
                "    def extra(self):\n        return 2\n"
            } else {
                ""
            };
            write(
                repo,
                "py/base.py",
                &format!("class Base:\n    def run(self):\n        return 1\n{extra}"),
            );
        }
        5 => {
            // class_fields retarget: the stored receiver type moves.
            let ctor = if step.is_multiple_of(2) {
                "Base"
            } else {
                "Holder"
            };
            write(
                repo,
                "ts/hub.ts",
                &format!(
                    "import {{ Base }} from \"./base\";\n\nexport function hub(value: number): number {{\n  return value + 1;\n}}\n\nexport class Holder {{\n  item: {ctor} = new {ctor}();\n}}\n"
                ),
            );
        }
        6 => {
            // Star barrel: the re-exported surface grows or shrinks.
            let barrel = if step.is_multiple_of(2) {
                "from py.hub import *\nfrom py.mid import *\n"
            } else {
                "from py.hub import *\n"
            };
            write(repo, "py/barrel.py", barrel);
        }
        7 => {
            // Whole-module edit: `import py.pkg.mod` callers must agree.
            let body = if step.is_multiple_of(2) {
                "def deep():\n    return 1\n\n\ndef deeper():\n    return 2\n"
            } else {
                "def deep():\n    return 1\n"
            };
            write(repo, "py/pkg/mod.py", body);
        }
        8 => {
            // Add, then delete, an extra file.
            write(
                repo,
                "py/extra.py",
                &format!(
                    "from py.hub import hub\n\n\ndef extra_{}():\n    return hub(1)\n",
                    step % 5
                ),
            );
        }
        9 => {
            // Delete the file created two steps earlier (if still present).
            let path = repo.join("py/extra.py");
            if path.exists() {
                fs::remove_file(&path).unwrap();
            }
        }
        10 => {
            // Rust signature edit on the shared hub.
            let pad = if step.is_multiple_of(2) {
                "value + 1"
            } else {
                "value + 2"
            };
            write(
                repo,
                "rs/hub.rs",
                &format!(
                    "use crate::base::Base;\n\npub fn hub(value: i64) -> i64 {{\n    {pad}\n}}\n"
                ),
            );
        }
        11 => {
            // TypeScript leaf body edit; then flip a call target by name.
            let callee = "hub";
            write(
                repo,
                "ts/leaf.ts",
                &format!(
                    "import {{ hub, Holder }} from \"./hub\";\n\nexport function leaf(value: number): number {{\n  return {callee}(value) + {};\n}}\n\nexport function use(h: Holder): number {{\n  return h.item.run();\n}}\n",
                    step % 3
                ),
            );
        }
        12 => {
            // Introduce a syntax error (only every other cycle, so it is also
            // fixed at least once).
            if step % 28 == 12 {
                write(repo, "py/leaf.py", "def leaf(:\n    pass\n");
            } else {
                write(
                    repo,
                    "py/leaf.py",
                    "from py.hub import hub\n\n\ndef leaf(value: int) -> int:\n    return hub(value)\n",
                );
            }
        }
        _ => {
            // Restore the syntax-error file and perturb a carried leaf.
            write(
                repo,
                "py/leaf.py",
                &format!(
                    "from py.hub import hub\n\n\ndef leaf(value: int) -> int:\n    return hub(value) + {}\n",
                    rng.pick(4)
                ),
            );
        }
    }
}
