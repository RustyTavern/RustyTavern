# syntax=docker/dockerfile:1
# RustyTavern server image: headless (no desktop window), a static musl
# binary on a distroless base. Usage: docs/docker.md.

FROM node:22-alpine AS web
WORKDIR /web
COPY web/package.json web/package-lock.json ./
RUN npm ci
COPY web/ ./
RUN npm run build

FROM rust:1-alpine AS build
RUN apk add --no-cache musl-dev
WORKDIR /src
COPY . .
# The server embeds the web UI at compile time.
COPY --from=web /web/dist /src/web/dist
# The image's own stable toolchain is used; rust-toolchain.toml is left out
# by .dockerignore so the build does not download another one.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/src/target \
    cargo build --release --locked -p rt-server --no-default-features \
 && cp target/release/rustytavern /rustytavern \
 && mkdir /data

FROM gcr.io/distroless/static-debian12:nonroot
COPY --from=build /rustytavern /usr/local/bin/rustytavern
# A named volume mounted here starts out owned by the image's nonroot user.
COPY --from=build --chown=65532:65532 /data /data
ENV RUSTYTAVERN_HOST=0.0.0.0 \
    RUSTYTAVERN_PORT=8800 \
    RUSTYTAVERN_DATA_DIR=/data \
    RUSTYTAVERN_HEADLESS=true
VOLUME ["/data"]
EXPOSE 8800
ENTRYPOINT ["/usr/local/bin/rustytavern"]
