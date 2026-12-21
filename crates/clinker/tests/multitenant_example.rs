//! Verifies every documented command and behavioral invariant of
//! `examples/multitenant` against the current channel workspace contract.
//!
//! `examples/multitenant` demonstrates `channels resolve`, `channels lint`,
//! `channels group members`, `explain --field`, `run --explain`, and real
//! pipeline execution across four variants (base, `--channel globex`,
//! `--channel initech`, and `--group enterprise`). Running all README commands
//! in CI keeps the workspace catalog, manifest targets, `{ value, fixed }`
//! leaves, and structural ops from silently drifting out of sync.

use std::collections::BTreeSet;
use std::path::{Path, PathBuf};
use std::process::{Command, Output};

fn clinker_bin() -> &'static str {
    env!("CARGO_BIN_EXE_clinker")
}

fn example_dir() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .join("../../examples/multitenant")
        .canonicalize()
        .expect("examples/multitenant directory must exist")
}

fn run_cmd(cwd: &Path, args: &[&str]) -> Output {
    let out = Command::new(clinker_bin())
        .args(args)
        .current_dir(cwd)
        .output()
        .unwrap_or_else(|e| panic!("failed to spawn clinker {:?}: {e}", args));
    assert!(
        out.status.success(),
        "command `clinker {}` failed (exit {:?})\nstdout:\n{}\nstderr:\n{}",
        args.join(" "),
        out.status.code(),
        String::from_utf8_lossy(&out.stdout),
        String::from_utf8_lossy(&out.stderr),
    );
    out
}

fn copy_dir_all(src: &Path, dst: &Path) {
    std::fs::create_dir_all(dst).expect("create temp workspace dir");
    for entry in std::fs::read_dir(src).expect("read multitenant dir") {
        let entry = entry.expect("read dir entry");
        let name = entry.file_name();
        if name == "output" || name == ".clinker-attempts" {
            continue;
        }
        let ty = entry.file_type().expect("read file type");
        let src_path = entry.path();
        let dst_path = dst.join(&name);
        if ty.is_dir() {
            copy_dir_all(&src_path, &dst_path);
        } else if ty.is_file() {
            std::fs::copy(&src_path, &dst_path).expect("copy file");
        }
    }
}

#[test]
fn multitenant_readme_resolve_explain_and_lint_commands_succeed() {
    let dir = example_dir();

    // `channels resolve` variants
    let globex_resolve = run_cmd(
        &dir,
        &[
            "channels",
            "resolve",
            "pipeline/order_fulfillment.yaml",
            "--channel",
            "globex",
            "--base-dir",
            ".",
        ],
    );
    let globex_stdout = String::from_utf8_lossy(&globex_resolve.stdout);
    assert!(
        globex_stdout.contains("enterprise (priority 20, derived)"),
        "globex must derive enterprise group:\n{globex_stdout}"
    );
    assert!(
        globex_stdout.contains("fraud_check <- enterprise"),
        "globex must report injected fraud_check node:\n{globex_stdout}"
    );
    assert!(
        globex_stdout.contains("risk.threshold = 0.9")
            && globex_stdout.contains("[ChannelWide] (fixed)"),
        "globex must mark risk.threshold as [ChannelWide] (fixed):\n{globex_stdout}"
    );

    let initech_resolve = run_cmd(
        &dir,
        &[
            "channels",
            "resolve",
            "pipeline/order_fulfillment.yaml",
            "--channel",
            "initech",
            "--base-dir",
            ".",
        ],
    );
    let initech_stdout = String::from_utf8_lossy(&initech_resolve.stdout);
    assert!(
        initech_stdout.contains("risk.threshold = 0.7")
            && initech_stdout.contains("[ChannelPerTarget]"),
        "initech must resolve per-target risk.threshold = 0.7:\n{initech_stdout}"
    );
    let dag_topology = initech_stdout
        .split("=== DAG Topology ===")
        .nth(1)
        .expect("initech resolve output must include DAG Topology");
    assert!(
        !dag_topology.contains("normalize")
            && initech_stdout.contains("DAG nodes: 4")
            && initech_stdout.contains("Transforms: 1"),
        "initech must bypass normalize in the effective DAG:\n{initech_stdout}"
    );

    let enterprise_resolve = run_cmd(
        &dir,
        &[
            "channels",
            "resolve",
            "pipeline/order_fulfillment.yaml",
            "--group",
            "enterprise",
            "--base-dir",
            ".",
        ],
    );
    let enterprise_stdout = String::from_utf8_lossy(&enterprise_resolve.stdout);
    assert!(
        enterprise_stdout.contains("enterprise (priority 20, explicit)"),
        "group resolve must report explicit enterprise:\n{enterprise_stdout}"
    );
    assert!(
        enterprise_stdout.contains("risk.threshold = 0.8"),
        "group resolve must report risk.threshold = 0.8:\n{enterprise_stdout}"
    );

    // Plan-only `--explain` across base and every overlay variant
    for extra in [
        vec![],
        vec!["--channel", "globex"],
        vec!["--channel", "initech"],
        vec!["--group", "enterprise"],
    ] {
        let mut args = vec!["run", "pipeline/order_fulfillment.yaml", "--explain"];
        args.extend(extra);
        args.extend(["--base-dir", "."]);
        run_cmd(&dir, &args);
    }

    // `explain --field` for config and patched schema provenance
    let field_threshold = run_cmd(
        &dir,
        &[
            "explain",
            "pipeline/order_fulfillment.yaml",
            "--field",
            "risk.threshold",
            "--channel",
            "globex",
            "--base-dir",
            ".",
        ],
    );
    let threshold_stdout = String::from_utf8_lossy(&field_threshold.stdout);
    assert!(
        threshold_stdout.contains("Resolved value: 0.9")
            && threshold_stdout.contains("[WON] ChannelWide"),
        "explain --field risk.threshold must show ChannelWide 0.9 winning:\n{threshold_stdout}"
    );

    let field_scale = run_cmd(
        &dir,
        &[
            "explain",
            "pipeline/order_fulfillment.yaml",
            "--field",
            "orders.amount.scale",
            "--channel",
            "globex",
            "--base-dir",
            ".",
        ],
    );
    let scale_stdout = String::from_utf8_lossy(&field_scale.stdout);
    assert!(
        scale_stdout.contains("Resolved value: 2") && scale_stdout.contains("[WON] Channel"),
        "explain --field orders.amount.scale must show Channel 2 winning:\n{scale_stdout}"
    );

    // `channels group members` and `channels lint`
    let members = run_cmd(
        &dir,
        &[
            "channels",
            "group",
            "members",
            "enterprise",
            "--base-dir",
            ".",
        ],
    );
    let members_stdout = String::from_utf8_lossy(&members.stdout);
    assert!(
        members_stdout.contains("globex") && !members_stdout.contains("initech"),
        "enterprise group members must match globex only:\n{members_stdout}"
    );

    let lint = run_cmd(&dir, &["channels", "lint", "--base-dir", "."]);
    let lint_stdout = String::from_utf8_lossy(&lint.stdout);
    assert!(
        lint_stdout.contains("2 (target × overlay) combination(s) across 2 channel(s)"),
        "channels lint must compile both globex and initech:\n{lint_stdout}"
    );
}

