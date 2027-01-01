"""Type stubs for the pyhdb_rs Rust extension module.

This file provides type hints for IDE support and static analysis.
"""

from __future__ import annotations

from collections.abc import Awaitable, Iterator, Sequence
from os import PathLike
from types import TracebackType
from typing import Any, ClassVar, Literal, NoReturn, Protocol, Self, final, type_check_only

@type_check_only
class _ArrowStreamExportable(Protocol):
    def __arrow_c_stream__(self, requested_schema: object | None = None) -> object: ...

@type_check_only
class _ArrowArrayExportable(Protocol):
    def __arrow_c_array__(self, requested_schema: object | None = None) -> object: ...

type _ArrowData = _ArrowStreamExportable | _ArrowArrayExportable

# =====================================================================
# DB-API 2.0 Module Attributes
# =====================================================================

apilevel: Literal["2.0"]
"""DB-API 2.0 compliance level."""

threadsafety: Literal[2]
"""Thread safety level: connections can be shared between threads."""

paramstyle: Literal["qmark"]
"""Parameter marker style: ? (question mark)."""

__version__: str
"""Package version string."""

# =====================================================================
# CursorHoldability
# =====================================================================

@final
class CursorHoldability:
    """Controls result set behavior across transaction boundaries.

    Determines whether cursors remain open after COMMIT or ROLLBACK operations.
    This affects how result sets behave in transaction-heavy applications.

    Example::

        from pyhdb_rs import ConnectionBuilder, CursorHoldability, TlsConfig

        conn = (ConnectionBuilder()
            .host("hana.example.com")
            .credentials("SYSTEM", "password")
            .cursor_holdability(CursorHoldability.CommitAndRollback)
            .tls(TlsConfig.with_system_roots())
            .build())

    Not an ``enum.Enum``: the class cannot be called, iterated or subscripted.
    Members compare equal to their integer value and are not hashable.
    """

    # Cursor closed on commit and rollback (default).
    None_: ClassVar[CursorHoldability]
    # Cursor held across commits.
    Commit: ClassVar[CursorHoldability]
    # Cursor held across rollbacks.
    Rollback: ClassVar[CursorHoldability]
    # Cursor held across both commit and rollback.
    CommitAndRollback: ClassVar[CursorHoldability]
    __hash__: ClassVar[None]  # type: ignore[assignment]  # unhashable at runtime
    def __eq__(self, value: object, /) -> bool: ...
    def __ne__(self, value: object, /) -> bool: ...
    def __int__(self) -> int: ...

# =====================================================================
# TlsConfig
# =====================================================================

@final
class TlsConfig:
    """TLS configuration for secure SAP HANA connections.

    Choose ONE of the factory methods to specify the certificate source.
    This class is immutable once created.

    Example::

        # Load certificates from a directory
        tls = TlsConfig.from_directory("/etc/hana/certs")

        # Load from environment variable
        tls = TlsConfig.from_environment("HANA_CA_CERT")

        # Use certificate content directly
        with open("ca.pem") as f:
            tls = TlsConfig.from_certificate(f.read())

        # Use system root certificates
        tls = TlsConfig.with_system_roots()

        # Development only: skip verification (INSECURE)
        tls = TlsConfig.insecure()
    """

    @classmethod
    def from_directory(cls, path: str | PathLike[str]) -> TlsConfig:
        """Load server certificates from PEM files in a directory.

        The directory should contain one or more `.pem` files with CA certificates.

        Args:
            path: Path to directory containing PEM certificate files.

        Returns:
            TlsConfig configured to use certificates from the directory.

        Example::

            tls = TlsConfig.from_directory("/etc/hana/certs")
        """
        ...

    @classmethod
    def from_environment(cls, env_var: str) -> TlsConfig:
        """Load server certificate from an environment variable.

        The environment variable should contain the PEM-encoded certificate content.

        Args:
            env_var: Name of environment variable containing PEM certificate.

        Returns:
            TlsConfig configured to read certificate from environment.

        Example::

            # Set HANA_CA_CERT="-----BEGIN CERTIFICATE-----..."
            tls = TlsConfig.from_environment("HANA_CA_CERT")
        """
        ...

    @classmethod
    def from_certificate(cls, pem_content: str) -> TlsConfig:
        """Use certificate directly from a PEM string.

        Args:
            pem_content: PEM-encoded certificate content.

        Returns:
            TlsConfig configured with the provided certificate.

        Example::

            with open("ca.pem") as f:
                tls = TlsConfig.from_certificate(f.read())
        """
        ...

    @classmethod
    def with_system_roots(cls) -> TlsConfig:
        """Use system root certificates (webpki-roots / mkcert.org).

        This uses the bundled Mozilla root certificates, suitable for
        connections to HANA instances with certificates signed by
        well-known certificate authorities.

        Returns:
            TlsConfig configured to use system root certificates.

        Example::

            tls = TlsConfig.with_system_roots()
        """
        ...

    @classmethod
    def insecure(cls) -> TlsConfig:
        """TLS without server certificate verification (INSECURE).

        Warning:
            This disables server certificate verification and should
            only be used for development/testing with self-signed certificates.
            Never use in production.

        Returns:
            TlsConfig configured for insecure TLS.

        Example::

            # Development only!
            tls = TlsConfig.insecure()
        """
        ...

    def __repr__(self) -> str: ...

# =====================================================================
# ConnectionBuilder
# =====================================================================

