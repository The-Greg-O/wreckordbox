//! ADR 0009 guard: the Library service (`wreckordbox-service`) must never
//! depend on `wreckordbox-lookup` or any HTTP/network crate, directly or
//! indirectly.
#![allow(
    clippy::pedantic,
    clippy::unwrap_used,
    clippy::expect_used,
    clippy::panic
)]

use std::collections::{BTreeMap, BTreeSet};
use std::path::Path;

fn transitive_deps(root: &str) -> BTreeSet<String> {
    let lock_path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../Cargo.lock");
    let lock = std::fs::read_to_string(&lock_path)
        .unwrap_or_else(|e| panic!("cannot read {}: {e}", lock_path.display()));
    let mut packages: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for block in lock.split("[[package]]").skip(1) {
        let mut name = String::new();
        let mut deps = Vec::new();
        let mut in_deps = false;
        for line in block.lines() {
            let line = line.trim();
            if let Some(value) = line.strip_prefix("name = ") {
                name = value.trim_matches('"').to_owned();
            } else if line.starts_with("dependencies = [") {
                in_deps = true;
            } else if in_deps && line.starts_with(']') {
                in_deps = false;
            } else if in_deps {
                let dep = line.trim_matches(|c| c == '"' || c == ',');
                if let Some(pkg) = dep.split(' ').next() {
                    deps.push(pkg.to_owned());
                }
            }
        }
        packages.entry(name).or_default().extend(deps);
    }

    let mut seen = BTreeSet::new();
    let mut todo = vec![root.to_owned()];
    while let Some(pkg) = todo.pop() {
        if !seen.insert(pkg.clone()) {
            continue;
        }
        if let Some(deps) = packages.get(&pkg) {
            todo.extend(deps.iter().cloned());
        }
    }
    seen
}

#[test]
fn library_service_does_not_depend_on_wreckordbox_lookup_or_http_crates() {
    let deps = transitive_deps("wreckordbox-service");
    assert!(
        !deps.is_empty(),
        "wreckordbox-service should be present in Cargo.lock"
    );
    assert!(
        !deps.contains("wreckordbox-lookup"),
        "ADR 0009 violation: wreckordbox-service must never depend on wreckordbox-lookup"
    );

    const FORBIDDEN: &[&str] = &[
        "reqwest",
        "ureq",
        "hyper",
        "hyper-util",
        "h2",
        "http-body",
        "curl",
        "curl-sys",
        "isahc",
        "attohttpc",
        "surf",
        "rustls",
        "native-tls",
        "tokio-rustls",
        "tungstenite",
        "trust-dns-resolver",
        "hickory-resolver",
        "async-std",
    ];
    let found: Vec<&str> = FORBIDDEN
        .iter()
        .copied()
        .filter(|name| deps.contains(*name))
        .collect();
    assert!(
        found.is_empty(),
        "ADR 0009 violation: wreckordbox-service reached network crates: {found:?}"
    );
}