#[test]
fn multitenant_run_variants_produce_distinct_documented_outputs() {
    let tmp = tempfile::tempdir().expect("create tempdir");
    let ws = tmp.path().join("multitenant");
    copy_dir_all(&example_dir(), &ws);
    std::fs::create_dir_all(ws.join("output")).expect("create output dir");

    let variants: &[(&str, &[&str])] = &[
        (
            "base",
            &["run", "pipeline/order_fulfillment.yaml", "--base-dir", "."],
        ),
        (
            "globex",
            &[
                "run",
                "pipeline/order_fulfillment.yaml",
                "--channel",
                "globex",
                "--base-dir",
                ".",
            ],
        ),
        (
            "initech",
            &[
                "run",
                "pipeline/order_fulfillment.yaml",
                "--channel",
                "initech",
                "--base-dir",
                ".",
            ],
        ),
        (
            "enterprise",
            &[
                "run",
                "pipeline/order_fulfillment.yaml",
                "--group",
                "enterprise",
                "--base-dir",
                ".",
            ],
        ),
    ];

    let mut outputs = BTreeSet::new();
    let out_csv = ws.join("output/fulfilled.csv");
    for (name, args) in variants {
        if out_csv.exists() {
            std::fs::remove_file(&out_csv).expect("remove previous fulfilled.csv");
        }
        run_cmd(&ws, args);
        let csv = std::fs::read_to_string(&out_csv)
            .unwrap_or_else(|e| panic!("variant {name} must write output/fulfilled.csv: {e}"));
        match *name {
            "base" => {
                assert!(csv.contains("ORD-1003,1005,true"), "{csv}");
                assert!(csv.contains("ORD-1004,2125,true"), "{csv}");
                assert!(csv.contains("ORD-1007,1725,true"), "{csv}");
            }
            "globex" => {
                assert!(
                    csv.contains("ORD-1004,25,false"),
                    "fraud_check must zero ord-1004:\n{csv}"
                );
                assert!(
                    csv.contains("ORD-1006,1875,true"),
                    "0.9 cut (1800) must include ord-1006:\n{csv}"
                );
                assert!(
                    csv.contains("ORD-1007,1725,false"),
                    "0.9 cut (1800) must exclude ord-1007:\n{csv}"
                );
            }
            "initech" => {
                assert!(
                    csv.contains("ord-1001,1525,true"),
                    "bypassed normalize must keep lowercase ids:\n{csv}"
                );
                assert!(
                    csv.contains("ord-1003,1005,false"),
                    "0.7 cut (1400) must exclude ord-1003:\n{csv}"
                );
                assert!(
                    csv.contains("ord-1004,2125,true"),
                    "standard tier must not run fraud_check:\n{csv}"
                );
            }
            "enterprise" => {
                assert!(
                    csv.contains("ORD-1004,25,false"),
                    "enterprise must inject fraud_check:\n{csv}"
                );
                assert!(
                    csv.contains("ORD-1007,1725,true"),
                    "0.8 cut (1600) must include ord-1007:\n{csv}"
                );
            }
            _ => unreachable!(),
        }
        assert!(
            outputs.insert(csv),
            "variant {name} wrote duplicate output/fulfilled.csv"
        );
    }
    assert_eq!(outputs.len(), 4);
}