@final
class ConnectionBuilder:
    """Builder for sync SAP HANA connections with TLS support.

    Use this builder when you need:
    - TLS configuration with custom certificates
    - Programmatic connection parameters
    - Fine-grained control over connection settings

    For simple URL-based connections, use `connect()` function instead.

    Example::

        # Simple connection
        conn = (ConnectionBuilder()
            .host("hana.example.com")
            .port(30015)
            .credentials("SYSTEM", "password")
            .tls(TlsConfig.with_system_roots())
            .build())

        # TLS with custom certificates
        conn = (ConnectionBuilder()
            .host("hana.example.com")
            .credentials("SYSTEM", "password")
            .tls(TlsConfig.from_directory("/path/to/certs"))
            .build())

        # From URL with TLS override
        conn = (ConnectionBuilder.from_url("hdbsqls://user:pass@host:30015")
            .tls(TlsConfig.from_certificate(cert_pem))
            .build())
    """

    def __init__(self) -> None:
        """Create a new connection builder with default settings.

        Default port is 30015 (SAP HANA standard port).
        """
        ...

    @classmethod
    def from_url(cls, url: str) -> ConnectionBuilder:
        """Create builder from a connection URL.

        The URL provides initial values that can be overridden with builder methods.
        If the URL scheme is `hdbsqls://`, TLS with system roots is automatically enabled.
        For your own certificate authority see "TLS certificates" in the package README.

        Args:
            url: Connection URL in format `hdbsqls://user:pass@host:port[/database]`

        Returns:
            ConnectionBuilder initialized with URL values.

        Raises:
            InterfaceError: If URL is invalid or missing required components.

        Example::

            # Parse URL, then override TLS
            builder = (ConnectionBuilder.from_url("hdbsqls://user:pass@host:30015")
                .tls(TlsConfig.from_certificate(cert_pem)))
        """
        ...

    def host(self, hostname: str) -> Self:
        """Set the database host.

        Args:
            hostname: Database server hostname or IP address.

        Returns:
            Self for method chaining.
        """
        ...

    def port(self, port: int) -> Self:
        """Set the database port.

        Args:
            port: Database port (default: 30015).

        Returns:
            Self for method chaining.
        """
        ...

    def credentials(self, user: str, password: str) -> Self:
        """Set authentication credentials.

        Args:
            user: Database username.
            password: Database password.

        Returns:
            Self for method chaining.
        """
        ...

    def database(self, name: str) -> Self:
        """Set the database/tenant name.

        Args:
            name: Database or tenant name.

        Returns:
            Self for method chaining.
        """
        ...

    def tls(self, config: TlsConfig) -> Self:
        """Configure TLS for secure connection.

        Args:
            config: TLS configuration (use TlsConfig factory methods).

        Returns:
            Self for method chaining.

        Example::

            builder.tls(TlsConfig.from_directory("/path/to/certs"))
            builder.tls(TlsConfig.with_system_roots())
            builder.tls(TlsConfig.insecure())  # Development only!
        """
        ...

    def config(self, config: ConnectionConfig) -> Self:
        """Apply connection configuration (fetch_size, timeouts, etc.).

        Args:
            config: Connection configuration.

        Returns:
            Self for method chaining.

        Example::

            config = ConnectionConfig(fetch_size=50000, read_timeout=60.0)
            builder.config(config)
        """
        ...

    def autocommit(self, enabled: bool) -> Self:
        """Set auto-commit mode (default: True).

        Args:
            enabled: Whether every statement is committed on its own.

        Returns:
            Self for method chaining.
        """
        ...

    def cursor_holdability(self, holdability: CursorHoldability) -> Self:
        """Set cursor holdability for transaction behavior.

        Controls whether result set cursors remain open after COMMIT
        or ROLLBACK operations.

        Args:
            holdability: Cursor holdability setting.

        Returns:
            Self for method chaining.

        Example::

            builder.cursor_holdability(CursorHoldability.CommitAndRollback)
        """
        ...

    def network_group(self, group: str) -> Self:
        """Set network group for HANA Scale-Out/HA deployments.

        Specifies which network interface to use when connecting
        to HANA systems with multiple network configurations.

        Args:
            group: Network group name.

        Returns:
            Self for method chaining.

        Example::

            builder.network_group("internal")
        """
        ...

    def application(
        self,
        name: str,
        version: str | None = None,
        user: str | None = None,
        source: str | None = None,
    ) -> Self:
        """Set application metadata for monitoring.

        All values are set on the connection after it's established.
        Visible in SAP HANA M_CONNECTIONS system view.

        Args:
            name: Application name (required).
            version: Application version (optional).
            user: Application-level user (optional).
            source: Source location for debugging (optional).

        Returns:
            Self for method chaining.

        Example::

            conn = (ConnectionBuilder()
                .host("hana.example.com")
                .credentials("SYSTEM", "password")
                .application("OrderService", version="2.0.0", user="alice")
                .tls(TlsConfig.with_system_roots())
                .build())
        """
        ...

    def build(self) -> Connection:
        """Build and connect synchronously.

        Returns:
            Connection object.

        Raises:
            InterfaceError: If required parameters (host, credentials) not set.
            OperationalError: If connection fails.

        Example::

            conn = (ConnectionBuilder()
                .host("localhost")
                .credentials("user", "pass")
                .tls(TlsConfig.with_system_roots())
                .build())
        """
        ...

    def __repr__(self) -> str: ...

# =====================================================================
# AsyncConnectionBuilder
# =====================================================================

@final
class AsyncConnectionBuilder:
    """Builder for async SAP HANA connections with TLS support.

    Same API as `ConnectionBuilder` but produces async connections.

    Example::

        conn = await (AsyncConnectionBuilder()
            .host("hana.example.com")
            .credentials("SYSTEM", "password")
            .tls(TlsConfig.with_system_roots())
            .build())
    """

    def __init__(self) -> None:
        """Create a new async connection builder with default settings.

        Default port is 30015 (SAP HANA standard port).
        Autocommit is enabled by default.
        """
        ...

    @classmethod
    def from_url(cls, url: str) -> AsyncConnectionBuilder:
        """Create builder from a connection URL.

        The URL provides initial values that can be overridden with builder methods.
        If the URL scheme is `hdbsqls://`, TLS with system roots is automatically enabled.
        For your own certificate authority see "TLS certificates" in the package README.

        Args:
            url: Connection URL in format `hdbsqls://user:pass@host:port[/database]`

        Returns:
            AsyncConnectionBuilder initialized with URL values.

        Raises:
            InterfaceError: If URL is invalid or missing required components.
        """
        ...

    def host(self, hostname: str) -> Self:
        """Set the database host.

        Args:
            hostname: Database server hostname or IP address.

        Returns:
            Self for method chaining.
        """
        ...

    def port(self, port: int) -> Self:
        """Set the database port.

        Args:
            port: Database port (default: 30015).

        Returns:
            Self for method chaining.
        """
        ...

    def credentials(self, user: str, password: str) -> Self:
        """Set authentication credentials.

        Args:
            user: Database username.
            password: Database password.

        Returns:
            Self for method chaining.
        """
        ...

    def database(self, name: str) -> Self:
        """Set the database/tenant name.

        Args:
            name: Database or tenant name.

        Returns:
            Self for method chaining.
        """
        ...

    def tls(self, config: TlsConfig) -> Self:
        """Configure TLS for secure connection.

        Args:
            config: TLS configuration (use TlsConfig factory methods).

        Returns:
            Self for method chaining.
        """
        ...

    def config(self, config: ConnectionConfig) -> Self:
        """Apply connection configuration (fetch_size, timeouts, etc.).

        Args:
            config: Connection configuration.

        Returns:
            Self for method chaining.
        """
        ...

    def autocommit(self, enabled: bool) -> Self:
        """Set auto-commit mode (default: True).

        Args:
            enabled: Whether to enable auto-commit.

        Returns:
            Self for method chaining.
        """
        ...

    def cursor_holdability(self, holdability: CursorHoldability) -> Self:
        """Set cursor holdability for transaction behavior.

        Controls whether result set cursors remain open after COMMIT
        or ROLLBACK operations.

        Args:
            holdability: Cursor holdability setting.

        Returns:
            Self for method chaining.

        Example::

            builder.cursor_holdability(CursorHoldability.CommitAndRollback)
        """
        ...

    def network_group(self, group: str) -> Self:
        """Set network group for HANA Scale-Out/HA deployments.

        Specifies which network interface to use when connecting
        to HANA systems with multiple network configurations.

        Args:
            group: Network group name.

        Returns:
            Self for method chaining.

        Example::

            builder.network_group("internal")
        """
        ...

    def application(
        self,
        name: str,
        version: str | None = None,
        user: str | None = None,
        source: str | None = None,
    ) -> Self:
        """Set application metadata for monitoring.

        All values are set on the connection after it's established.
        Visible in SAP HANA M_CONNECTIONS system view.

        Args:
            name: Application name (required).
            version: Application version (optional).
            user: Application-level user (optional).
            source: Source location for debugging (optional).

        Returns:
            Self for method chaining.

        Example::

            conn = await (AsyncConnectionBuilder()
                .host("hana.example.com")
                .credentials("SYSTEM", "password")
                .application("OrderService", version="2.0.0", user="alice")
                .tls(TlsConfig.with_system_roots())
                .build())
        """
        ...

    def build(self) -> Awaitable[AsyncConnection]:
        """Build and connect asynchronously.

        Returns:
            Awaitable that resolves to AsyncConnection.

        Raises:
            InterfaceError: If required parameters (host, credentials) not set.
            OperationalError: If connection fails.

        Example::

            conn = await (AsyncConnectionBuilder()
                .host("localhost")
                .credentials("user", "pass")
                .tls(TlsConfig.with_system_roots())
                .build())
        """
        ...

    def __repr__(self) -> str: ...

