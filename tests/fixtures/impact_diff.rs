//! Cross-language positive and negative assertions for `eg impact --diff`.

use std::fs;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::atomic::{AtomicUsize, Ordering};

static SEQ: AtomicUsize = AtomicUsize::new(0);

struct TempDir(PathBuf);

impl Drop for TempDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn temp_repo(name: &str) -> TempDir {
    let n = SEQ.fetch_add(1, Ordering::Relaxed);
    let dir = std::env::temp_dir().join(format!("eg-fx-{name}-{}-{n}", std::process::id()));
    let _ = fs::remove_dir_all(&dir);
    fs::create_dir_all(&dir).unwrap();
    TempDir(dir)
}

fn git(repo: &Path, args: &[&str]) {
    let mut cmd = Command::new("git");
    for key in std::env::vars().map(|(k, _)| k).collect::<Vec<_>>() {
        if key.starts_with("GIT_") {
            cmd.env_remove(key);
        }
    }
    let st = cmd.arg("-C").arg(repo).args(args).status().unwrap();
    assert!(st.success(), "git {args:?} failed");
}

fn write(repo: &Path, rel: &str, body: &str) {
    let p = repo.join(rel);
    fs::create_dir_all(p.parent().unwrap()).unwrap();
    fs::write(p, body).unwrap();
}

fn eg_run(repo: &Path, args: &[&str]) -> (i32, String) {
    let out = Command::new(env!("CARGO_BIN_EXE_eg"))
        .arg("--root")
        .arg(repo)
        .env("ENGRAM_GLOBAL_DIR", repo.join(".test_global"))
        .args(args)
        .output()
        .unwrap();
    (
        out.status.code().unwrap_or(-1),
        String::from_utf8_lossy(&out.stdout).into_owned(),
    )
}

#[test]
fn impact_diff_typescript_signature_change_and_test_filtering() {
    let repo = temp_repo("fx-impact-diff-ts");
    git(&repo.0, &["init", "-q"]);
    git(&repo.0, &["config", "user.email", "t@example.com"]);
    git(&repo.0, &["config", "user.name", "T"]);

    write(
        &repo.0,
        "math.ts",
        "export function add(a: number, b: number): number {\n  return a + b;\n}\n",
    );
    write(
        &repo.0,
        "math.test.ts",
        "import { add } from './math';\n\nexport function testAdd() {\n  return add(1, 2);\n}\n\nexport function testUnrelated() {\n  return 42;\n}\n",
    );
    git(&repo.0, &["add", "."]);
    git(&repo.0, &["commit", "-q", "-m", "init"]);

    assert_eq!(eg_run(&repo.0, &["build"]).0, 0);

    write(
        &repo.0,
        "math.ts",
        "export function add(a: number, b: number, c: number): number {\n  return a + b + c;\n}\n",
    );

    let (code, stdout) = eg_run(&repo.0, &["impact", "--diff"]);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("math.add [signature-changed]"), "{stdout}");
    assert!(
        stdout.contains("math.test.ts:3 math.test.testAdd (hop 1)"),
        "{stdout}"
    );
    assert!(!stdout.contains("testUnrelated"), "{stdout}");
}

#[test]
fn impact_diff_rust_body_only_and_test_filtering() {
    let repo = temp_repo("fx-impact-diff-rs");
    git(&repo.0, &["init", "-q"]);
    git(&repo.0, &["config", "user.email", "t@example.com"]);
    git(&repo.0, &["config", "user.name", "T"]);

    write(
        &repo.0,
        "lib.rs",
        "pub fn calc(x: i32) -> i32 {\n    x + 1\n}\n\n#[cfg(test)]\nmod tests {\n    use super::calc;\n    #[test]\n    fn test_calc() {\n        assert_eq!(calc(1), 2);\n    }\n    #[test]\n    fn test_other() {\n        assert_eq!(1, 1);\n    }\n}\n",
    );
    git(&repo.0, &["add", "."]);
    git(&repo.0, &["commit", "-q", "-m", "init"]);

    assert_eq!(eg_run(&repo.0, &["build"]).0, 0);

    write(
        &repo.0,
        "lib.rs",
        "pub fn calc(x: i32) -> i32 {\n    x + 2\n}\n\n#[cfg(test)]\nmod tests {\n    use super::calc;\n    #[test]\n    fn test_calc() {\n        assert_eq!(calc(1), 2);\n    }\n    #[test]\n    fn test_other() {\n        assert_eq!(1, 1);\n    }\n}\n",
    );

    let (code, stdout) = eg_run(&repo.0, &["impact", "--diff"]);
    assert_eq!(code, 0, "{stdout}");
    assert!(stdout.contains("lib.calc [body-only]"), "{stdout}");
    assert!(
        stdout.contains("lib.rs:9 tests.test_calc (hop 1)"),
        "{stdout}"
    );
    assert!(!stdout.contains("test_other"), "{stdout}");
}

#[test]
fn callback_aliases_follow_imports_across_incremental_builds() {
    use engram::extract::fingerprint::AST_FLAG_CALLBACK_REF;

    let repo = temp_repo("callback-imports");
    git(&repo.0, &["init", "-q"]);
    for rel in ["first.py", "second.py"] {
        write(&repo.0, rel, "def handler(): pass\n");
    }
    let flagged = |force| {
        engram::build::run_build(Some(&repo.0), force, 0.0).unwrap();
        let db = rusqlite::Connection::open(repo.0.join(".engram/index.db")).unwrap();
        let mut statement = db
            .prepare("SELECT qualname FROM symbols WHERE ast_flags & ?1 != 0 ORDER BY qualname")
            .unwrap();
        statement
            .query_map([AST_FLAG_CALLBACK_REF], |row| row.get::<_, String>(0))
            .unwrap()
            .collect::<Result<Vec<_>, _>>()
            .unwrap()
    };
    write(
        &repo.0,
        "main.py",
        "from first import handler\nregister(handler)\n",
    );
    assert_eq!(flagged(false), ["first.handler"]);
    write(
        &repo.0,
        "main.py",
        "from second import handler as cb\nhandlers = {'value': cb}\n",
    );
    assert_eq!(flagged(false), ["second.handler"]);
    assert_eq!(flagged(true), ["second.handler"]);
    write(
        &repo.0,
        "main.py",
        "def setup(handler):\n    register(handler)\n",
    );
    assert!(flagged(false).is_empty());
}
