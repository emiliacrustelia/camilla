#!/bin/sh
# The 04 M21 install checks (phase 15 task 1). Each case installs one
# dependency into a throwaway project that carries a copy of the
# workspace's own ui/pnpm-workspace.yaml, and expects pnpm to refuse it.
# Each control changes only the setting under test, and expects the same
# install to pass, so the refusal is that setting's doing.
#
#   1. allowBuilds + strictDepBuilds: a dependency build script that isn't
#      allowlisted fails the install and never runs (fixture:
#      ui/tests/m21-fixture, a local package with a postinstall script).
#   2. blockExoticSubdeps: a registry package whose own dependency is a
#      tarball URL is refused.
#   3. minimumReleaseAge: a version published less than a day ago is
#      refused.
#   4. trustPolicy no-downgrade: a version without the provenance an
#      earlier version had is refused.
#
# Cases 2 to 4 use container/fake-registry.mjs on 127.0.0.1 with the
# packages in ui/tests/m21-registry.json, so nothing needs the network.
#
# Usage: check-m21.sh <ui folder>. `cargo xtask ui check-m21` runs it in
# the container with no network; docs/dev/ui.md shows the output.
set -eu

ui=${1:?usage: check-m21.sh <ui folder>}
tmp=$(mktemp -d)
registry_pid=
cleanup() {
  if [ -n "$registry_pid" ]; then kill "$registry_pid" 2>/dev/null || true; fi
  rm -rf "$tmp"
}
trap cleanup EXIT
failed=0

node "$ui/container/fake-registry.mjs" "$ui/tests/m21-registry.json" "$tmp/port" &
registry_pid=$!
tries=0
until [ -s "$tmp/port" ]; do
  tries=$((tries + 1))
  if [ "$tries" -gt 100 ]; then
    echo "check-m21: the fake registry did not start" >&2
    exit 1
  fi
  sleep 0.1
done
registry="http://127.0.0.1:$(cat "$tmp/port")/"

# project <dir> <dependency> <spec> [<key> <value>]: a throwaway project
# with the workspace's settings, where <key> (if given) is set to <value>,
# and the one dependency.
project() {
  mkdir -p "$1"
  cp -R "$ui/tests/m21-fixture" "$1/m21-fixture"
  settings="$1/pnpm-workspace.yaml"
  cp "$ui/pnpm-workspace.yaml" "$settings"
  if [ $# -ge 5 ]; then
    # Drop the key and any lines indented under it, then add the new value.
    awk -v key="$4" '$0 ~ "^" key ":" { skip = 1; next } skip && /^[[:space:]]/ { next } { skip = 0; print }' \
      "$settings" >"$settings.new"
    printf '%s: %s\n' "$4" "$5" >>"$settings.new"
    mv "$settings.new" "$settings"
  fi
  printf '{"name":"m21-check","version":"0.0.0","private":true,"dependencies":{"%s":"%s"}}\n' \
    "$2" "$3" >"$1/package.json"
}

# install <dir>: pnpm install there, with its own HOME (store and cache);
# shows the output and sets `status` and `out`.
install() {
  if out=$(cd "$1" && HOME="$1/home" pnpm install --registry "$registry" 2>&1); then
    status=0
  else
    status=$?
  fi
  printf '%s\n' "$out" | sed 's/^/    | /'
}

pass() {
  echo "  PASS: $1"
}

fail() {
  echo "  FAIL: $1"
  failed=1
}

# refused <what> <text>: the last install failed and its output has <text>.
refused() {
  if [ "$status" -eq 0 ]; then
    fail "$1: pnpm install succeeded"
  elif ! printf '%s' "$out" | grep -q -- "$2"; then
    fail "$1: pnpm install failed (exit $status) without \"$2\""
  else
    pass "$1: refused (exit $status, \"$2\")"
  fi
}

# installed <what>: the last install passed.
installed() {
  if [ "$status" -ne 0 ]; then
    fail "$1: pnpm install failed (exit $status)"
  else
    pass "$1: installed"
  fi
}

echo "1. allowBuilds, strictDepBuilds"
project "$tmp/1" m21-fixture file:./m21-fixture
export M21_MARKER="$tmp/1/postinstall-ran"
install "$tmp/1"
refused "an unapproved build script" ERR_PNPM_IGNORED_BUILDS
if [ -e "$M21_MARKER" ]; then fail "the unapproved postinstall script ran"; fi
project "$tmp/1c" m21-fixture file:./m21-fixture allowBuilds '{ "m21-fixture@file:m21-fixture": true }'
export M21_MARKER="$tmp/1c/postinstall-ran"
install "$tmp/1c"
installed "control, allowBuilds lists the package"
if [ ! -e "$M21_MARKER" ]; then fail "the allowed postinstall script did not run"; fi

echo "2. blockExoticSubdeps"
project "$tmp/2" m21-exotic-parent 1.0.0
install "$tmp/2"
refused "a dependency with a tarball-URL dependency" ERR_PNPM_EXOTIC_SUBDEP
project "$tmp/2c" m21-exotic-parent 1.0.0 blockExoticSubdeps false
install "$tmp/2c"
installed "control, blockExoticSubdeps false"

echo "3. minimumReleaseAge"
project "$tmp/3" m21-fresh 1.0.0
install "$tmp/3"
refused "a version published just now" ERR_PNPM_NO_MATURE_MATCHING_VERSION
project "$tmp/3c" m21-fresh 1.0.0 minimumReleaseAge 0
install "$tmp/3c"
installed "control, minimumReleaseAge 0"

echo "4. trustPolicy"
project "$tmp/4" m21-trust 1.0.1
install "$tmp/4"
refused "a version without its predecessor's provenance" "trust downgrade"
project "$tmp/4c" m21-trust 1.0.1 trustPolicy off
install "$tmp/4c"
installed "control, trustPolicy off"

if [ "$failed" -ne 0 ]; then
  echo "check-m21: FAILED"
  exit 1
fi
echo "check-m21: all checks passed"
