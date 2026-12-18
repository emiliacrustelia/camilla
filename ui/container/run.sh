#!/bin/sh
# Runs one ui/ command inside the camilla-ui container (phase 15 task 1;
# 04 M21, decision E). `cargo xtask ui` starts it; docs/dev/ui.md explains
# the mounts:
#
#   /src/ui             the repo's ui/ folder, read-only
#   /camilla            a named Docker volume: the work copy /camilla/ui with
#                       every node_modules folder, and HOME (the pnpm store)
#   /camilla/target/ui  the target folder's ui/ on the host: the lockfile
#                       hand-back and build outputs
#
# Usage: run.sh install <pnpm install arguments...>
#        run.sh run <command...>
#        run.sh check-m21
set -eu

src=/src/ui
work=/camilla/ui
out=/camilla/target/ui

# Makes the work copy match the repo's ui/ folder. Every file outside the
# node_modules folders is removed and copied again, so files deleted on the
# host go too. node_modules folders live only here, never on the host.
sync() {
  mkdir -p "$work"
  find "$work" -mindepth 1 -name node_modules -prune -o \( -type f -o -type l \) -exec rm -f {} +
  tar -C "$src" --exclude=node_modules -cf - . | tar -C "$work" -xf -
}

mode=${1:?usage: run.sh install|run|check-m21 ...}
shift
case "$mode" in
  install)
    sync
    cd "$work"
    pnpm install "$@"
    # xtask copies it into ui/ on the host.
    cp pnpm-lock.yaml "$out/pnpm-lock.yaml"
    ;;
  run)
    sync
    cd "$work"
    if [ ! -d node_modules ]; then
      echo "run.sh: the volume has no node_modules yet: run cargo xtask ui install first" >&2
      exit 2
    fi
    exec "$@"
    ;;
  check-m21)
    exec sh "$src/container/check-m21.sh" "$src"
    ;;
  *)
    echo "run.sh: unknown mode $mode" >&2
    exit 2
    ;;
esac
