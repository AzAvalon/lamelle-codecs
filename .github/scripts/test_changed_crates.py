"""Tests of changed_crates.py (`make rules`)."""

import tempfile
import unittest
from pathlib import Path

from changed_crates import (
    audit_touched,
    bench_touched,
    changed_paths,
    fuzz_targets,
    lock_changes,
    manifest_changes,
    tool_changes,
    touched,
)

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
                 ".github/workflows/bench.yml", ".github/workflows/nightly.yml",
                 ".github/ISSUE_TEMPLATE/bug_report.yml"]
        self.assertEqual(touched(paths, EVERY), [])

    def test_a_crate_s_readme_tests_it(self) -> None:
        # the crate documentation includes it, with its doc tests
        self.assertEqual(touched(["crates/lamelle-jpeg/README.md"], EVERY), ["lamelle-jpeg"])

    def test_a_deleted_crate_tests_every_crate(self) -> None:
        self.assertEqual(touched(["crates/old/src/lib.rs"], EVERY), EVERY)


    def test_a_workspace_file_resolved_to_some_crates(self) -> None:
        resolve = {"Cargo.lock": {"lamelle-zstd"}, "deny-me": None}.get
        self.assertEqual(touched(["Cargo.lock"], EVERY, resolve), ["lamelle-zstd"])
        self.assertEqual(touched(["Cargo.lock", "Makefile"], EVERY, resolve), EVERY)

    def test_deny_toml_tests_nothing(self) -> None:
        self.assertEqual(touched(["deny.toml"], EVERY), [])


def lock(*packages: str) -> str:
    return "version = 4\n" + "".join(f"\n[[package]]\n{p}\n" for p in packages)


JPEG = 'name = "lamelle-jpeg"\nversion = "0.1.0"\ndependencies = ["gcd"]'
ZSTD = 'name = "lamelle-zstd"\nversion = "0.1.0"\ndependencies = ["zstd"]'
GCD = 'name = "gcd"\nversion = "2.3.0"\nsource = "registry+x"'
ZSTD_C = 'name = "zstd"\nversion = "0.14.5"\nsource = "registry+x"'


class Lock(unittest.TestCase):
    def test_a_new_crate_and_its_dependencies_leave_the_others(self) -> None:
        self.assertEqual(lock_changes(lock(JPEG, GCD), lock(JPEG, GCD, ZSTD, ZSTD_C)),
                         {"lamelle-zstd"})

    def test_a_shared_dependency_bump_tests_its_users(self) -> None:
        bumped = GCD.replace("2.3.0", "2.4.0")
        self.assertEqual(lock_changes(lock(JPEG, GCD, ZSTD, ZSTD_C),
                                      lock(JPEG, bumped, ZSTD, ZSTD_C)), {"lamelle-jpeg"})

    def test_versioned_dependency_entries(self) -> None:
        two = lock(JPEG.replace('["gcd"]', '["gcd 2.3.0"]'), GCD, GCD.replace("2.3.0", "1.0.0"))
        self.assertEqual(lock_changes(two, two), set())


class Manifest(unittest.TestCase):
    BASE = '[workspace]\nmembers = ["a"]\n\n[profile.release]\nlto = "thin"\n'

    def test_members_only(self) -> None:
        after = self.BASE.replace('["a"]', '["a", "b"]')
        self.assertEqual(manifest_changes(self.BASE, after), set())

    def test_anything_else(self) -> None:
        self.assertIsNone(manifest_changes(self.BASE, self.BASE.replace("thin", "fat")))


class Tools(unittest.TestCase):
    def test_a_script_runs_by_make_or_not(self) -> None:
        runners = 'RUNNER="node $(CURDIR)/tools/wasi-run.mjs"'
        self.assertIsNone(tool_changes("tools/wasi-run.mjs", runners))
        self.assertEqual(tool_changes("tools/make-zstd-fuzz-seeds.sh", runners), set())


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


class Audit(unittest.TestCase):
    def test_manifests_locks_and_deny_toml(self) -> None:
        for path in ["Cargo.lock", "Cargo.toml", "crates/a/Cargo.toml", "crates/a/fuzz/Cargo.lock",
                     "bench/Cargo.toml", "deny.toml"]:
            with self.subTest(path=path):
                self.assertTrue(audit_touched(["README.md", path]))
        self.assertFalse(audit_touched(["crates/a/src/lib.rs", "Makefile"]))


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