# =====================================================================
# ArrowConfig
# =====================================================================

@final
class DecimalRounding:
    """What to do with a DECIMAL value finer than its column scale."""

    Exact: ClassVar[DecimalRounding]
    """Fail the conversion, so that no value is changed (default)."""

    HalfEven: ClassVar[DecimalRounding]
    """Round half to even at the column scale."""

    __hash__: ClassVar[None]  # type: ignore[assignment]  # unhashable at runtime
    def __eq__(self, value: object, /) -> bool: ...
    def __ne__(self, value: object, /) -> bool: ...
    def __int__(self) -> int: ...

@final
class TimestampUnit:
    """Arrow time unit of the columns that SECONDDATE and LONGDATE become."""

    Nanosecond: ClassVar[TimestampUnit]
    """Exact, from 1677-09-21 to 2262-04-11; other values fail the batch (default)."""

    Microsecond: ClassVar[TimestampUnit]
    """Years 1 to 9999; the seventh fraction digit is dropped, toward the earlier instant."""

    __hash__: ClassVar[None]  # type: ignore[assignment]  # unhashable at runtime
    def __eq__(self, value: object, /) -> bool: ...
    def __ne__(self, value: object, /) -> bool: ...
    def __int__(self) -> int: ...

@final
class ArrowConfig:
    """Configuration for Arrow-based query execution.

    Controls batch processing behavior for execute_arrow() methods.

    Example::

        from pyhdb_rs import ArrowConfig

        # Custom batch size for large result sets
        config = ArrowConfig(batch_size=10000)
        reader = conn.execute_arrow("SELECT * FROM T", config=config)
    """

    DEFAULT_BATCH_SIZE: int
    """Default batch size for Arrow conversions (65536 rows)."""

    def __new__(
        cls,
        batch_size: int = ...,
        max_lob_bytes: int | None = None,
        *,
        floating_decimal_scale: int | None = None,
        decimal_rounding: DecimalRounding = ...,
        timestamp_unit: TimestampUnit = ...,
    ) -> Self:
        """Create Arrow configuration.

        Args:
            batch_size: Number of rows per Arrow batch (default: 65536).
                Higher values reduce overhead but increase memory usage per batch.
                Recommended range: 1,000 - 100,000.
            max_lob_bytes: Largest LOB value accepted (default: unlimited).
            floating_decimal_scale: Export floating DECIMAL columns as
                Decimal128(38, scale) with a scale from 0 to 38
                (default: Decimal256(76, 38)).
            decimal_rounding: Treatment of values finer than their column scale
                (default: DecimalRounding.Exact, which fails the batch).
            timestamp_unit: Unit of SECONDDATE and LONGDATE columns
                (default: TimestampUnit.Nanosecond).

        Raises:
            ProgrammingError: If batch_size or max_lob_bytes is 0, or the scale is
                out of range.
        """
        ...

    @property
    def max_lob_bytes(self) -> int | None:
        """Largest LOB value accepted, None for unlimited."""
        ...
    @property
    def floating_decimal_scale(self) -> int | None:
        """Scale of floating DECIMAL columns as Decimal128, None for Decimal256."""
        ...
    @property
    def timestamp_unit(self) -> TimestampUnit:
        """Unit of SECONDDATE and LONGDATE columns."""
        ...
    @property
    def decimal_rounding(self) -> DecimalRounding:
        """Treatment of DECIMAL values finer than their column scale."""
        ...
    @property
    def batch_size(self) -> int:
        """Number of rows per Arrow batch."""
        ...

    def __repr__(self) -> str: ...

# =====================================================================
# ConnectionConfig
# =====================================================================

@final
class ConnectionConfig:
    """Configuration for SAP HANA connection tuning.

    Use with connect() or ConnectionPoolBuilder.config() to customize connection behavior.
    All parameters have sensible defaults matching hdbconnect behavior.

    Example::

        config = ConnectionConfig(
            fetch_size=50000,           # Larger batches for bulk reads
            lob_read_length=10_000_000, # 10MB LOB chunks
            read_timeout=60.0,          # 60 second timeout
        )
        conn = connect("hdbsqls://...", config=config)
    """

    DEFAULT_FETCH_SIZE: int
    """Default fetch size (rows per network round-trip)."""

    DEFAULT_LOB_READ_LENGTH: int
    """Default LOB read length in bytes."""

    DEFAULT_LOB_WRITE_LENGTH: int
    """Default LOB write length in bytes."""

    DEFAULT_MAX_BUFFER_SIZE: int
    """Default maximum buffer size."""

    DEFAULT_MIN_COMPRESSION_SIZE: int
    """Default minimum compression size threshold."""

    MIN_BUFFER_SIZE: int
    """Minimum buffer size (cannot go below this)."""

    DEFAULT_CACHE_CAPACITY: int
    """Default prepared statement cache size."""

    def __new__(
        cls,
        *,
        fetch_size: int | None = None,
        lob_read_length: int | None = None,
        lob_write_length: int | None = None,
        max_buffer_size: int | None = None,
        min_compression_size: int | None = None,
        read_timeout: float | None = None,
        max_cached_statements: int | None = None,
    ) -> Self:
        """Create connection configuration.

        Args:
            fetch_size: Rows fetched per network round-trip (default: 10,000).
                Higher values reduce round-trips but increase memory.
                Recommended range: 1,000 - 100,000.
            lob_read_length: Bytes (or chars for NCLOB) per LOB read (default: ~16MB).
                Controls LOB fetch chunk size.
            lob_write_length: Bytes per LOB write (default: ~16MB).
                Controls LOB upload chunk size.
            max_buffer_size: Max connection buffer size in bytes (default: 128KB).
                Oversized buffers shrink back to this after use.
            min_compression_size: Threshold for request compression (default: 400 bytes).
                Requests larger than this may be compressed.
            read_timeout: Network read timeout in seconds (default: None = no timeout).
                Connection dropped if response takes longer. 0 also means no timeout.
            max_cached_statements: Maximum prepared statements to cache per connection
                (default: 16). Set to 0 to disable caching.

        Raises:
            ProgrammingError: If any parameter is invalid.
        """
        ...

    @property
    def fetch_size(self) -> int | None:
        """Rows fetched per network round-trip (None = use default)."""
        ...

    @property
    def lob_read_length(self) -> int | None:
        """Bytes per LOB read (None = use default)."""
        ...

    @property
    def lob_write_length(self) -> int | None:
        """Bytes per LOB write (None = use default)."""
        ...

    @property
    def max_buffer_size(self) -> int | None:
        """Max connection buffer size in bytes (None = use default)."""
        ...

    @property
    def min_compression_size(self) -> int | None:
        """Threshold for request compression (None = use default)."""
        ...

    @property
    def read_timeout(self) -> float | None:
        """Network read timeout in seconds (None = no timeout)."""
        ...

    @property
    def max_cached_statements(self) -> int | None:
        """Maximum prepared statements to cache per connection (None = use default)."""
        ...

    def __repr__(self) -> str: ...

