# Ghostship, the Bottleship agent (step 44). Build from the repository's top:
#   docker build -f ghostship/Dockerfile -t ghostship .
# Same pinned base images as Bottleship's.
FROM docker.io/library/rust:1.99-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS build
WORKDIR /src

# The whole workspace has to be there for Cargo to read it; only Ghostship
# is built.
COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY static ./static
COPY themes ./themes
COPY integrations ./integrations
COPY vendor ./vendor
COPY ghostship ./ghostship

# Compiler jobs at once; empty means one per core (the release passes
# RELEASE_BUILD_JOBS, #113).
ARG BUILD_JOBS=
# The CI machine's name lookup drops out for a while now and then: try a
# download ten times, not three, before giving up.
ENV CARGO_NET_RETRY=10
RUN cargo build --release --locked ${BUILD_JOBS:+--jobs "$BUILD_JOBS"} -p ghostship \
    && mkdir -m 700 /empty-data

# systemd's own reader for the host's system logs (`system_logs`), with only
# the libraries it needs. The same Debian as the final stage.
FROM docker.io/library/rust:1.99-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS journal
COPY ghostship/journal-files.sh /journal-files.sh
RUN apt-get -o Acquire::Retries=5 update \
    && apt-get -o Acquire::Retries=5 install -y --no-install-recommends systemd libpcre2-8-0 liblz4-1 libzstd1 liblzma5 \
    && /journal-files.sh /journal

# lldpd's own client, for `lldp`: which switch port the host is plugged into.
FROM docker.io/library/rust:1.99-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS lldp
COPY ghostship/lldp-files.sh /lldp-files.sh
RUN apt-get -o Acquire::Retries=5 update \
    && apt-get -o Acquire::Retries=5 install -y --no-install-recommends lldpd \
    && /lldp-files.sh /lldp

# --- Final stage: no shell, no package manager, not root. ---
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:532c7a94f9e96ba9db75eb9388f4227751131c7cb0a411d1a8521af4096135de

ARG VERSION=dev
LABEL org.opencontainers.image.title="Ghostship: the Bottleship agent" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.source="https://github.com/TheNeighborhoodNerd/bottleship" \
      org.opencontainers.image.licenses="AGPL-3.0-only"

COPY --from=build /src/target/release/ghostship /usr/local/bin/ghostship
COPY --from=journal /journal /usr/lib/ghostship/journal
COPY --from=lldp /lldp /usr/lib/ghostship/lldp
# Its keys live here, readable by Ghostship only.
COPY --from=build --chown=nonroot:nonroot /empty-data /data
# Licences and credits travel with the program (it follows Scanopy's code, AGPL).
COPY LICENSE THIRD-PARTY-NOTICES.md /usr/share/doc/ghostship/
COPY licenses /usr/share/doc/ghostship/licenses

ENV GHOSTSHIP_DATA=/data
VOLUME /data
# It never listens: no port. It only dials out to Bottleship.
USER nonroot

# Alive and, once paired, in touch with Bottleship (ghostship/src/health.rs).
# Podman reads this only from an image built in Docker's format, so the Podman
# file Bottleship shows has the same line as `HealthCmd=`.
HEALTHCHECK --interval=60s --timeout=10s --start-period=20s --retries=3 \
    CMD ["/usr/local/bin/ghostship", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/ghostship"]
