# syntax=docker/dockerfile:1.7

# ---- Stage 1: Build React + Vite Dashboard ----
FROM node:22-bookworm-slim AS web-builder
WORKDIR /build/web
COPY web/package.json web/package-lock.json* ./
RUN if [ -f package-lock.json ]; then npm ci; else npm install; fi
COPY web/ ./
RUN npm run build

# ---- Stage 2: Build Rust Workspace (Ubuntu 24.04 glibc parity) ----
FROM ubuntu:24.04 AS rust-builder
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      build-essential \
      protobuf-compiler \
      pkg-config \
      libssl-dev \
      curl \
      ca-certificates \
    && rm -rf /var/lib/apt/lists/*

ENV RUSTUP_HOME=/usr/local/rustup \
    CARGO_HOME=/usr/local/cargo \
    PATH=/usr/local/cargo/bin:$PATH
RUN curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs \
      | sh -s -- -y --profile minimal --default-toolchain stable

WORKDIR /build
COPY Cargo.toml Cargo.lock* ./
COPY crates/ ./crates/
RUN cargo build --release --workspace

# ---- Stage 3: Minimal Production Runtime ----
FROM ubuntu:24.04 AS runtime
ENV DEBIAN_FRONTEND=noninteractive
RUN apt-get update && apt-get install -y --no-install-recommends \
      g++ \
      python3 \
      rustc \
      ca-certificates \
      curl \
    && rm -rf /var/lib/apt/lists/*

WORKDIR /app
COPY --from=rust-builder /build/target/release/reactor-worker /usr/local/bin/reactor-worker
COPY --from=rust-builder /build/target/release/reactor-gateway /usr/local/bin/reactor-gateway
COPY --from=web-builder /build/web/dist /app/web/dist
COPY scripts/delegate_cgroup.sh /app/scripts/delegate_cgroup.sh
COPY scripts/docker-entrypoint.sh /usr/local/bin/docker-entrypoint.sh
RUN sed -i 's/\r$//' /usr/local/bin/docker-entrypoint.sh /app/scripts/delegate_cgroup.sh \
    && chmod +x /usr/local/bin/docker-entrypoint.sh /app/scripts/delegate_cgroup.sh

ENV REACTOR_WORKER_ADDR=0.0.0.0:50051 \
    REACTOR_GATEWAY_ADDR=0.0.0.0:8080 \
    REACTOR_WORKER_URL=http://127.0.0.1:50051 \
    REACTOR_STATIC_DIR=/app/web/dist \
    REACTOR_CGROUP_ROOT=/sys/fs/cgroup/reactorgrid \
    REACTOR_WORK_ROOT=/tmp/reactorgrid \
    RUST_LOG=info

EXPOSE 8080 50051
ENTRYPOINT ["/usr/local/bin/docker-entrypoint.sh"]
CMD ["reactor-gateway"]
