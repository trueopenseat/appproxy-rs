#!/usr/bin/env bash
# Runs a cargo command against the latest containerproxy development branch
# instead of the published crates.io versions.
#
# The manifests depend on the registry releases, so a normal build never sees
# engine work that is not published yet. This script overrides those
# dependencies with the engine repository, without changing any manifest:
#
#   scripts/check-with-dev-engine.sh test --workspace
#   scripts/check-with-dev-engine.sh clippy --workspace --all-targets -- -D warnings
#
# The override changes Cargo.lock, so do not pass --locked.
set -euo pipefail

ENGINE_GIT="${ENGINE_GIT:-https://github.com/trueopenseat/containerproxy-rs}"
ENGINE_BRANCH="${ENGINE_BRANCH:-main}"

args=()
for crate in containerproxy containerproxy-docker containerproxy-kubernetes containerproxy-sqlite containerproxy-test; do
  args+=(--config "patch.crates-io.${crate}.git=\"${ENGINE_GIT}\"")
  args+=(--config "patch.crates-io.${crate}.branch=\"${ENGINE_BRANCH}\"")
done

exec cargo "$@" "${args[@]}"
