//! The fuzz targets' seeds and past failures (fuzz/seeds, fuzz/regressions) through the `decode`
//! and `region` entry points, as the fuzzer runs them, and the fixtures with every mode byte.
#![cfg(feature = "fuzzing")]
#![allow(clippy::unwrap_used)]

use std::path::PathBuf;

fn inputs(dir: &str) -> Vec<Vec<u8>> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(dir);
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };
    entries
        .map(|entry| entry.unwrap().path())
        .filter(|path| {
            path.is_file()
                && !path
                    .extension()
                    .is_some_and(|ext| ext == "py" || ext == "tsv")
        })
        .map(|path| std::fs::read(path).unwrap())
        .collect()
}

#[test]
fn seeds_and_regressions() {
    for dir in [
        "fuzz/seeds/decode",
        "fuzz/regressions/decode",
        "fuzz/regressions/differential",
    ] {
        for input in inputs(dir) {
            lamelle_jxr::fuzzing::decode(&input);
        }
    }
    for dir in ["fuzz/seeds/region", "fuzz/regressions/region"] {
        for input in inputs(dir) {
            lamelle_jxr::fuzzing::region(&input);
        }
    }
}

#[test]
fn fixtures_with_every_mode() {
    let reduced = cfg!(miri) || std::env::var_os("LAMELLE_TEST_REDUCED").is_some();
    for (index, data) in inputs("tests/data").into_iter().enumerate() {
        if reduced && index % 4 != 0 {
            continue;
        }
        for mode in 0..20_u8 {
            let mut input = vec![mode];
            input.extend_from_slice(&data);
            lamelle_jxr::fuzzing::decode(&input);
        }
    }
}
