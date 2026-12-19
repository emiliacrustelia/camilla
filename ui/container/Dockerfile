# The container for the ui/ workspace (phase 15 task 1; 04 M21, decision
# E). `cargo xtask ui` builds it once per change to this file (the image
# tag is this file's sha256) and runs every pnpm command in it, so no
# package code runs on the host. docs/dev/ui.md explains the mounts.

# Node 26 (26.15.1, Debian 12), pinned by the multi-arch index digest.
FROM node:26.15.1-bookworm-slim@sha256:7aca44a7e957ff8170d0ea1fcfdc4c5828cd31927abd829007d4e5b668ad207e

# pnpm 12 ships as one native binary per platform, in the npm packages
# @pnpm/exe.<platform>; the `pnpm` package only links one of them with an
# install script. So take the binary package for this architecture and
# check it against the sha512 pinned here: the registry's dist.integrity
# for that version, in hex. No package script runs.
ARG PNPM_VERSION=12.29.0
ARG PNPM_SHA512_LINUX_ARM64=b5e8e75edc23c064c8fef990539a17e62c642f4116b4b8741dd8b6a3e50b68c371307317e2762657a597388e1bb58c47a42d5bcf7bf1f57855978bab0e0e48de
ARG PNPM_SHA512_LINUX_X64=983aee2829ac194aa37dd3e7f14b84f1ffc0cb33a73388ce39c57e6e23255304d9d899e6649db3d099f46acccdc5a322051ee7a7ca8abd4abe869fb31d86d341

RUN set -eu; \
    case "$(dpkg --print-architecture)" in \
      arm64) platform=linux-arm64; sum="$PNPM_SHA512_LINUX_ARM64" ;; \
      amd64) platform=linux-x64; sum="$PNPM_SHA512_LINUX_X64" ;; \
      *) echo "no pinned pnpm binary for $(dpkg --print-architecture)" >&2; exit 1 ;; \
    esac; \
    tmp="$(mktemp -d)"; \
    cd "$tmp"; \
    npm pack --ignore-scripts "@pnpm/exe.${platform}@${PNPM_VERSION}"; \
    echo "${sum}  pnpm-exe.${platform}-${PNPM_VERSION}.tgz" | sha512sum -c -; \
    tar -xzf "pnpm-exe.${platform}-${PNPM_VERSION}.tgz"; \
    install -m 0755 package/pnpm /usr/local/bin/pnpm; \
    cd /; \
    rm -rf "$tmp"; \
    npm cache clean --force; \
    test "$(pnpm --version)" = "$PNPM_VERSION"; \
    mkdir -p /camilla/ui /camilla/home /camilla/target/ui; \
    chown -R node:node /camilla

USER node
ENV HOME=/camilla/home
WORKDIR /camilla/ui
