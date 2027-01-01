FROM rust:slim AS builder
RUN apt-get update && apt-get install -y gcc-aarch64-linux-gnu && rm -rf /var/lib/apt/lists/*
RUN rustup target add aarch64-unknown-none
WORKDIR /app
COPY . .
RUN cargo build --release

FROM debian:bookworm-slim
RUN apt-get update && apt-get install -y python3 qemu-system-arm coreutils && rm -rf /var/lib/apt/lists/*
WORKDIR /app
COPY --from=builder /app/target/aarch64-unknown-none/release/nova-kernel ./target/aarch64-unknown-none/release/nova-kernel
COPY demo/ ./demo/
EXPOSE 8080
CMD ["python3", "demo/server.py"]