# =====================================================================
# CacheStats
# =====================================================================

@final
class CacheStats:
    """Prepared statement cache statistics.

    Example::

        stats = conn.cache_stats()
        print(f"Cache hit rate: {stats.hit_rate:.2%}")
        print(f"Size: {stats.size}/{stats.capacity}")
    """

    @property
    def size(self) -> int:
        """Current number of cached statements."""
        ...

    @property
    def capacity(self) -> int:
        """Maximum cache capacity."""
        ...

    @property
    def hits(self) -> int:
        """Total number of cache hits."""
        ...

    @property
    def misses(self) -> int:
        """Total number of cache misses."""
        ...

    @property
    def evictions(self) -> int:
        """Total number of evictions."""
        ...

    @property
    def hit_rate(self) -> float:
        """Cache hit rate (0.0 - 1.0)."""
        ...

    def __repr__(self) -> str: ...

@final
class ConnectionStatistics:
    """Connection performance statistics.

    Provides metrics for monitoring connection performance, query latency,
    and network compression efficiency.

    Example::

        stats = conn.statistics()
        print(f"Roundtrips: {stats.call_count}")
        print(f"Avg latency: {stats.avg_wait_time:.2f}ms")
        print(f"Request compression: {stats.request_compression_ratio:.1%}")
    """

    @property
    def call_count(self) -> int:
        """Number of roundtrips to the server."""
        ...

    @property
    def accumulated_wait_time(self) -> float:
        """Total accumulated wait time in milliseconds."""
        ...

    @property
    def compressed_requests_count(self) -> int:
        """Number of compressed requests."""
        ...

    @property
    def compressed_requests_compressed_size(self) -> int:
        """Total size of compressed requests in bytes."""
        ...

    @property
    def compressed_requests_uncompressed_size(self) -> int:
        """Total size of uncompressed requests in bytes."""
        ...

    @property
    def compressed_replies_count(self) -> int:
        """Number of compressed replies."""
        ...

    @property
    def compressed_replies_compressed_size(self) -> int:
        """Total size of compressed replies in bytes."""
        ...

    @property
    def compressed_replies_uncompressed_size(self) -> int:
        """Total size of uncompressed replies in bytes."""
        ...

    @property
    def avg_wait_time(self) -> float:
        """Average wait time per roundtrip in milliseconds.

        Returns 0.0 if no calls have been made.
        """
        ...

    @property
    def request_compression_ratio(self) -> float:
        """Request compression ratio (0.0-1.0, lower is better).

        Returns 1.0 (no compression) if no compressed requests.
        """
        ...

    @property
    def reply_compression_ratio(self) -> float:
        """Reply compression ratio (0.0-1.0, lower is better).

        Returns 1.0 (no compression) if no compressed replies.
        """
        ...

    def __repr__(self) -> str: ...

# =====================================================================
# Connection
# =====================================================================

