FROM node:26-bookworm-slim AS frontend-builder
WORKDIR /app/frontend
COPY frontend/package.json frontend/package-lock.json* ./
RUN if [ -f package-lock.json ]; then npm ci; else npm install; fi
COPY frontend/ ./
RUN npm run build

FROM rust:1-bookworm AS backend-builder
WORKDIR /app
COPY .cargo .cargo
COPY Cargo.toml Cargo.lock ./
COPY backend/Cargo.toml backend/Cargo.toml
COPY backend/src backend/src
RUN cargo build --release --locked --manifest-path backend/Cargo.toml

FROM debian:bookworm-slim
WORKDIR /app
RUN apt-get update \
  && apt-get install -y --no-install-recommends ca-certificates \
  && rm -rf /var/lib/apt/lists/*
COPY --from=backend-builder /app/target/release/rooted /usr/local/bin/rooted
COPY --from=frontend-builder /app/frontend/dist /app/static
ENV ROOTED_BIND_ADDR=0.0.0.0:3000
ENV ROOTED_DATABASE_PATH=/data/rooted.db
ENV ROOTED_DEFAULT_SCAN_ROOTS=/scan
ENV ROOTED_STATIC_DIR=/app/static
VOLUME ["/data", "/scan"]
EXPOSE 3000
CMD ["rooted"]

