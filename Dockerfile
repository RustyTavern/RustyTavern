# syntax=docker/dockerfile:1
# RustyTavern server image: headless (no desktop window), a static musl
# binary on Chainguard's static base. Usage: docs/docker.md.

FROM node:24-alpine AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
# The web client runs extensions with the SDK's runtime.
COPY sdk/ui/ /sdk/ui/
RUN npm run build

# Dependencies are built as a layer of their own (cargo-chef), keyed on the
# manifests and the lockfile, so a source change recompiles only the
# workspace crates. CI keeps that layer between runs.
# The version in rust-toolchain.toml. A test fails when they differ.
FROM rust:1.100.1-alpine AS chef
RUN apk add --no-cache musl-dev \
 && cargo install cargo-chef --locked --version 0.1.78
WORKDIR /src

FROM chef AS plan
COPY . .
RUN cargo chef prepare --recipe-path /recipe.json

# The image's own toolchain is used; rust-toolchain.toml is left out by
# .dockerignore so the build does not download it again.
FROM chef AS build
# Release images keep the workspace's release profile. CI passes lighter
# values on pull requests, where the image is only smoke tested.
ARG RELEASE_LTO=thin
ARG RELEASE_CODEGEN_UNITS=1
ENV CARGO_PROFILE_RELEASE_LTO=$RELEASE_LTO \
    CARGO_PROFILE_RELEASE_CODEGEN_UNITS=$RELEASE_CODEGEN_UNITS
COPY --from=plan /recipe.json /recipe.json
RUN cargo chef cook --release --locked -p rt-server --no-default-features \
    --recipe-path /recipe.json
COPY . .
# The server embeds the web UI at compile time.
COPY --from=web /web/dist /src/web/dist
RUN cargo build --release --locked -p rt-server --no-default-features \
 && cp target/release/rustytavern /rustytavern \
 && mkdir /data

# User 65532 is this image's default, as in the base it replaced. The digest
# is the multi-architecture index; Dependabot proposes the next one.
FROM cgr.dev/chainguard/static@sha256:9616212efb30553fb3426d2ce6dc82ff0c0199b209052683a76401331b654b80
COPY --from=build /rustytavern /usr/local/bin/rustytavern
# The web client's libraries ask for their license texts to go with copies.
COPY --from=web /web/dist/THIRD-PARTY-LICENSES.txt /licenses/THIRD-PARTY-LICENSES.txt
# A named volume mounted here starts out owned by the image's nonroot user.
COPY --from=build --chown=65532:65532 /data /data
ENV RUSTYTAVERN_HOST=0.0.0.0 \
    RUSTYTAVERN_PORT=8800 \
    RUSTYTAVERN_DATA_DIR=/data \
    RUSTYTAVERN_HEADLESS=true
VOLUME ["/data"]
EXPOSE 8800
ENTRYPOINT ["/usr/local/bin/rustytavern"]
