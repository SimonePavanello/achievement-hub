# Rust development toolbox used by `docker compose run --rm rust ...`.
# Lets contributors format, lint, build and test the backend with only Docker installed.

FROM rust:1-trixie

# Use the image's toolchain even though rust-toolchain.toml asks for "stable"
# (avoids downloading a second copy of the same compiler on every run).
RUN rustup component add rustfmt clippy
ENV RUSTUP_TOOLCHAIN=${RUST_VERSION} \
    CARGO_TERM_COLOR=always

WORKDIR /workspace
