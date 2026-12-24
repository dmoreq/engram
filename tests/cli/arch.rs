use crate::common::{build, eg, temp_repo, write};

#[test]
fn arch_contracted_scc_and_facade_negative_control() {
    let repo = temp_repo("arch-scc-cli");
    write(&repo, "src/lib.rs", "pub mod alpha;\npub mod beta;\n");
    write(
        &repo,
        "src/alpha.rs",
        "pub mod sub;\npub fn entry() { sub::helper(); }\npub fn from_beta() {}\n",
    );
    write(
        &repo,
        "src/alpha/sub.rs",
        "use crate::beta;\npub fn helper() { beta::work(); }\n",
    );
    write(
        &repo,
        "src/beta.rs",
        "use crate::alpha;\npub fn work() { alpha::from_beta(); }\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    let out = eg(&repo)
        .args(["arch", "--focus", "cycles"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let txt = String::from_utf8_lossy(&out.stdout);
    assert!(txt.contains("src/alpha, src/beta"), "{txt}");
    assert!(txt.contains("break:"), "{txt}");

    let repo2 = temp_repo("arch-no-scc-cli");
    write(
        &repo2,
        "pkg/__init__.py",
        "from .a import f\ndef g():\n    return f()\n",
    );
    write(
        &repo2,
        "pkg/a.py",
        "from . import g\ndef f():\n    return 1\n",
    );
    let (code2, stdout2, stderr2) = build(&repo2);
    assert_eq!(code2, 0, "{stdout2}{stderr2}");
    let out2 = eg(&repo2)
        .args(["arch", "--focus", "cycles"])
        .output()
        .unwrap();
    assert_eq!(out2.status.code(), Some(0));
    let txt2 = String::from_utf8_lossy(&out2.stdout);
    assert!(txt2.contains("0 cycles"), "{txt2}");
}

#[test]
fn arch_slim_callback_veto_and_context_hops2_bridge() {
    let repo = temp_repo("arch-slim-cli");
    write(
        &repo,
        "app.py",
        "def core(x):\n    if x > 0 and x < 10:\n        return x + 1\n    return 0\n\ndef wrap(x):\n    return core(x)\n\ndef run_all(fn_arg):\n    return fn_arg(1)\n\ndef cb_target(v):\n    return v + 2\n\ndef entry():\n    a = wrap(3)\n    b = run_all(cb_target)\n    return a + b\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    let out = eg(&repo)
        .args(["arch", "--focus", "slim"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let txt = String::from_utf8_lossy(&out.stdout);
    assert!(txt.contains("app.wrap"), "{txt}");
    assert!(
        !txt.contains("cb_target"),
        "callback must be vetoed:\n{txt}"
    );

    let ctx_out = eg(&repo)
        .args(["context", "wrap", "run_all", "--hops", "2"])
        .output()
        .unwrap();
    assert_eq!(ctx_out.status.code(), Some(0));
    let ctx_txt = String::from_utf8_lossy(&ctx_out.stdout);
    assert!(ctx_txt.contains("<- app.entry ->"), "{ctx_txt}");
}

#[test]
fn arch_slim_feature_envy_parent_facade_and_stable_hub_suppression() {
    let repo = temp_repo("arch-slim-fe-guard");
    write(
        &repo,
        "src/lib.rs",
        "pub mod views;\npub mod util;\npub mod app;\npub mod target;\n",
    );
    write(
        &repo,
        "src/views.rs",
        "pub mod child;\npub fn k1() -> i32 { 1 }\npub fn k2() -> i32 { 2 }\npub fn k3() -> i32 { 3 }\n",
    );
    write(
        &repo,
        "src/views/child.rs",
        "use crate::views;\npub fn draw() -> i32 { views::k1() + views::k2() + views::k3() }\n",
    );
    write(
        &repo,
        "src/target.rs",
        "pub fn t1() -> i32 { 1 }\npub fn t2() -> i32 { 2 }\npub fn t3() -> i32 { 3 }\npub fn t4() -> i32 { 4 }\n",
    );
    write(
        &repo,
        "src/app.rs",
        "use crate::target;\npub fn envious() -> i32 { target::t1() + target::t2() + target::t3() + target::t4() }\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    let out = eg(&repo)
        .args(["arch", "--focus", "slim"])
        .output()
        .unwrap();
    assert_eq!(out.status.code(), Some(0));
    let txt = String::from_utf8_lossy(&out.stdout);
    assert!(txt.contains("envious"), "true feature-envy missing:\n{txt}");
    assert!(
        !txt.contains("views.child.draw"),
        "parent facade calls must be suppressed:\n{txt}"
    );
}

#[test]
fn arch_v23_visibility_assets_static_hotspots_and_largest_files() {
    let repo = temp_repo("arch-v23-precision");
    write(
        &repo,
        "src/lib.rs",
        "pub mod ports;\npub mod internal;\npub mod hub;\n",
    );
    write(
        &repo,
        "src/ports.rs",
        "pub trait PublicExt { fn ext(&self) -> i32; }\n",
    );
    write(
        &repo,
        "src/internal.rs",
        "pub(crate) trait CrateOnly { fn run(&self) -> i32; }\nstruct ImplA;\nimpl CrateOnly for ImplA { fn run(&self) -> i32 { 1 } }\n",
    );
    write(
        &repo,
        "src/hub.rs",
        "pub fn eval(x: i32, y: i32) -> i32 {\n    if x > 0 && y > 0 { return x + y; }\n    if x < 0 { return -x; }\n    match y { 1 => 10, _ => 0 }\n}\n",
    );
    for i in 1..=4 {
        write(
            &repo,
            &format!("src/c{i}.rs"),
            "use crate::hub;\npub fn f() -> i32 { hub::eval(1, 1) }\n",
        );
    }
    write(
        &repo,
        "examples/demo.rs",
        "fn demo_only() -> i32 { crate::hub::eval(1, 2) }\n",
    );
    write(
        &repo,
        "assets/logo.svg",
        "<svg><defs><linearGradient id=\"g1\"/></defs><use href=\"#g1\"/></svg>\n",
    );
    let mut big = String::new();
    for i in 0..310 {
        big.push_str(&format!("pub fn big_{i}() -> i32 {{ {i} }}\n"));
    }
    write(&repo, "src/big_mod.rs", &big);

    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");

    let slim_out = eg(&repo)
        .args(["arch", "--focus", "slim"])
        .output()
        .unwrap();
    assert_eq!(slim_out.status.code(), Some(0));
    let slim_txt = String::from_utf8_lossy(&slim_out.stdout);
    assert!(
        !slim_txt.contains("PublicExt"),
        "pub trait must not be flagged single-impl:\n{slim_txt}"
    );
    assert!(
        slim_txt.contains("CrateOnly"),
        "pub(crate) 1-impl trait must be flagged single-impl:\n{slim_txt}"
    );
    assert!(
        slim_txt.contains("largest files") && slim_txt.contains("src/big_mod.rs"),
        "largest files god-module section missing:\n{slim_txt}"
    );
    assert!(
        !slim_txt.contains("examples/demo.rs") && !slim_txt.contains("logo.svg"),
        "examples and svg assets must be excluded:\n{slim_txt}"
    );

    let dr_out = eg(&repo)
        .args(["arch", "--focus", "drspaces"])
        .output()
        .unwrap();
    assert_eq!(dr_out.status.code(), Some(0));
    let dr_txt = String::from_utf8_lossy(&dr_out.stdout);
    assert!(
        dr_txt.contains("crossing hotspots") && dr_txt.contains("src/hub.rs"),
        "static fallback crossing hotspot missing:\n{dr_txt}"
    );

    // Intra-package cycle surfaced automatically when --path scopes inside one package
    let pkg_repo = temp_repo("arch-v23-intra-pkg");
    write(
        &pkg_repo,
        "pkg/a.ts",
        "import { b } from './b';\nexport function a(): number { return b(); }\nexport function aLeaf(): number { return 1; }\n",
    );
    write(
        &pkg_repo,
        "pkg/b.ts",
        "import { aLeaf } from './a';\nexport function b(): number { return aLeaf(); }\n",
    );
    let (bc, bo, be) = build(&pkg_repo);
    assert_eq!(bc, 0, "{bo}{be}");
    let cyc = eg(&pkg_repo)
        .args(["arch", "--focus", "cycles", "--path", "pkg"])
        .output()
        .unwrap();
    assert_eq!(cyc.status.code(), Some(0));
    let cyc_txt = String::from_utf8_lossy(&cyc.stdout);
    assert!(
        cyc_txt.contains("pkg/a.ts, pkg/b.ts"),
        "intra-package cycle should auto-fallback to file level under --path:\n{cyc_txt}"
    );
}

#[test]
fn arch_file_cycle_preview_prioritizes_scoped_reciprocal_edges() {
    let repo = temp_repo("arch-file-cycle-preview");
    for i in 0..7 {
        let next = if i == 6 {
            "zone/y".to_string()
        } else {
            format!("a{}", i + 1)
        };
        write(
            &repo,
            &format!("src/a{i}.ts"),
            &format!("import {{ g as next }} from './{next}';\nexport function g() {{ return next(); }}\n"),
        );
    }
    write(
        &repo,
        "src/zone/y.ts",
        "import { f } from './z';\nexport function g() { return f(); }\n",
    );
    write(
        &repo,
        "src/zone/z.ts",
        "import { g } from './y';\nimport { g as back } from '../a0';\nexport function f() { return g() + back(); }\n",
    );
    let (code, stdout, stderr) = build(&repo);
    assert_eq!(code, 0, "{stdout}{stderr}");
    let preview = |scope: &str| {
        let out = eg(&repo)
            .args([
                "arch", "--focus", "cycles", "--level", "file", "--path", scope,
            ])
            .output()
            .unwrap();
        assert!(out.status.success(), "{out:?}");
        String::from_utf8(out.stdout).unwrap()
    };
    let dir = preview("src/zone/");
    assert!(dir.contains("SCC(size=9,"), "{dir}");
    assert!(dir.contains("[src/zone/y.ts, src/zone/z.ts,"), "{dir}");
    let file = preview("src/zone/z.ts");
    assert!(file.contains("[src/zone/z.ts, src/zone/y.ts,"), "{file}");
    assert!(file.contains("src/a0.ts"), "{file}");
    assert!(!file.contains(", ...]"), "{file}");
    let unscoped_out = eg(&repo)
        .args(["arch", "--focus", "cycles", "--level", "file"])
        .output()
        .unwrap();
    assert!(unscoped_out.status.success(), "{unscoped_out:?}");
    let unscoped_stdout = String::from_utf8(unscoped_out.stdout).unwrap();
    assert!(unscoped_stdout.contains("SCC(size=9,"), "{unscoped_stdout}");
    assert!(
        unscoped_stdout.contains(", ... (+3 more; pass --path <dir>)]"),
        "{unscoped_stdout}"
    );
    let all_out = eg(&repo)
        .args([
            "arch",
            "--focus",
            "all",
            "--level",
            "file",
            "--path",
            "src/zone/z.ts",
        ])
        .output()
        .unwrap();
    assert!(all_out.status.success(), "{all_out:?}");
    let all_stdout = String::from_utf8(all_out.stdout).unwrap();
    assert!(
        all_stdout.contains("[src/zone/z.ts, src/zone/y.ts,"),
        "{all_stdout}"
    );
    assert!(all_stdout.contains(", ...]"), "{all_stdout}");
}
