# Bottleship: one container (f01). Build with: docker build -t bottleship .

# --- Build stage: compiles Bottleship. Nothing from here ships except the binary. ---
# Base images (Debian 13) are pinned by digest (looked up 2026-11-25), so a release is
# built from exactly what was tested. To update: docker buildx imagetools
# inspect <image:tag>, and copy the top "Digest".
FROM docker.io/library/rust:1.99-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS build
WORKDIR /src

COPY Cargo.toml Cargo.lock ./
COPY src ./src
COPY migrations ./migrations
COPY whats-new ./whats-new
COPY static ./static
# The built-in themes, read into the program when it is built (src/theme/builtin.rs).
COPY themes ./themes
# The built-in app templates (src/stacks/templates.rs).
COPY templates ./templates
# The built-in integrations (step 30) are compiled in.
COPY integrations ./integrations
# Integrations that moved to the plugin library (step 45g), kept in the
# program for installs that already use them (src/library/mod.rs MOVED).
COPY library ./library
# Extism with Bottleship's bounds-check patch (Cargo.toml [patch.crates-io]).
COPY vendor ./vendor
# The setup script `bottleship setup-script` prints (#513).
COPY scripts/bottleship-setup.sh ./scripts/
# The workspace's other members: Ghostship and the protocol Bottleship shares
# with it (step 44a). Only Bottleship is built here.
COPY ghostship ./ghostship

# How many compiler jobs at once; empty means one per core (the usual).
# The Pi test image sets 2: under ARM emulation every job takes far more
# memory, and the runner stopped the build at Bottleship's own crate twice
# (runs 1433 and 1478) with no error.
ARG BUILD_JOBS=
# --locked: fail rather than quietly pick different dependency versions.
# The CI machine's name lookup drops out for a while now and then: try a
# download ten times, not three, before giving up.
ENV CARGO_NET_RETRY=10
RUN cargo build --release --locked ${BUILD_JOBS:+--jobs "$BUILD_JOBS"} \
    && mkdir -m 700 /empty-data

# --- Country list (#460): DB-IP's free "IP to Country Lite", CC BY 4.0 (https://db-ip.com).
# Pinned to one month and checked, so a build gets exactly the list that was tested. To update:
# scripts/update-countries.sh, which sets both lines below. Kept in its own stage so a new
# month doesn't rebuild Bottleship.
FROM docker.io/library/rust:1.99-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS countries
ARG COUNTRIES_MONTH=2026-12
ARG COUNTRIES_SHA256=377db6bea7629904eace4bfc84291d1bf9008bc05c71a1b24af2ffa37b10c521
ADD https://download.db-ip.com/free/dbip-country-lite-${COUNTRIES_MONTH}.mmdb.gz /countries.mmdb.gz
RUN echo "${COUNTRIES_SHA256}  /countries.mmdb.gz" | sha256sum -c - \
    && gunzip /countries.mmdb.gz \
    && chmod 0644 /countries.mmdb
# The city list (#517): DB-IP's free "IP to City Lite" of the same month, also
# CC BY 4.0. About 60 MB to fetch and 125 MB in the image.
ARG CITIES_SHA256=9d04994aff5295a26485012de9ef78510b62d2855f23b770f6934235afc12ae4
ADD https://download.db-ip.com/free/dbip-city-lite-${COUNTRIES_MONTH}.mmdb.gz /cities.mmdb.gz
RUN echo "${CITIES_SHA256}  /cities.mmdb.gz" | sha256sum -c - \
    && gunzip /cities.mmdb.gz \
    && chmod 0644 /cities.mmdb

# --- The commit this image is built from, for Settings, General. Its own stage, so a new
# number doesn't rebuild Bottleship; empty (a build by hand) shows as "build unknown".
FROM docker.io/library/rust:1.99-slim-trixie@sha256:f6c4a35d21dbb3c89d7a8d056c193e94fc09037f2b58dd858b09c39a47dd02d7 AS build-number
ARG BUILD=
RUN printf '%s' "$BUILD" > /build && chmod 0644 /build
# The image's version label, for the program too: a nightly's program says
# the same number as a release's, and only this tells them apart.
ARG VERSION=dev
RUN printf '%s' "$VERSION" > /version && chmod 0644 /version

# --- Final stage: no shell, no package manager, not root. ---
FROM gcr.io/distroless/cc-debian13:nonroot@sha256:532c7a94f9e96ba9db75eb9388f4227751131c7cb0a411d1a8521af4096135de

# Set by the release workflow (for example 0.0.1); "dev" otherwise.
ARG VERSION=dev
LABEL org.opencontainers.image.title="Bottleship: the website in a bottle" \
      org.opencontainers.image.version="${VERSION}" \
      org.opencontainers.image.source="https://github.com/TheNeighborhoodNerd/bottleship" \
      org.opencontainers.image.licenses="AGPL-3.0-only"

COPY --from=build /src/target/release/bottleship /usr/local/bin/bottleship
# The data folder exists in the image and belongs to the unprivileged user,
# so a fresh volume mounted here is writable without extra setup.
COPY --from=build --chown=nonroot:nonroot /empty-data /data
# Visitors' countries (#460), read into memory once; nothing is looked up online.
COPY --from=countries /countries.mmdb /usr/share/bottleship/countries.mmdb
# Viewers' cities on the Map (#517), read from disk only to place a new viewer.
COPY --from=countries /cities.mmdb /usr/share/bottleship/cities.mmdb
COPY --from=build-number /build /usr/share/bottleship/build
COPY --from=build-number /version /usr/share/bottleship/version
# Licences and credits travel with the program: Bottleship's own (AGPL), and the
# notices that the code and data compiled in ask for (the Recog fingerprints are BSD-2).
COPY LICENSE THIRD-PARTY-NOTICES.md /usr/share/doc/bottleship/
COPY licenses /usr/share/doc/bottleship/licenses

# GLIBC_TUNABLES: each password check takes a 19 MiB Argon2 block. glibc hands the first
# freed block back to the system, then raises its "mmap threshold" and serves every later
# one from its heap, where freed blocks stay: on a Pi 4, 180 sign-ins grew Bottleship from
# 39 MB to 1.08 GB, enough to get it killed on a 1 GB board (issue #36). A fixed threshold
# keeps every block of 1 MiB or more mapped on its own and returned when freed: the same
# test stayed at 21 MB, peaking at 77 MB (three hashes at once).
ENV BOTTLESHIP_DATA_DIR=/data \
    BOTTLESHIP_PORT=8585 \
    GLIBC_TUNABLES=glibc.malloc.mmap_threshold=1048576
VOLUME /data
EXPOSE 8585
USER nonroot

# Docker marks the container unhealthy when Bottleship stops answering
# (its database unreachable, say). No shell or curl in the image: the
# program asks itself.
HEALTHCHECK --interval=30s --timeout=10s --start-period=20s --retries=3 \
    CMD ["/usr/local/bin/bottleship", "healthcheck"]

ENTRYPOINT ["/usr/local/bin/bottleship"]
