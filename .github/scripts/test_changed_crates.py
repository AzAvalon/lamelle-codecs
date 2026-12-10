"""Tests of changed_crates.py (`make rules`)."""

import tempfile
import unittest
from pathlib import Path

from changed_crates import bench_touched, changed_paths, fuzz_targets, touched

EVERY = ["lamelle-jpeg", "lamelle-zstd"]


class Touched(unittest.TestCase):
    def test_one_crate(self) -> None:
        self.assertEqual(touched(["crates/lamelle-zstd/src/lib.rs"], EVERY), ["lamelle-zstd"])

    def test_two_crates(self) -> None:
        paths = ["crates/lamelle-zstd/src/lib.rs", "crates/lamelle-jpeg/tests/a.rs"]
        self.assertEqual(touched(paths, EVERY), EVERY)

    def test_workspace_files_test_every_crate(self) -> None:
        for path in ["Cargo.lock", "Cargo.toml", "Makefile", "rust-toolchain.toml",
                     ".github/workflows/ci.yml", ".cargo/config.toml", ".config/nextest.toml",
                     "tools/wasi-run.mjs"]:
            with self.subTest(path=path):
                self.assertEqual(touched(["crates/lamelle-zstd/src/lib.rs", path], EVERY), EVERY)

    def test_documentation_and_bench_test_nothing(self) -> None:
        paths = ["README.md", "BENCH.md", "bench/src/main.rs", "licenses/x.txt",
                 ".github/workflows/bench.yml", ".github/ISSUE_TEMPLATE/bug_report.yml"]
        self.assertEqual(touched(paths, EVERY), [])

    def test_a_crate_s_readme_tests_it(self) -> None:
        # the crate documentation includes it, with its doc tests
        self.assertEqual(touched(["crates/lamelle-jpeg/README.md"], EVERY), ["lamelle-jpeg"])

    def test_a_deleted_crate_tests_every_crate(self) -> None:
        self.assertEqual(touched(["crates/old/src/lib.rs"], EVERY), EVERY)


class Base(unittest.TestCase):
    def test_an_option_is_refused(self) -> None:
        for base in ["--output=/tmp/x", "-p", "a b", ""]:
            with self.subTest(base=base), self.assertRaises(SystemExit):
                changed_paths(base)


class Bench(unittest.TestCase):
    def test_bench_files_or_crates(self) -> None:
        self.assertTrue(bench_touched(["bench/src/main.rs"], []))
        self.assertTrue(bench_touched(["crates/a/src/lib.rs"], ["a"]))
        self.assertFalse(bench_touched(["README.md"], []))


class Fuzz(unittest.TestCase):
    def test_bins_of_each_crate(self) -> None:
        with tempfile.TemporaryDirectory() as d:
            fuzz = Path(d, "crates", "a", "fuzz")
            fuzz.mkdir(parents=True)
            fuzz.joinpath("Cargo.toml").write_text(
                '[package]\nname = "a-fuzz"\n\n[[bin]]\nname = "decode"\npath = "x.rs"\n'
                '\n[[bin]]\nname = "header"\npath = "y.rs"\n'
            )
            Path(d, "crates", "b").mkdir()
            self.assertEqual(
                fuzz_targets(Path(d), ["a", "b"]),
                [{"crate": "a", "target": "decode"}, {"crate": "a", "target": "header"}],
            )


if __name__ == "__main__":
    unittest.main()
