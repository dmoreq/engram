use super::*;

fn repo_root() -> &'static std::path::Path {
    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
}

#[test]
fn hash_budget_returns_unknown_instead_of_stale() {
    let root = repo_root();
    let size = std::fs::metadata(root.join("Cargo.toml")).unwrap().len() as i64;
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE files (path TEXT, mtime INTEGER, size INTEGER, content_hash INTEGER);",
    )
    .unwrap();
    conn.execute("INSERT INTO files VALUES ('Cargo.toml', 0, ?1, 0)", [size])
        .unwrap();
    let ctx = QueryCtx { conn: &conn, root };
    let mut checker = Checker::new(&ctx, None).unwrap();
    checker.remaining_bytes = 0;
    let result = checker.check("Cargo.toml").unwrap();
    assert_eq!(result.state, Freshness::Unknown);
    assert_eq!(result.reason, Some(UnknownReason::HashBudget));
}

#[test]
fn missing_files_row_but_existing_file_is_new_file() {
    let root = repo_root();
    let conn = rusqlite::Connection::open_in_memory().unwrap();
    conn.execute_batch(
        "CREATE TABLE files (path TEXT, mtime INTEGER, size INTEGER, content_hash INTEGER);",
    )
    .unwrap();
    let ctx = QueryCtx { conn: &conn, root };
    let mut checker = Checker::new(&ctx, None).unwrap();
    let result = checker.check("Cargo.toml").unwrap();
    assert_eq!(result.state, Freshness::Unknown);
    assert_eq!(result.reason, Some(UnknownReason::NewFile));
}