@final
class Connection:
    """SAP HANA database connection.

    Thread-safe connection object supporting DB-API 2.0 operations
    and Arrow-based data transfer.

    Example::

        conn = pyhdb_rs.connect("hdbsqls://user:pass@host:30015")
        cursor = conn.cursor()
        cursor.execute("SELECT * FROM DUMMY")
        print(cursor.fetchone())
        conn.close()
    """

    @property
    def autocommit(self) -> bool:
        """Auto-commit mode (default: True)."""
        ...

    @autocommit.setter
    def autocommit(self, value: bool) -> None: ...
    @property
    def is_connected(self) -> bool:
        """Check if connection is open."""
        ...

    @property
    def fetch_size(self) -> int:
        """Current fetch size (rows per network round-trip)."""
        ...

    @fetch_size.setter
    def fetch_size(self, value: int) -> None:
        """Set fetch size at runtime.

        Raises:
            ProgrammingError: If value is 0
            OperationalError: If connection is closed
        """
        ...

    @property
    def read_timeout(self) -> float | None:
        """Current read timeout in seconds (None = no timeout)."""
        ...

    @read_timeout.setter
    def read_timeout(self, value: float | None) -> None:
        """Set read timeout at runtime.

        Args:
            value: Timeout in seconds; None or 0 disables it

        Raises:
            ProgrammingError: If value is negative, not finite, too large, or shorter
                than a nanosecond
            OperationalError: If connection is closed
        """
        ...

    @property
    def lob_read_length(self) -> int:
        """Current LOB read length."""
        ...

    @lob_read_length.setter
    def lob_read_length(self, value: int) -> None:
        """Set LOB read length at runtime.

        Raises:
            ProgrammingError: If value is 0
            OperationalError: If connection is closed
        """
        ...

    @property
    def lob_write_length(self) -> int:
        """Current LOB write length."""
        ...

    @lob_write_length.setter
    def lob_write_length(self, value: int) -> None:
        """Set LOB write length at runtime.

        Raises:
            ProgrammingError: If value is 0
            OperationalError: If connection is closed
        """
        ...

    def __new__(cls, url: str) -> Self:
        """Create a new connection.

        Args:
            url: Connection URL in format hdbsqls://user:pass@host:port. It trusts the
                bundled Mozilla roots; for your own certificate authority see "TLS
                certificates" in the package README. hdbsql:// connects without TLS.

        Raises:
            InterfaceError: If URL is invalid
            OperationalError: If connection fails
        """
        ...

    def cursor(self) -> Cursor:
        """Create a new cursor object."""
        ...

    def commit(self) -> None:
        """Commit the current transaction."""
        ...

    def rollback(self) -> None:
        """Rollback the current transaction."""
        ...

    def close(self) -> None:
        """Close the connection."""
        ...

    def is_valid(self, check_connection: bool = True) -> bool:
        """Check if connection is valid.

        Args:
            check_connection: If True (default), executes SELECT 1 FROM DUMMY
                to verify the connection is alive.

        Returns:
            True if connection is valid, False otherwise.
        """
        ...

    def execute_arrow(
        self,
        sql: str,
        config: ArrowConfig | None = None,
        *,
        parameters: Sequence[Any] | None = None,
    ) -> RecordBatchReader:
        """Execute query and return Arrow RecordBatchReader.

        This is the high-performance path for analytics workloads.
        Data is transferred zero-copy to Python Arrow/Polars.

        Args:
            sql: SQL query string
            config: Optional Arrow configuration (batch_size, etc.)
            parameters: Values for the ? placeholders, bound as by Cursor.execute()

        Returns:
            RecordBatchReader for streaming Arrow results

        Rows are fetched while the reader is consumed, and errors are raised then.
        The reader stays usable after close(); the session ends once the reader is
        released. A rollback() before the reader is exhausted can close the server
        cursor unless the cursor holdability includes rollback.

        Example::

            import polars as pl

            # With default config
            reader = conn.execute_arrow("SELECT * FROM sales")
            df = pl.DataFrame(reader)

            # With custom batch size
            config = ArrowConfig(batch_size=10000)
            reader = conn.execute_arrow("SELECT * FROM sales", config=config)
        """
        ...

    def cache_stats(self) -> CacheStats:
        """Get prepared statement cache statistics.

        Returns:
            CacheStats with size, capacity, hits, misses, evictions, hit_rate

        Example::

            stats = conn.cache_stats()
            print(f"Cache hit rate: {stats.hit_rate:.2%}")
        """
        ...

    def clear_cache(self) -> None:
        """Clear the prepared statement cache.

        Drops all cached prepared statements. Useful after schema changes
        or to free server resources.
        """
        ...

    def set_application(self, name: str) -> None:
        """Set application name for monitoring.

        Visible in SAP HANA M_CONNECTIONS view as APPLICATION column.

        Args:
            name: Application name (e.g., "MyApp v2.0").

        Raises:
            OperationalError: If connection is closed.

        Example::

            conn.set_application("OrderProcessingService")
        """
        ...

    def set_application_user(self, user: str) -> None:
        """Set application user for monitoring.

        Typically the end-user making the request, distinct from DB user.
        Visible in M_CONNECTIONS as APPLICATIONUSER.

        Args:
            user: Application-level user identifier.

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    def set_application_version(self, version: str) -> None:
        """Set application version for monitoring.

        Args:
            version: Version string (e.g., "2.3.1").

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    def set_application_source(self, source: str) -> None:
        """Set application source location for debugging.

        Args:
            source: Source identifier (e.g., "orders/process.py:42").

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    def client_info(self) -> dict[str, str]:
        """Get client context information sent to server.

        Returns:
            Dictionary of client info key-value pairs.

        Raises:
            OperationalError: If connection is closed.

        Example::

            info = conn.client_info()
            print(f"Application: {info.get('APPLICATION')}")
        """
        ...

    def connection_id(self) -> int:
        """Get connection ID assigned by SAP HANA server.

        Returns:
            Server-assigned connection ID for this session.

        Raises:
            OperationalError: If connection is closed.

        Example::

            conn_id = conn.connection_id()
            print(f"Connected with ID: {conn_id}")
        """
        ...

    def server_memory_usage(self) -> int:
        """Get current server memory usage in bytes.

        Returns the memory currently allocated for this connection on the server.

        Returns:
            Memory usage in bytes.

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    def server_processing_time(self) -> int:
        """Get cumulative server processing time in microseconds.

        Returns the total processing time for this connection on the server.

        Returns:
            Cumulative processing time in microseconds.

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    def statistics(self) -> ConnectionStatistics:
        """Get connection performance statistics.

        Returns snapshot of connection performance metrics including:
        - Roundtrip count and average latency
        - Request/reply compression ratios
        - Total accumulated wait time

        Returns:
            ConnectionStatistics object with performance metrics.

        Raises:
            OperationalError: If connection is closed.

        Example::

            stats = conn.statistics()
            print(f"Roundtrips: {stats.call_count}")
            print(f"Avg latency: {stats.avg_wait_time:.2f}ms")
            print(f"Request compression: {stats.request_compression_ratio:.1%}")
        """
        ...

    def reset_statistics(self) -> None:
        """Reset connection statistics to zero.

        Useful for measuring specific operations or time windows.

        Raises:
            OperationalError: If connection is closed.

        Example::

            conn.reset_statistics()
            # Execute some queries
            cursor.execute("SELECT * FROM USERS")
            stats = conn.statistics()
            print(f"Queries executed: {stats.call_count}")
        """
        ...

    def __enter__(self) -> Connection: ...
    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> Literal[False]: ...
    def __repr__(self) -> str: ...

# =====================================================================
# Cursor
# =====================================================================

@final
class Cursor:
    """Database cursor for executing queries.

    DB-API 2.0 compliant cursor with Arrow extensions.

    Example::

        cursor = conn.cursor()
        cursor.execute("SELECT id, name FROM users WHERE active = ?", (True,))
        for row in cursor:
            print(row)
    """

    @property
    def description(
        self,
    ) -> list[tuple[str, int, None, int | None, int | None, int | None, bool]] | None:
        """Column descriptions from the last query.

        Returns a list of 7-tuples:
        (name, type_code, display_size, internal_size, precision, scale, null_ok)
        """
        ...

    @property
    def rowcount(self) -> int:
        """Number of rows affected by the last DML operation.

        Returns -1 for SELECT, DDL and procedure calls.
        """
        ...

    @property
    def rowcounts(self) -> tuple[int, ...] | None:
        """Affected rows of each input row of the last batch, in input order.

        Set by a successful executemany or executemany_arrow, where the counts add up
        to rowcount; empty Arrow data gives (). None before any batch, after any other
        statement, after a failure, and when the server did not send exactly one count
        per row. A count of 0 means that the row changed nothing or that the server did
        not say.

        The tuple is built on the first read and then reused. Until the next statement
        the cursor keeps 4 bytes per input row, and at least 8 more once read, which
        matters for very large Arrow data.
        """
        ...

    @property
    def arraysize(self) -> int:
        """Number of rows to fetch with fetchmany()."""
        ...

    @arraysize.setter
    def arraysize(self, value: int) -> None: ...
    def execute(
        self,
        sql: str,
        parameters: Sequence[Any] | None = None,
    ) -> None:
        """Execute a SQL statement (query, DML or DDL).

        The previous result is discarded, also when the statement fails.

        Timezone-aware datetime parameters are converted to UTC. A time parameter
        with microseconds or a time zone raises DataError.

        Args:
            sql: SQL statement with ? placeholders for parameters
            parameters: Optional sequence of parameters for parameterized queries

        Raises:
            ProgrammingError: If SQL syntax is invalid or parameters is not a sequence
            OperationalError: If connection is closed
            DataError: If parameter types are invalid

        Example::

            cursor.execute("SELECT * FROM users WHERE id = ?", (123,))
            cursor.execute("INSERT INTO users (name, age) VALUES (?, ?)", ("Alice", 30))
        """
        ...

    def executemany(
        self,
        sql: str,
        seq_of_parameters: Sequence[Sequence[Any]] | None = None,
    ) -> None:
        """Execute a DML statement with multiple parameter sets.

        Args:
            sql: SQL statement with ? placeholders for parameters
            seq_of_parameters: Sequence of parameter sequences for batch operations

        Raises:
            ProgrammingError: If SQL syntax is invalid, or the rows or one of them are not
                a sequence
            OperationalError: If connection is closed
            DataError: If parameter types are invalid
            IntegrityError: If a row violates a constraint

        The message of an error starts with "row N: " if the refused row is known.

        Example::

            # Batch insert multiple rows
            cursor.executemany(
                "INSERT INTO users (name, age) VALUES (?, ?)",
                [
                    ("Alice", 30),
                    ("Bob", 25),
                    ("Charlie", 35),
                ]
            )
        """
        ...

    def executemany_arrow(self, sql: str, data: _ArrowData) -> None:
        """Execute a DML statement once per row of Arrow data.

        Columns bind to the ? placeholders in order. Rows are sent in chunks of at most
        10,000 rows or 16 MiB of converted values; under autocommit each chunk commits on
        its own, so turn autocommit off to apply all rows or none. Integer columns are
        refused for date and time parameters. Dictionary columns (pandas category, Polars
        Categorical and Enum) are bound as their values. An integer or float column value
        that a DOUBLE or REAL parameter cannot hold exactly raises DataError; decimal and
        text values are rounded to the nearest float, and raise DataError when out of their
        range. A float bound to a DECIMAL parameter is sent as its shortest round-trip
        text; NaN and infinity raise DataError. A pandas index other than the default
        arrives as an extra column; pass pyarrow.Table.from_pandas(df, preserve_index=False)
        to drop it.

        Args:
            sql: INSERT, UPSERT, REPLACE, UPDATE, DELETE or MERGE statement
            data: PyArrow, Polars or pandas (2.2+) data, or any object with
                __arrow_c_stream__ or __arrow_c_array__

        Raises:
            NotSupportedError: If a column has an unsupported Arrow type
            DataError: If a value cannot be represented in HANA
            ProgrammingError: If data is not Arrow data, the statement is not DML or the
                column count differs

        Example::

            cursor.executemany_arrow("INSERT INTO users VALUES (?, ?)", frame)
        """
        ...

    def callproc(
        self,
        procname: str,
        parameters: Sequence[Any] | None = None,
    ) -> Sequence[Any] | None:
        """Call a stored database procedure with multiple result sets support.

        DB-API 2.0 compliant stored procedure execution. Supports stored procedures
        that return multiple result sets - use nextset() to iterate through them.

        Args:
            procname: Procedure name (can include schema: "SCHEMA.PROC")
            parameters: Optional input parameters as sequence

        Returns:
            Input parameters unchanged (per DB-API 2.0 spec).
            For output values, use fetchone()/fetchall() after callproc().

        Raises:
            ProgrammingError: If procedure name is invalid or empty
            OperationalError: If connection is closed

        Example::

            # Single result set procedure
            >>> cursor.callproc("GET_USER_INFO", [user_id])
            >>> result = cursor.fetchone()

            # Multiple result sets procedure
            >>> cursor.callproc("GET_SALES_REPORT", [2024, "EMEA"])
            >>> sales_data = cursor.fetchall()  # First result set
            >>> if cursor.nextset():
            ...     forecast_data = cursor.fetchall()  # Second result set
            >>> if cursor.nextset():
            ...     trend_data = cursor.fetchall()  # Third result set

        Note:
            SAP HANA does not support OUT/INOUT parameter modification via
            prepared statements. Output values should be retrieved via
            fetchone()/fetchall() after callproc().
        """
        ...

    def nextset(self) -> bool:
        """Skip to next result set from a stored procedure.

        DB-API 2.0 optional extension for multiple result sets. Advances the cursor
        to the next result set returned by a stored procedure. Any unfetched rows
        from the current result set are discarded.

        Returns:
            True if there is another result set available, False otherwise.
            Returns False for queries executed via execute() (single result set).

        Example::

            # Procedure returning multiple result sets
            >>> cursor.callproc("GET_QUARTERLY_REPORT", [2024, "Q1"])
            >>> sales_data = cursor.fetchall()  # First result set
            >>> print(f"Sales: {len(sales_data)} rows")
            >>>
            >>> if cursor.nextset():
            ...     forecast_data = cursor.fetchall()  # Second result set
            ...     print(f"Forecasts: {len(forecast_data)} rows")
            >>>
            >>> if cursor.nextset():
            ...     trend_data = cursor.fetchall()  # Third result set
            ...     print(f"Trends: {len(trend_data)} rows")
            >>>
            >>> assert not cursor.nextset()  # No more result sets

        Note:
            - Only works with stored procedures called via callproc()
            - Regular queries via execute() always return single result set
            - Calling nextset() discards unfetched rows from current result set
            - Cursor.description reflects the current result set columns
        """
        ...

    def fetchone(self) -> tuple[Any, ...] | None:
        """Fetch the next row from the result set.

        Returns:
            Single row as tuple, or None if no more rows

        Raises:
            ProgrammingError: If there is no active result set
        """
        ...

    def fetchmany(self, size: int | None = None) -> list[tuple[Any, ...]]:
        """Fetch multiple rows from the result set.

        Args:
            size: Number of rows to fetch (defaults to arraysize)

        Returns:
            List of rows as tuples

        Raises:
            ProgrammingError: If there is no active result set
        """
        ...

    def fetchall(self) -> list[tuple[Any, ...]]:
        """Fetch all remaining rows from the result set.

        Returns:
            List of all remaining rows as tuples

        Raises:
            ProgrammingError: If there is no active result set
        """
        ...

    def close(self) -> None:
        """Close the cursor and release resources."""
        ...

    def fetch_arrow(self, config: ArrowConfig | None = None) -> RecordBatchReader:
        """Fetch remaining results as Arrow RecordBatchReader.

        Consumes the result set for zero-copy Arrow transfer. After calling this
        method, the cursor transitions to Idle state - any unfetched rows are
        consumed by the RecordBatchReader.

        Args:
            config: Optional Arrow configuration (batch_size, etc.)

        Returns:
            RecordBatchReader for streaming Arrow data

        Raises:
            ProgrammingError: If no active result set

        Note:
            When called on a cursor with multiple result sets (from callproc),
            this consumes the current result set and transitions to Idle.
            Use nextset() before fetch_arrow() to navigate to the desired result set.
        """
        ...

    def execute_arrow(
        self,
        sql: str,
        config: ArrowConfig | None = None,
        *,
        parameters: Sequence[Any] | None = None,
    ) -> RecordBatchReader:
        """Execute query and return Arrow RecordBatchReader.

        This is the high-performance path for analytics workloads.
        Data is transferred zero-copy to Python Arrow/Polars.

        Args:
            sql: SQL query string
            config: Optional Arrow configuration (batch_size, etc.)
            parameters: Values for the ? placeholders, bound as by Cursor.execute()

        Returns:
            RecordBatchReader for streaming Arrow results; it has no columns and no
            rows if the statement returns no result set (DML, DDL). Fetch and
            conversion errors are raised while the reader is consumed.

        Example::

            import polars as pl

            # With default config
            reader = cursor.execute_arrow("SELECT * FROM sales")
            df = pl.DataFrame(reader)

            # With custom batch size
            config = ArrowConfig(batch_size=10000)
            reader = cursor.execute_arrow("SELECT * FROM sales", config=config)
        """
        ...

    def __iter__(self) -> Iterator[tuple[Any, ...]]: ...
    def __next__(self) -> tuple[Any, ...]: ...
    def __enter__(self) -> Cursor: ...
    def __exit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> Literal[False]: ...
    def __repr__(self) -> str: ...

# =====================================================================
# RecordBatchReader
# =====================================================================

@final
class RecordBatchReader:
    """Arrow RecordBatch reader with PyCapsule interface.

    Implements __arrow_c_stream__ for zero-copy data transfer
    to Polars, PyArrow, pandas, and other Arrow-compatible libraries.

    Example::

        import polars as pl

        reader = conn.execute_arrow("SELECT * FROM sales")
        df = pl.DataFrame(reader)  # Zero-copy!
    """

    def to_pyarrow(self) -> Any:
        """Export to PyArrow RecordBatchReader.

        Consumes this reader.

        Returns:
            pyarrow.RecordBatchReader
        """
        ...

    def schema(self) -> Any:
        """Get the Arrow schema.

        Returns:
            pyarrow.Schema
        """
        ...

    def __arrow_c_stream__(self, requested_schema: object | None = None) -> object:
        """Export via Arrow PyCapsule interface (zero-copy).

        Implements the Arrow PyCapsule Interface for seamless integration
        with Polars, PyArrow, pandas, and other Arrow-compatible libraries.

        Note:
            This method consumes the reader. After calling, the reader
            cannot be used again.

        Args:
            requested_schema: Optional schema capsule for cast request.
                Most consumers pass None.

        Returns:
            PyCapsule containing ArrowArrayStream pointer.

        Raises:
            ProgrammingError: If reader was already consumed.

        Example::

            import polars as pl

            reader = conn.execute_arrow("SELECT * FROM sales")
            df = pl.DataFrame(reader)  # Uses __arrow_c_stream__ internally

            # Or explicitly with PyArrow
            import pyarrow as pa

            reader = conn.execute_arrow("SELECT * FROM sales")
            pa_reader = pa.RecordBatchReader.from_stream(reader)
            table = pa_reader.read_all()

        See Also:
            Arrow PyCapsule Interface: https://arrow.apache.org/docs/format/CDataInterface/PyCapsuleInterface.html
        """
        ...

    def __repr__(self) -> str: ...

# =====================================================================
# Module-level connect function
# =====================================================================

def connect(
    url: str,
    *,
    config: ConnectionConfig | None = None,
) -> Connection:
    """Connect to a SAP HANA database.

    Args:
        url: Connection URL in format hdbsqls://user:pass@host:port. It trusts the
            bundled Mozilla roots; for your own certificate authority see "TLS
            certificates" in the package README. hdbsql:// connects without TLS.
        config: Optional connection configuration for tuning performance

    Returns:
        Connection object

    Raises:
        InterfaceError: If URL is invalid
        OperationalError: If connection fails

    Example::

        conn = pyhdb_rs.connect("hdbsqls://SYSTEM:password@hana.example.com:39017")

        # With configuration
        config = ConnectionConfig(fetch_size=50000, read_timeout=60.0)
        conn = pyhdb_rs.connect("hdbsqls://...", config=config)
    """
    ...

# =====================================================================
# Exceptions (DB-API 2.0)
# =====================================================================

class Error(Exception):
    """Base class for all database errors."""

    ...

class Warning(Exception):
    """Database warning."""

    ...

class InterfaceError(Error):
    """Error related to the database interface.

    Raised for connection parameter issues, driver problems, etc.
    """

    ...

class DatabaseError(Error):
    """Error related to the database.

    Base class for data-related errors.
    """

    ...

class DataError(DatabaseError):
    """Error due to problems with processed data.

    Raised for type conversion issues, value overflow, etc.
    """

    ...

class OperationalError(DatabaseError):
    """Error related to database operation.

    Raised for connection loss, timeout, authentication failure, etc.
    """

    ...

class IntegrityError(DatabaseError):
    """Error when relational integrity is affected.

    Raised for constraint violations, duplicate keys, etc.
    """

    ...

class InternalError(DatabaseError):
    """Internal database error.

    Raised for unexpected internal errors.
    """

    ...

class ProgrammingError(DatabaseError):
    """Error in programming logic.

    Raised for SQL syntax errors, missing tables, etc.
    """

    ...

class NotSupportedError(DatabaseError):
    """Feature not supported by database.

    Raised when using features not implemented or supported.
    """

    ...

# =====================================================================
# Async support (when 'async' feature enabled)
# =====================================================================

ASYNC_AVAILABLE: bool
"""Whether async support is available."""

@final
class AsyncConnection:
    """Async SAP HANA database connection.

    Cancelling an awaitable, or letting it time out, while its request is waiting for the
    server closes the connection.
    """

    @property
    def autocommit(self) -> bool: ...
    @autocommit.setter
    def autocommit(self, value: bool) -> None: ...
    @property
    def is_connected(self) -> Awaitable[bool]: ...
    @property
    def fetch_size(self) -> Awaitable[int]: ...
    async def set_fetch_size(self, value: int) -> None: ...
    @property
    def read_timeout(self) -> Awaitable[float | None]: ...
    async def set_read_timeout(self, value: float | None) -> None: ...
    @property
    def lob_read_length(self) -> Awaitable[int]: ...
    async def set_lob_read_length(self, value: int) -> None: ...
    @property
    def lob_write_length(self) -> Awaitable[int]: ...
    async def set_lob_write_length(self, value: int) -> None: ...
    def cursor(self) -> AsyncCursor: ...
    async def close(self) -> None: ...
    async def commit(self) -> None: ...
    async def rollback(self) -> None: ...
    async def is_valid(self, check_connection: bool = True) -> bool: ...
    async def execute_arrow(
        self,
        sql: str,
        config: ArrowConfig | None = None,
        *,
        parameters: Sequence[Any] | None = None,
    ) -> RecordBatchReader: ...
    async def statistics(self) -> ConnectionStatistics: ...
    async def reset_statistics(self) -> None: ...
    async def cache_stats(self) -> CacheStats: ...
    async def clear_cache(self) -> None: ...
    async def set_application(self, name: str) -> None:
        """Set application name for monitoring.

        Visible in SAP HANA M_CONNECTIONS view as APPLICATION column.

        Args:
            name: Application name (e.g., "MyApp v2.0").

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    async def set_application_user(self, user: str) -> None:
        """Set application user for monitoring.

        Args:
            user: Application-level user identifier.

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    async def set_application_version(self, version: str) -> None:
        """Set application version for monitoring.

        Args:
            version: Version string (e.g., "2.3.1").

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    async def set_application_source(self, source: str) -> None:
        """Set application source location for debugging.

        Args:
            source: Source identifier (e.g., "orders/process.py:42").

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    async def client_info(self) -> dict[str, str]:
        """Get client context information sent to server.

        Returns:
            Dictionary of client info key-value pairs.

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    async def connection_id(self) -> int:
        """Get connection ID assigned by SAP HANA server.

        Returns:
            Server-assigned connection ID for this session.

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    async def server_memory_usage(self) -> int:
        """Get current server memory usage in bytes.

        Returns:
            Memory usage in bytes.

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    async def server_processing_time(self) -> int:
        """Get cumulative server processing time in microseconds.

        Returns:
            Cumulative processing time in microseconds.

        Raises:
            OperationalError: If connection is closed.
        """
        ...

    async def __aenter__(self) -> AsyncConnection: ...
    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> Literal[False]: ...
    def __repr__(self) -> str: ...

