use super::*;
use crate::db::test_support::{make_dir_all, remove_tree, temp_root, write_file};

fn poison_judge(shared: &Arc<WorkerShared>) {
    let judge = Arc::clone(&shared.judge);
    let _ = std::thread::spawn(move || {
        let _guard = judge.lock().unwrap();
        panic!("simulated judge panic");
    })
    .join();
    assert!(shared.judge.is_poisoned());
}

fn shared_with(pending: Option<PathBuf>) -> Arc<WorkerShared> {
    Arc::new(WorkerShared {
        stop: AtomicBool::new(false),
        pause: AtomicBool::new(false),
        pass_active: AtomicBool::new(false),
        reset_requested: AtomicBool::new(false),
        pending_root: Mutex::new(pending),
        cvar: Condvar::new(),
        judge: Arc::new(Mutex::new(None)),
    })
}

#[test]
fn pause_guard_waits_for_an_in_flight_pass_claim() {
    let shared = shared_with(Some(PathBuf::from("repo")));
    let (root, claim) = claim_pending_pass(&shared).expect("claim");
    assert_eq!(root, PathBuf::from("repo"));
    assert!(
        shared.pass_active.load(Ordering::Acquire),
        "claiming a root must raise pass_active in the same critical section"
    );

    let released = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let pause = scope.spawn(|| {
            let _guard = begin_pause(&shared);
            released.store(true, Ordering::Release);
        });
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            !released.load(Ordering::Acquire),
            "pause_guard returned while an embed pass was still in flight"
        );
        drop(claim);
        pause.join().unwrap();
    });
    assert!(released.load(Ordering::Acquire));
}

#[test]
fn worker_recovers_cleanly_from_poisoned_judge_mutex() {
    let root = temp_root("bg-embed-poison");
    write_file(root.join("a.py"), b"def alpha(x):\n    return x + 1\n").unwrap();
    crate::build::run_build(Some(&root), false, 0.05).unwrap();
    let models = root.join("models");
    make_dir_all(models.join("py-6l")).unwrap();
    write_file(models.join("py-6l/model.safetensors"), b"{}").unwrap();
    write_file(
        models.join("index.json"),
        br#"{"schema":1,"languages":{"python":{"dir":"py-6l","threshold":0.52}}}"#,
    )
    .unwrap();
    let reg = judge::registry::Registry::load(&models).unwrap();

    let worker = BgEmbedWorker::new();
    poison_judge(&worker.shared);
    worker.reap_idle_judge();

    let exec = worker.execute_tool(&crate::cli::Cmd::Stats { path: None }, &root, true, true);
    assert_eq!(exec.exit_code, 0);

    poison_judge(&worker.shared);
    let mut guard = worker
        .shared
        .judge
        .lock()
        .unwrap_or_else(|e| e.into_inner());
    *guard = Some(JudgeSession::new(reg));
    let sess = guard.as_mut().unwrap();
    let res = populate_missing_embeddings_from_root(&root, sess, None, None);
    assert_eq!(res.status, LazyEmbedStatus::Completed);
    assert!(res.built_at.is_some());
    assert!(!res.reg_stamp.is_empty());
    drop(guard);
    poison_judge(&worker.shared);
    worker.reset_judge();
    assert!(worker
        .shared
        .judge
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_none());
    remove_tree(&root);
}
