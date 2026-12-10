#!/bin/bash
# Sets the release version (semantic-release, prepare step) in every published crate of the
# workspace (semantic-release-cargo), then in Cargo.lock, which semantic-release-cargo leaves at
# the old version (a --locked build then fails).
set -euo pipefail
echo "Editing files with given version: $1"
semantic-release-cargo prepare "$1"
cargo update --workspace