@final
class AsyncCursor:
    """Async database cursor."""

    @property
    def description(
        self,
    ) -> list[tuple[str, int, None, int | None, int | None, int | None, bool]] | None: ...
    @property
    def rowcount(self) -> int: ...
    @property
    def rowcounts(self) -> tuple[int, ...] | None:
        """Affected rows of each input row of the last batch; see Cursor.rowcounts."""
        ...

    @property
    def arraysize(self) -> int: ...
    @arraysize.setter
    def arraysize(self, value: int) -> None: ...
    async def execute(
        self,
        sql: str,
        parameters: Sequence[Any] | None = None,
    ) -> None: ...
    async def executemany(
        self,
        sql: str,
        seq_of_parameters: Sequence[Sequence[Any]] | None = None,
    ) -> None:
        """Execute once per row as one batch; without rows, execute once."""
        ...

    async def executemany_arrow(self, sql: str, data: _ArrowData) -> None:
        """Execute a DML statement once per row of Arrow data.

        Behaves like Cursor.executemany_arrow.
        """
        ...

    async def callproc(
        self,
        procname: str,
        parameters: Sequence[Any] | None = None,
    ) -> Sequence[Any] | None:
        """Call a stored database procedure (async).

        Args:
            procname: Procedure name (can include schema: "SCHEMA.PROC")
            parameters: Input values

        Returns:
            The input parameters unchanged. Result sets are not accessible.

        Raises:
            ProgrammingError: If procedure name is invalid

        Example::

            >>> await cursor.callproc("CLEANUP_OLD_RECORDS", [30])
        """
        ...

    def nextset(self) -> bool:
        """Skip to next result set.

        Returns:
            False (multiple result sets are not supported)
        """
        ...

    def fetchone(self) -> None: ...
    def fetchmany(self, size: int | None = None) -> None: ...
    def fetchall(self) -> None: ...
    def close(self) -> None: ...
    def __aiter__(self) -> AsyncCursor: ...
    async def __anext__(self) -> NoReturn: ...
    async def __aenter__(self) -> AsyncCursor: ...
    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> Literal[False]: ...
    def __repr__(self) -> str: ...

