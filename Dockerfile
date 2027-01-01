FROM node:26-bookworm-slim@sha256:91800df00693b328158b9ed5ed77eb28d63afdba500fed37789eed57dc17e214 AS frontend-builder
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json ./
RUN npm ci
COPY frontend/ ./
RUN npm run build

FROM rust:1-bookworm AS backend-builder
WORKDIR /app
COPY .cargo .cargo
COPY Cargo.toml Cargo.lock ./
COPY backend/Cargo.toml backend/Cargo.toml
COPY backend/src backend/src
# The cache mounts keep compiled dependencies between local builds. They are not part of the layer,
# so the binary is copied out of them.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/app/target \
    cargo build --release --locked --package rooted \
    && cp target/release/rooted /usr/local/bin/rooted

FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
LABEL org.opencontainers.image.source="https://github.com/joshka/rooted" \
      org.opencontainers.image.description="Self-hosted disk usage viewer" \
      org.opencontainers.image.licenses="MIT"
WORKDIR /app
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates \
  && rm -rf /var/lib/apt/lists/* \
  && groupadd --gid 1000 rooted \
  && useradd --uid 1000 --gid 1000 --no-create-home --shell /usr/sbin/nologin rooted \
  && install -d -o rooted -g rooted /data \
  && install -d /scan
COPY --from=backend-builder /usr/local/bin/rooted /usr/local/bin/rooted
COPY --from=frontend-builder /app/frontend/dist /app/static
ENV ROOTED_BIND_ADDR=0.0.0.0:3000 \
    ROOTED_DATABASE_PATH=/data/rooted.db \
    ROOTED_DEFAULT_SCAN_ROOTS=/scan \
    ROOTED_STATIC_DIR=/app/static
USER 1000:1000
VOLUME /data
EXPOSE 3000
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --start-interval=1s \
  CMD ["rooted", "health"]
CMD ["rooted"]
