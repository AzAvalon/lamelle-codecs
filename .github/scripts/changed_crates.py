"""The crates of crates/ a CI run tests, as GitHub Actions outputs (_changes.yml).

A pull request tests the crates whose directory it touches. A file that every crate depends on
(the workspace manifest and lock, the toolchain, the Makefile, the workflows, the Cargo and
nextest settings...) tests them all. Files that no crate builds from (documentation, the bench,
the licences, the issue templates) test none. Any other event (a push, the schedule, a run by
hand) tests every crate.

Outputs:
  crates  the crates as a JSON list, e.g. ["lamelle-jpeg"]
  list    the same, separated by spaces (the CRATES variable of the Makefile)
  fuzz    the fuzz targets of those crates as a JSON list of {"crate", "target"} (the targets of
          crates/<crate>/fuzz/Cargo.toml)
  bench   "true" when the bench crate (bench/) is to be linted: the change touches it or a
          crate it builds on
"""

import argparse
import json
import os
import re
import subprocess
import sys
from pathlib import Path

# no crate builds from these: they test nothing
IGNORED = (
    re.compile(r"[^/]+\.md"),  # README, BENCH, NOTICE... at the root
    re.compile(r"(LICENSE-.*|SECURITY\.md|\.releaserc|renovate\.json|\.sonarcloud\.properties)"),
    re.compile(r"\.github/(ISSUE_TEMPLATE/.*|CODEOWNERS|pull_request_template\.md)"),
    re.compile(r"\.github/workflows/(audit|bench|publish|release)\.yml"),
    re.compile(r"(bench|licenses)/.*"),
)
CRATE = re.compile(r"crates/([^/]+)/.*")


def crates_of(root: Path) -> list[str]:
    """Every crate of crates/, sorted."""
    return sorted(p.parent.name for p in root.glob("crates/*/Cargo.toml"))


def touched(paths: list[str], every: list[str]) -> list[str]:
    """The crates the changed `paths` test: each crate whose directory holds one, or all of
    `every` when one is outside crates/ and not ignored."""
    found: set[str] = set()
    for path in paths:
        if any(p.fullmatch(path) for p in IGNORED):
            continue
        m = CRATE.fullmatch(path)
        if m is None or m.group(1) not in every:
            # a workspace-wide file, or a crate that no longer exists (deleted by the change)
            return list(every)
        found.add(m.group(1))
    return sorted(found)


def bench_touched(paths: list[str], crates: list[str]) -> bool:
    """The bench crate builds on every crate: it is linted when one of them is tested or when a
    file of bench/ changes."""
    return bool(crates) or any(p.startswith("bench/") for p in paths)


def fuzz_targets(root: Path, crates: list[str]) -> list[dict[str, str]]:
    """The cargo-fuzz targets ([[bin]] names) of each crate's fuzz/Cargo.toml."""
    out = []
    for crate in crates:
        manifest = root / "crates" / crate / "fuzz" / "Cargo.toml"
        if not manifest.is_file():
            continue
        text = manifest.read_text()
        for block in text.split("[[bin]]")[1:]:
            m = re.search(r'^name\s*=\s*"([^"]+)"', block, re.M)
            if m:
                out.append({"crate": crate, "target": m.group(1)})
    return out


# a commit SHA or a ref name: never an option (`-...`) passed on to git
REV = re.compile(r"[0-9A-Za-z][0-9A-Za-z._/-]*")


def changed_paths(base: str) -> list[str]:
    """The files changed between the merge base of `base` and HEAD."""
    if not REV.fullmatch(base):
        raise SystemExit(f"--base: not a commit or a ref name: {base!r}")
    diff = subprocess.run(
        ["git", "diff", "--name-only", "--end-of-options", f"{base}...HEAD"],
        check=True,
        capture_output=True,
        text=True,
    )
    return [line for line in diff.stdout.splitlines() if line]


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--base", help="the base commit of a pull request (none: every crate)")
    parser.add_argument("--root", type=Path, default=Path.cwd())
    args = parser.parse_args()

    every = crates_of(args.root)
    paths = changed_paths(args.base) if args.base else None
    crates = touched(paths, every) if paths is not None else every
    outputs = {
        "crates": json.dumps(crates),
        "list": " ".join(crates),
        "fuzz": json.dumps(fuzz_targets(args.root, crates)),
        "bench": str(paths is None or bench_touched(paths, crates)).lower(),
    }
    sink = os.environ.get("GITHUB_OUTPUT")
    with open(sink, "a") if sink else sys.stdout as f:
        for key, value in outputs.items():
            print(f"{key}={value}", file=f)


if __name__ == "__main__":
    main()
