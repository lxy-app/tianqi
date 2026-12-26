FROM rust:1.95.0-bookworm AS gateway-builder

WORKDIR /build
COPY Cargo.toml Cargo.lock rust-toolchain.toml ./
COPY crates ./crates
RUN cargo build --release --locked --package tianqi-gateway

FROM node:22-bookworm-slim AS web-builder

WORKDIR /build
RUN corepack enable && corepack prepare pnpm@10.12.3 --activate
COPY web/package.json web/pnpm-lock.yaml ./
RUN pnpm install --frozen-lockfile
COPY web ./
RUN pnpm build

# Optional same-origin SPA and reverse-proxy image. Build with --target web.
FROM nginxinc/nginx-unprivileged:1.28-alpine AS web

COPY --chown=101:101 deploy/nginx.container.conf /etc/nginx/nginx.conf
COPY --from=web-builder /build/dist /usr/share/nginx/html

EXPOSE 8080
HEALTHCHECK --interval=30s --timeout=5s --start-period=15s --retries=3 \
    CMD wget -q -O /dev/null http://127.0.0.1:8080/healthz || exit 1

# Default target: the gateway only. Configuration and secrets are mounted at runtime.
FROM debian:bookworm-slim AS gateway

RUN apt-get update \
    && apt-get install --yes --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && groupadd --system --gid 10001 tianqi \
    && useradd --system --uid 10001 --gid tianqi --no-create-home --home-dir /nonexistent tianqi

COPY --from=gateway-builder /build/target/release/tianqi-gateway /usr/local/bin/tianqi-gateway

USER 10001:10001
WORKDIR /etc/tianqi

EXPOSE 9090
HEALTHCHECK --interval=30s --timeout=5s --start-period=30s --retries=3 \
    CMD curl --fail --silent --show-error http://127.0.0.1:9090/healthz || exit 1

ENTRYPOINT ["/usr/local/bin/tianqi-gateway"]