@final
class AcquireGuard:
    """Async context manager returned by ConnectionPool.acquire()."""

    async def __aenter__(self) -> PooledConnection: ...
    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> Literal[False]: ...
    def __repr__(self) -> str: ...

@final
class ConnectionPool:
    """Async connection pool."""

    def acquire(self) -> AcquireGuard: ...
    @property
    def status(self) -> PoolStatus: ...
    @property
    def max_size(self) -> int: ...
    async def close(self) -> None: ...
    def __repr__(self) -> str: ...

@final
class ConnectionPoolBuilder:
    """Builder for async connection pools.

    Example::

        pool = (ConnectionPoolBuilder()
            .url("hdbsqls://user:pass@host:30015")
            .max_size(20)
            .network_group("ha-group")
            .build())
    """

    def __init__(self) -> None:
        """Create a new pool builder with default settings."""
        ...

    def url(self, url: str) -> Self:
        """Set the connection URL.

        Args:
            url: Connection URL in format hdbsqls://user:pass@host:port. It trusts the
                bundled Mozilla roots; for your own certificate authority see "TLS
                certificates" in the package README. hdbsql:// connects without TLS.

        Returns:
            Self for method chaining.
        """
        ...

    def max_size(self, size: int) -> Self:
        """Set maximum pool size.

        Args:
            size: Maximum number of connections in the pool, at least 1.

        Returns:
            Self for method chaining.

        Raises:
            ProgrammingError: If size is 0.
        """
        ...

    def connection_timeout(self, seconds: int) -> Self:
        """Set the deadline of one acquisition: waiting, connecting and resetting.

        Args:
            seconds: Timeout in whole seconds, at least 1.

        Returns:
            Self for method chaining.

        Raises:
            ProgrammingError: If seconds is 0.
        """
        ...

    def config(self, config: ConnectionConfig) -> Self:
        """Apply connection configuration.

        Args:
            config: Connection configuration.

        Returns:
            Self for method chaining.
        """
        ...

    def tls(self, config: TlsConfig) -> Self:
        """Configure TLS for pool connections.

        Args:
            config: TLS configuration.

        Returns:
            Self for method chaining.
        """
        ...

    def network_group(self, group: str) -> Self:
        """Set network group for HANA Scale-Out/HA deployments.

        Args:
            group: Network group name.

        Returns:
            Self for method chaining.
        """
        ...

    def build(self) -> ConnectionPool:
        """Build the connection pool.

        Returns:
            ConnectionPool instance.

        Raises:
            InterfaceError: If URL not set.
        """
        ...

    def __repr__(self) -> str: ...

