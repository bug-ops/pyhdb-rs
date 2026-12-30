# Build stage (the toolchain must satisfy rust-version in Cargo.toml)
FROM rust:1.100-trixie@sha256:d8efef4176c256ac3b3a94cb964ce570e37906df5a818b4e8a0993a886b5932f AS builder
WORKDIR /build

COPY Cargo.toml Cargo.lock ./
COPY crates/ crates/

# Cache mounts keep dependencies between builds; the binary is copied out of the mount.
RUN --mount=type=cache,target=/usr/local/cargo/registry \
    --mount=type=cache,target=/build/target \
    cargo build --locked --release -p hdbconnect-mcp --features http,telemetry,metrics,auth && \
    cp target/release/hdbconnect-mcp /usr/local/bin/

# Runtime stage
FROM debian:trixie-slim@sha256:faa19aad47c2bab02ff384beff2e98af8a452d6a089015a639b502e123d48979
RUN apt-get update && \
    apt-get install -y --no-install-recommends ca-certificates curl && \
    rm -rf /var/lib/apt/lists/*

COPY --from=builder /usr/local/bin/hdbconnect-mcp /usr/local/bin/
COPY LICENSE-APACHE LICENSE-MIT /usr/share/doc/hdbconnect-mcp/

# `source` links the ghcr.io package; the MCP Registry matches the server name with server.json.
LABEL org.opencontainers.image.source="https://github.com/bug-ops/pyhdb-rs" \
      org.opencontainers.image.description="MCP server for SAP HANA" \
      org.opencontainers.image.licenses="Apache-2.0 OR MIT" \
      io.modelcontextprotocol.server.name="io.github.bug-ops/hdbconnect-mcp"

# Create entrypoint script with security warnings
RUN printf '#!/bin/sh\n\
if [ "$MCP_HTTP_HOST" = "0.0.0.0" ] || [ "$MCP_HTTP_HOST" = "::" ]; then\n\
  echo "WARNING: Binding to all interfaces ($MCP_HTTP_HOST). Ensure proper network security." >&2\n\
  if [ -z "$MCP_HTTP_BEARER_TOKEN$MCP_HTTP_BEARER_TOKEN_FILE$MCP_AUTH_ISSUER" ]; then\n\
    echo "SECURITY WARNING: No authentication configured in the environment." >&2\n\
    echo "Set MCP_HTTP_BEARER_TOKEN_FILE or the MCP_AUTH_* settings for production use." >&2\n\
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
