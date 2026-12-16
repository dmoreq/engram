use super::*;
use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

#[test]
fn find_bin_falls_back_to_cargo_bin_when_not_on_path() {
    let root = temp_root("judge-find-bin");
    let empty_path = root.join("empty-path");
    make_dir_all(&empty_path).unwrap();
    let cargo_bin = root.join(".cargo/bin/eg-judge");
    make_dir_all(cargo_bin.parent().unwrap()).unwrap();
    write_file(&cargo_bin, b"#!/bin/sh\n").unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mut perms = std::fs::metadata(&cargo_bin).unwrap().permissions();
        perms.set_mode(0o755);
        std::fs::set_permissions(&cargo_bin, perms).unwrap();
    }

    let found = find_bin_with(None, Some(empty_path.as_os_str()), Some(root.as_os_str()));
    assert_eq!(found.as_deref(), Some(cargo_bin.as_path()));
    let found_empty_env = find_bin_with(Some(""), None, Some(root.as_os_str()));
    assert_eq!(found_empty_env.as_deref(), Some(cargo_bin.as_path()));

    remove_tree(&root);
}

#[cfg(unix)]
#[test]
fn session_stdout_over_16kib_does_not_deadlock() {
    use std::os::unix::fs::PermissionsExt;
    let root = temp_root("judge-child-16k");
    let script = root.join("eg-judge");
    let pad = "a".repeat(20 * 1024);
    let body = format!(
        "#!/bin/sh\nwhile IFS= read -r _; do\n  printf '{{\"decision\":\"duplicate\",\"similarity\":0.9,\"pad\":\"{pad}\"}}\\n'\ndone\n"
    );
    write_file(&script, body.as_bytes()).unwrap();
    let mut perms = std::fs::metadata(&script).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(&script, perms).unwrap();

    let models = root.join("models");
    let py_dir = models.join("python-6l");
    make_dir_all(&py_dir).unwrap();
    write_file(py_dir.join("model.safetensors"), b"{}").unwrap();
    write_file(
        models.join("index.json"),
        br#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.52}}}"#,
    )
    .unwrap();

    let mut session = JudgeSession::new(script, Registry::load(&models).unwrap());
    let SendOutcome::Ok(line) =
        session.similarity_outcome("python", "def a(): pass", "def b(): pass")
    else {
        panic!("must not deadlock on >16 KiB stdout line");
    };
    assert!(line.len() > 20 * 1024);
    remove_tree(&root);
}
