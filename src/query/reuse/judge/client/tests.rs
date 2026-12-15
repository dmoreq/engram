use super::*;
use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};
use std::os::unix::fs::PermissionsExt;

fn make_exec(path: &Path, body: &str) {
    write_file(path, body.as_bytes()).unwrap();
    let mut perms = std::fs::metadata(path).unwrap().permissions();
    perms.set_mode(0o755);
    std::fs::set_permissions(path, perms).unwrap();
}

fn test_registry(root: &Path) -> Registry {
    let models = root.join("models");
    let py = models.join("python-6l");
    make_dir_all(&py).unwrap();
    write_file(py.join("model.safetensors"), b"{}").unwrap();
    write_file(
        models.join("index.json"),
        br#"{"schema":1,"default":"python","languages":{"python":{"dir":"python-6l","threshold":0.52}}}"#,
    )
    .unwrap();
    Registry::load(&models).unwrap()
}

#[test]
fn broken_pipe_respawns_once_and_double_death_degrades() {
    let root = temp_root("judge-respawn");
    let reg = test_registry(&root);
    let count_file = root.join("count");
    let bin = root.join("eg-judge");
    make_exec(
        &bin,
        &format!(
            "#!/bin/sh\necho x >> '{}'\nn=$(wc -l < '{}')\nif [ \"$n\" -eq 1 ]; then exit 1; fi\nwhile IFS= read -r _; do printf '%s\\n' '{{\"decision\":\"duplicate\",\"similarity\":0.8}}'; done\n",
            count_file.display(),
            count_file.display()
        ),
    );
    let mut sess = JudgeSession::new(bin.clone(), reg.clone());
    let out = sess.similarity_outcome("python", "def a(): pass", "def b(): pass");
    assert!(matches!(out, SendOutcome::Ok(_)));
    assert_eq!(
        std::fs::read_to_string(&count_file)
            .unwrap()
            .lines()
            .count(),
        2
    );

    make_exec(&bin, "#!/bin/sh\nexit 1\n");
    let mut dead = JudgeSession::new(bin, reg);
    assert!(matches!(
        dead.similarity_outcome("python", "def a(): pass", "def b(): pass"),
        SendOutcome::Failed
    ));
    remove_tree(&root);
}

#[test]
fn unsolicited_stdout_desync_and_oversized_stdout_are_rejected() {
    let root = temp_root("judge-desync");
    let reg = test_registry(&root);
    let bin = root.join("eg-judge");
    let ready = root.join("ready");
    make_exec(
        &bin,
        &format!(
            "#!/bin/sh\nprintf '{{\"unsolicited\":true}}\\n'\ntouch '{}'\nsleep 2\n",
            ready.display()
        ),
    );
    let mut sess = JudgeSession::new(bin.clone(), reg.clone());
    sess.process = ServeProcess::spawn(&bin, &reg, None);
    for _ in 0..100 {
        if ready.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(10));
    }
    std::thread::sleep(Duration::from_millis(150));
    let proc = sess.process.as_mut().unwrap();
    assert!(proc.request(b"{}\n", Duration::from_millis(200)).is_none());
    assert!(proc.force_kill);
    sess.process.take();

    make_exec(
        &bin,
        "#!/bin/sh\nwhile IFS= read -r _; do head -c 270000 /dev/zero | tr '\\0' 'a'; printf '\\n'; done\n",
    );
    let mut over = JudgeSession::new(bin, reg);
    assert!(matches!(
        over.similarity_outcome("python", "def a(): pass", "def b(): pass"),
        SendOutcome::Failed
    ));
    remove_tree(&root);
}

#[test]
fn extra_unsolicited_lines_do_not_deadlock_shutdown() {
    let root = temp_root("judge-desync-multi");
    let reg = test_registry(&root);
    let bin = root.join("eg-judge");
    let ready = root.join("ready");
    make_exec(
        &bin,
        &format!(
            "#!/bin/sh\nprintf '{{\"a\":1}}\\n{{\"b\":2}}\\n{{\"c\":3}}\\n'\ntouch '{}'\nsleep 60\n",
            ready.display()
        ),
    );
    let mut sess = JudgeSession::new(bin.clone(), reg.clone());
    sess.process = ServeProcess::spawn(&bin, &reg, None);
    for _ in 0..200 {
        if ready.exists() {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    std::thread::sleep(Duration::from_millis(50));
    let proc = sess.process.as_mut().unwrap();
    assert!(proc.request(b"{}\n", Duration::from_millis(200)).is_none());
    assert!(proc.force_kill);
    let (done_tx, done_rx) = std::sync::mpsc::channel();
    let dropper = std::thread::spawn(move || {
        sess.process.take();
        let _ = done_tx.send(());
    });
    assert!(
        done_rx.recv_timeout(Duration::from_secs(10)).is_ok(),
        "dropping a desynced session must not deadlock on a full stdout channel"
    );
    dropper.join().unwrap();
    remove_tree(&root);
}

#[test]
fn large_write_to_sleeping_child_and_reap_if_idle_do_not_deadlock() {
    let root = temp_root("judge-sleep");
    let reg = test_registry(&root);
    let bin = root.join("eg-judge");
    make_exec(&bin, "#!/bin/sh\nsleep 60\n");
    let mut sess = JudgeSession::new(bin, reg);
    let big = "a".repeat(64 * 1024);
    sess.process = ServeProcess::spawn(&sess.binary, &sess.registry, None);
    let proc = sess.process.as_mut().unwrap();
    assert!(proc
        .request(big.as_bytes(), Duration::from_millis(50))
        .is_none());
    assert!(proc.force_kill);
    sess.last_used = Instant::now() - Duration::from_secs(600);
    sess.reap_if_idle(Duration::from_secs(300));
    assert!(sess.process.is_none());
    remove_tree(&root);
}
