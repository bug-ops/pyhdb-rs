# Build stage (the toolchain must satisfy rust-version in Cargo.toml)
FROM rust:1.100-bookworm@sha256:ee8a3230f0354f37138a93947f3e75893448215e160623e125340aa2da114b1d AS builder
WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/

# Cache mounts keep dependencies between builds; the binary is copied out of the mount.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --locked --release -p hdbconnect-mcp --features http,telemetry && \
    cp target/release/hdbconnect-mcp /usr/local/bin/

# Runtime stage
FROM debian:bookworm-slim@sha256:8fc23199a66929a35c183c2592c022cd5a99f07fd512fc0e1b9cee4b7329fe2c
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl && \
    rm -rf /var/lib/apt/lists/*

COPY --from=builder /usr/local/bin/hdbconnect-mcp /usr/local/bin/

# Create entrypoint script with security warnings
RUN printf '#!/bin/sh\n\
if [ "$MCP_HTTP_HOST" = "0.0.0.0" ] || [ "$MCP_HTTP_HOST" = "::" ]; then\n\
  echo "WARNING: Binding to all interfaces ($MCP_HTTP_HOST). Ensure proper network security." >&2\n\
  if [ -z "$MCP_HTTP_BEARER_TOKEN" ]; then\n\
    echo "SECURITY WARNING: No authentication configured (MCP_HTTP_BEARER_TOKEN not set)." >&2\n\
    echo "Set MCP_HTTP_BEARER_TOKEN environment variable for production use." >&2\n\
  fi\n\
fi\n\
exec hdbconnect-mcp "$@"\n' > /entrypoint.sh && chmod +x /entrypoint.sh

# Non-root user
RUN useradd -r -u 1000 mcp
USER mcp

# Default to localhost for security; use 0.0.0.0 only with proper authentication
ENV MCP_TRANSPORT=http
ENV MCP_HTTP_HOST=127.0.0.1
ENV MCP_HTTP_PORT=8080
ENV RUST_LOG=info

EXPOSE 8080

HEALTHCHECK --interval=30s --timeout=3s --start-period=5s --retries=3 \
    CMD curl -f http://localhost:8080/health || exit 1

ENTRYPOINT ["/entrypoint.sh"]
