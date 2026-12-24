# syntax=docker/dockerfile:1.7
#
# Mediarr container image: one binary with the web interface inside it, ffmpeg/ffprobe for
# media information and subtitles, chromaprint's fpcalc for audio fingerprints, GnuPG for
# request mail protected with PGP, and tzdata.
#
# Build for this machine:
#   docker build -t mediarr .
# Build for linux/amd64 and linux/arm64 at once (see scripts/docker-build):
#   docker buildx build --platform linux/amd64,linux/arm64 -t mediarr .
#
# The binary is cross-compiled on the build machine's own architecture for each target, so an
# arm64 image is built at native speed on an amd64 machine (no emulation).

ARG RUST_VERSION=1.98
ARG BUN_VERSION=1.3
ARG DEBIAN_RELEASE=trixie

# ---------------------------------------------------------------------------------------------
# The web interface. It is the same for every architecture, so it is built once, natively.
FROM --platform=$BUILDPLATFORM oven/bun:${BUN_VERSION} AS web
WORKDIR /src/web
COPY web/package.json web/bun.lock ./
RUN bun install --frozen-lockfile
COPY web/ ./
RUN bun run build

# ---------------------------------------------------------------------------------------------
# The binary, cross-compiled for the target architecture. A release leaves this stage out and
# takes the programs of its Linux archives (--build-context build=<folder>, see
# .github/workflows/release.yml), so /out has a folder for each architecture.
FROM --platform=$BUILDPLATFORM rust:${RUST_VERSION}-${DEBIAN_RELEASE} AS build
ARG BUILDARCH
ARG TARGETARCH
ARG CARGO_PROFILE=dist

# A C compiler for the target is needed for the bundled SQLite and for aws-lc (TLS). The
# image's own gcc serves its own architecture; another architecture gets Debian's cross gcc.
RUN set -eux; \
    case "$TARGETARCH" in \
      amd64) triple=x86_64-unknown-linux-gnu;  cross="gcc-x86-64-linux-gnu libc6-dev-amd64-cross" ;; \
      arm64) triple=aarch64-unknown-linux-gnu; cross="gcc-aarch64-linux-gnu libc6-dev-arm64-cross" ;; \
      *) echo "unsupported architecture: $TARGETARCH" >&2; exit 1 ;; \
    esac; \
    if [ "$TARGETARCH" = "$BUILDARCH" ]; then cross=""; fi; \
    apt-get update; \
    apt-get install -y --no-install-recommends cmake $cross; \
    rm -rf /var/lib/apt/lists/*; \
    rustup target add "$triple"; \
    echo "$triple" > /rust-target

ENV CC_x86_64_unknown_linux_gnu=x86_64-linux-gnu-gcc \
    CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=x86_64-linux-gnu-gcc \
    CC_aarch64_unknown_linux_gnu=aarch64-linux-gnu-gcc \
    CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_LINKER=aarch64-linux-gnu-gcc

WORKDIR /src
COPY Cargo.toml Cargo.lock clippy.toml rustfmt.toml ./
COPY crates/ crates/
# Files outside crates/ that are compiled into the program: the changelog System › Updates
# shows, the translations the server answers with, and the web interface.
COPY CHANGELOG.md ./
COPY web/src/i18n/ web/src/i18n/
COPY --from=web /src/web/dist web/dist

# What collects the notices of the third-party code: it reads the crates that were just built
# and the packages of the web interface.
COPY --from=web /usr/local/bin/bun /usr/local/bin/bun
COPY --from=web /src/web/package.json web/
COPY --from=web /src/web/node_modules web/node_modules
COPY scripts/third-party-licences.ts scripts/
COPY packaging/licences/ packaging/licences/

RUN --mount=type=cache,id=mediarr-cargo-registry,target=/usr/local/cargo/registry \
    --mount=type=cache,id=mediarr-target-${TARGETARCH},target=/src/target \
    set -eux; \
    triple="$(cat /rust-target)"; \
    cargo build --locked --profile "$CARGO_PROFILE" --target "$triple" -p mediarr-server --bin mediarr; \
    install -D -m 0755 "target/$triple/$CARGO_PROFILE/mediarr" "/out/$TARGETARCH/mediarr"; \
    bun scripts/third-party-licences.ts --target "$triple" --out "/out/$TARGETARCH/THIRD-PARTY-LICENSES.txt"

# ---------------------------------------------------------------------------------------------
# The image people run.
FROM debian:${DEBIAN_RELEASE}-slim AS runtime

RUN set -eux; \
    apt-get update; \
    apt-get install -y --no-install-recommends \
      ca-certificates \
      curl \
      ffmpeg \
      gpg \
      gpg-agent \
      libchromaprint-tools \
      tini \
      util-linux \
      tzdata; \
    rm -rf /var/lib/apt/lists/*; \
    install -d -m 0755 /config

ARG TARGETARCH
COPY --from=build /out/${TARGETARCH}/mediarr /usr/local/bin/mediarr
COPY LICENSE /usr/share/doc/mediarr/
COPY --from=build /out/${TARGETARCH}/THIRD-PARTY-LICENSES.txt /usr/share/doc/mediarr/
COPY packaging/docker/entrypoint.sh /usr/local/bin/mediarr-entrypoint
RUN chmod 0755 /usr/local/bin/mediarr-entrypoint

# The data directory is /config; the server listens on every address of the container.
# PUID, PGID and UMASK say who the server runs as and how it creates files (see the
# entrypoint). TZ sets the time zone of schedules; log times are always UTC. MEDIARR_PACKAGE says
# that a new version comes with a new image, also under a runtime that leaves no mark of a
# container: Mediarr then offers no update of its program in place.
ENV MEDIARR_DATA_DIR=/config \
    MEDIARR_PACKAGE=docker \
    MEDIARR_BIND=0.0.0.0 \
    MEDIARR_PORT=7979 \
    PUID=1000 \
    PGID=1000 \
    UMASK=002 \
    TZ=Etc/UTC \
    HOME=/config

VOLUME ["/config"]
EXPOSE 7979

# Asks the server itself, under its URL base if one is set in the environment.
HEALTHCHECK --interval=30s --timeout=5s --start-period=60s --retries=3 \
  CMD base="$(printf '%s' "${MEDIARR_URL_BASE:-}" | sed 's#^/*##; s#/*$##')"; \
      curl --fail --silent --show-error --max-time 4 \
        "http://127.0.0.1:${MEDIARR_PORT:-7979}${base:+/$base}/api/v1/ping" > /dev/null || exit 1

LABEL org.opencontainers.image.title="Mediarr" \
      org.opencontainers.image.description="Movies, series, music, indexers, subtitles and requests in one application" \
      org.opencontainers.image.licenses="GPL-3.0-or-later" \
      org.opencontainers.image.source="https://github.com/mgd34msu/mediarr"

ENTRYPOINT ["/usr/bin/tini", "--", "/usr/local/bin/mediarr-entrypoint"]
CMD []
