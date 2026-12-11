"""The crates of crates/ a CI run tests, as GitHub Actions outputs (_changes.yml).

A pull request tests the crates whose directory it touches. A file that every crate depends on
(the toolchain, the Makefile, the workflows, the Cargo and nextest settings...) tests them all.
Files that no crate builds from (documentation, the bench, the licences, the issue templates,
deny.toml, scripts of tools/ that no Makefile target or workflow runs) test none. Two files are
read more closely:

  Cargo.lock  tests each crate whose resolved dependencies (the packages it reaches, dev and
              build dependencies included, with their versions and sources) changed;
  Cargo.toml  (the workspace manifest) tests nothing when only its member list changed (the new
              or removed crate is tested through its own directory), every crate otherwise.

Any other event (a push, the schedule, a run by hand) tests every crate.

Outputs:
  crates  the crates as a JSON list, e.g. ["lamelle-jpeg"]
  list    the same, separated by spaces (the CRATES variable of the Makefile)
  fuzz    the fuzz targets of those crates as a JSON list of {"crate", "target"} (the targets of
          crates/<crate>/fuzz/Cargo.toml)
  bench   "true" when the bench crate (bench/) is to be linted: the change touches it or a
          crate it builds on
  audit   "true" when cargo-deny is to run (`make audit`): the change touches a Cargo manifest,
          a Cargo.lock or deny.toml
"""

import argparse
import json
import os
import re
import subprocess
import sys
import tomllib
from collections import defaultdict
from collections.abc import Callable
from pathlib import Path

# no crate builds from these: they test nothing
IGNORED = (
    re.compile(r"[^/]+\.md"),  # README, BENCH, NOTICE... at the root
    re.compile(r"(LICENSE-.*|SECURITY\.md|\.releaserc|renovate\.json|\.sonarcloud\.properties)"),
    re.compile(r"\.github/(ISSUE_TEMPLATE/.*|CODEOWNERS|pull_request_template\.md)"),
    # run on no pull request (nightly) or by none of the crates' jobs
    re.compile(r"\.github/workflows/(bench|nightly|publish|release)\.yml"),
    re.compile(r"(bench|licenses)/.*"),
    re.compile(r"deny\.toml"),  # cargo-deny only (the audit output)
)
CRATE = re.compile(r"crates/([^/]+)/.*")


def crates_of(root: Path) -> list[str]:
    """Every crate of crates/, sorted."""
    return sorted(p.parent.name for p in root.glob("crates/*/Cargo.toml"))


# a workspace-wide file: the crates it tests (None: every crate)
Resolver = Callable[[str], set[str] | None]


def touched(paths: list[str], every: list[str], resolve: Resolver = lambda _: None) -> list[str]:
    """The crates the changed `paths` test: each crate whose directory holds one, plus what
    `resolve` says of each workspace-wide file (all of `every` when it says None)."""
    found: set[str] = set()
    for path in paths:
        if any(p.fullmatch(path) for p in IGNORED):
            continue
        m = CRATE.fullmatch(path)
        if m is not None and m.group(1) in every:
            found.add(m.group(1))
            continue
        # a workspace-wide file, or a crate that no longer exists (deleted by the change)
        some = resolve(path) if m is None else None
        if some is None:
            return list(every)
        found |= some & set(every)
    return sorted(found)


def lock_closures(text: str) -> dict[str, frozenset[tuple[str, str, str]]]:
    """For each workspace package of a Cargo.lock (no `source`), every package it reaches through
    the lock's dependency lists, as (name, version, source)."""
    packages = tomllib.loads(text).get("package", [])
    by_name: dict[str, list[dict]] = defaultdict(list)
    for p in packages:
        by_name[p["name"]].append(p)

    def key(p: dict) -> tuple[str, str, str]:
        return (p["name"], p["version"], p.get("source", ""))

    def deps(p: dict) -> list[dict]:
        out = []
        for dep in p.get("dependencies", []):
            # "name", "name version" or "name version (source)"
            name, _, rest = dep.partition(" ")
            version = rest.split(" ")[0]
            candidates = by_name.get(name, [])
            out += [c for c in candidates if c["version"] == version] if version else candidates
        return out

    closures = {}
    for root in (p for p in packages if "source" not in p):
        seen: set[tuple[str, str, str]] = set()
        stack = [root]
        while stack:
            p = stack.pop()
            if key(p) in seen:
                continue
            seen.add(key(p))
            stack += deps(p)
        closures[root["name"]] = frozenset(seen)
    return closures


def lock_changes(before: str, after: str) -> set[str]:
    """The workspace packages whose dependency closure differs between two Cargo.lock texts."""
    old, new = lock_closures(before), lock_closures(after)
    return {name for name, closure in new.items() if old.get(name) != closure}


def manifest_changes(before: str, after: str) -> set[str] | None:
    """Nothing when two workspace manifests differ only in their member list, else None."""

    def without_members(text: str) -> dict:
        doc = tomllib.loads(text)
        doc.get("workspace", {}).pop("members", None)
        return doc

    return set() if without_members(before) == without_members(after) else None


def tool_changes(path: str, runners: str) -> set[str] | None:
    """A script of tools/ tests every crate when a Makefile target or a workflow runs it (its
    path appears in `runners`), nothing otherwise."""
    return None if path in runners else set()


def git_show(rev: str, path: str) -> str:
    """A file as it is at `rev` ("" when it does not exist there)."""
    shown = subprocess.run(["git", "show", f"{rev}:{path}"], capture_output=True, text=True)
    return shown.stdout if shown.returncode == 0 else ""


def resolver(base: str, root: Path) -> Resolver:
    """The workspace-wide files read closely, against the merge base of `base` and HEAD."""
    merge_base = subprocess.run(
        ["git", "merge-base", "--end-of-options", base, "HEAD"],
        check=True,
        capture_output=True,
        text=True,
    ).stdout.strip()
    runners = "\n".join(
        p.read_text() for p in [root / "Makefile", *root.glob(".github/workflows/*.yml")]
    )

    def resolve(path: str) -> set[str] | None:
        try:
            if path == "Cargo.lock":
                return lock_changes(git_show(merge_base, path), (root / path).read_text())
            if path == "Cargo.toml":
                return manifest_changes(git_show(merge_base, path), (root / path).read_text())
        except (OSError, tomllib.TOMLDecodeError):
            return None
        if path.startswith("tools/"):
            return tool_changes(path, runners)
        return None

    return resolve


def bench_touched(paths: list[str], crates: list[str]) -> bool:
    """The bench crate builds on every crate: it is linted when one of them is tested or when a
    file of bench/ changes."""
    return bool(crates) or any(p.startswith("bench/") for p in paths)


def audit_touched(paths: list[str]) -> bool:
    """cargo-deny reads the Cargo manifests, the lock files and deny.toml."""
    return any(p == "deny.toml" or p.rsplit("/", 1)[-1] in ("Cargo.toml", "Cargo.lock")
               for p in paths)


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
    crates = touched(paths, every, resolver(args.base, args.root)) if paths is not None else every
    outputs = {
        "crates": json.dumps(crates),
        "list": " ".join(crates),
        "fuzz": json.dumps(fuzz_targets(args.root, crates)),
        "bench": str(paths is None or bench_touched(paths, crates)).lower(),
        "audit": str(paths is None or audit_touched(paths)).lower(),
    }
    sink = os.environ.get("GITHUB_OUTPUT")
    with open(sink, "a") if sink else sys.stdout as f:
        for key, value in outputs.items():
            print(f"{key}={value}", file=f)


if __name__ == "__main__":
    main()
