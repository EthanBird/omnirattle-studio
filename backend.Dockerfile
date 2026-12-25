FROM rust:1.85-bookworm AS builder
WORKDIR /build
COPY Cargo.toml Cargo.lock ./
COPY agent-core ./agent-core
COPY compute-fabric ./compute-fabric
COPY cartridges ./cartridges
COPY vendor ./vendor
COPY web-gateway ./web-gateway
RUN cargo build --ignore-rust-version --release -p omnirattle-web-gateway && \
    cargo build --manifest-path vendor/fastcolab/Cargo.toml --release --locked

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y --no-install-recommends \
    ca-certificates nodejs ffmpeg libssl3 openssh-client && \
    rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=builder /build/target/release/omnirattle-web-gateway /usr/local/bin/omnirattle-web-gateway
COPY --from=builder /build/vendor/fastcolab/target/release/fastcolab /usr/local/bin/fastcolab
COPY web-gateway/database /app/web-gateway/database
ENV OMNIRATTLE_BIND=0.0.0.0:8787
ENV OMNIRATTLE_CORS_ORIGIN=*
EXPOSE 8787
CMD ["/usr/local/bin/omnirattle-web-gateway"]
