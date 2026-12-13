# syntax=docker/dockerfile:1.7
#
# AchievementHub API image. Build context: repository root.
#   docker build -f docker/api.Dockerfile -t achievement-hub/api .

FROM rust:1-trixie AS builder
WORKDIR /app

# rust-toolchain.toml is intentionally not copied: the image's stable toolchain is used as is.
COPY Cargo.toml Cargo.lock ./
COPY crates ./crates
COPY migrations ./migrations
COPY mappings ./mappings

RUN --mount=type=cache,target=/usr/local/cargo/registry,sharing=locked \
    --mount=type=cache,target=/app/target,sharing=locked \
    cargo build --release --locked --bin achievement-hub \
    && cp target/release/achievement-hub /usr/local/bin/achievement-hub

FROM debian:trixie-slim AS runtime

RUN apt-get update \
    && apt-get install -y --no-install-recommends ca-certificates curl \
    && rm -rf /var/lib/apt/lists/* \
    && useradd --system --uid 10001 --no-create-home --shell /usr/sbin/nologin achievementhub

COPY --from=builder /usr/local/bin/achievement-hub /usr/local/bin/achievement-hub

USER 10001:10001
ENV AH_BIND_ADDRESS=0.0.0.0:8080 \
    AH_LOG_FORMAT=json
EXPOSE 8080

HEALTHCHECK --interval=15s --timeout=3s --start-period=20s --retries=3 \
    CMD ["curl", "-fsS", "http://127.0.0.1:8080/health/live"]

ENTRYPOINT ["/usr/local/bin/achievement-hub"]