@final
class PooledConnection:
    """A connection borrowed from the pool.

    Cancelling an awaitable, or letting it time out, while its request is waiting for the
    server closes the connection, and the pool replaces it.
    """

    @property
    def fetch_size(self) -> Awaitable[int]: ...
    async def set_fetch_size(self, value: int) -> None: ...
    @property
    def read_timeout(self) -> Awaitable[float | None]: ...
    async def set_read_timeout(self, value: float | None) -> None: ...
    @property
    def lob_read_length(self) -> Awaitable[int]: ...
    async def set_lob_read_length(self, value: int) -> None: ...
    @property
    def lob_write_length(self) -> Awaitable[int]: ...
    async def set_lob_write_length(self, value: int) -> None: ...
    async def execute_arrow(
        self,
        sql: str,
        config: ArrowConfig | None = None,
        *,
        parameters: Sequence[Any] | None = None,
    ) -> RecordBatchReader: ...
    async def statistics(self) -> ConnectionStatistics: ...
    async def reset_statistics(self) -> None: ...
    def cursor(self) -> AsyncCursor: ...
    async def commit(self) -> None: ...
    async def rollback(self) -> None: ...
    async def is_valid(self, check_connection: bool = True) -> bool: ...
    async def cache_stats(self) -> CacheStats: ...
    async def clear_cache(self) -> None: ...
    async def set_application(self, name: str) -> None:
        """Set application name for monitoring.

        Visible in SAP HANA M_CONNECTIONS view as APPLICATION column.

        Args:
            name: Application name (e.g., "MyApp v2.0").

        Raises:
            OperationalError: If connection is closed or returned to pool.
        """
        ...

    async def set_application_user(self, user: str) -> None:
        """Set application user for monitoring.

        Args:
            user: Application-level user identifier.

        Raises:
            OperationalError: If connection is closed or returned to pool.
        """
        ...

    async def set_application_version(self, version: str) -> None:
        """Set application version for monitoring.

        Args:
            version: Version string (e.g., "2.3.1").

        Raises:
            OperationalError: If connection is closed or returned to pool.
        """
        ...

    async def set_application_source(self, source: str) -> None:
        """Set application source location for debugging.

        Args:
            source: Source identifier (e.g., "orders/process.py:42").

        Raises:
            OperationalError: If connection is closed or returned to pool.
        """
        ...

    async def client_info(self) -> dict[str, str]:
        """Get client context information sent to server.

        Returns:
            Dictionary of client info key-value pairs.

        Raises:
            OperationalError: If connection is closed or returned to pool.
        """
        ...

    async def connection_id(self) -> int:
        """Get connection ID assigned by SAP HANA server.

        Returns:
            Server-assigned connection ID for this session.

        Raises:
            OperationalError: If connection is closed or returned to pool.
        """
        ...

    async def server_memory_usage(self) -> int:
        """Get current server memory usage in bytes.

        Returns:
            Memory usage in bytes.

        Raises:
            OperationalError: If connection is closed or returned to pool.
        """
        ...

    async def server_processing_time(self) -> int:
        """Get cumulative server processing time in microseconds.

        Returns:
            Cumulative processing time in microseconds.

        Raises:
            OperationalError: If connection is closed or returned to pool.
        """
        ...

    async def __aenter__(self) -> PooledConnection: ...
    async def __aexit__(
        self,
        exc_type: type[BaseException] | None,
        exc_val: BaseException | None,
        exc_tb: TracebackType | None,
    ) -> Literal[False]: ...
    def __repr__(self) -> str: ...

@final
class PoolStatus:
    """Pool status information."""

    @property
    def size(self) -> int: ...
    @property
    def available(self) -> int: ...
    @property
    def max_size(self) -> int: ...
    def __repr__(self) -> str: ...
