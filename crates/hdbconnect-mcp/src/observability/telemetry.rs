//! OpenTelemetry initialization

use opentelemetry::KeyValue;
use opentelemetry::trace::TracerProvider;
use opentelemetry_otlp::WithExportConfig;
use opentelemetry_sdk::Resource;
use opentelemetry_sdk::trace::SdkTracerProvider;
use tracing_subscriber::filter::filter_fn;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer};

use super::fmt_layer;
use crate::Result;
use crate::config::{RedactedEndpoint, TelemetryConfig, redacted_endpoint};

static TRACER_PROVIDER: std::sync::OnceLock<SdkTracerProvider> = std::sync::OnceLock::new();

/// Initialize OpenTelemetry tracing
pub fn init_telemetry(config: &TelemetryConfig) -> Result<()> {
    // `log_level` already reflects `RUST_LOG` and the command line, in that order.
    let filter = EnvFilter::new(config.log_level.as_str());

    // Build subscriber with optional OTLP layer
    if let Some(ref endpoint) = config.otlp_endpoint {
        let resource = Resource::builder()
            .with_service_name(config.service_name.clone())
            .with_attribute(KeyValue::new("service.version", env!("CARGO_PKG_VERSION")))
            .build();

        let exporter = opentelemetry_otlp::SpanExporter::builder()
            .with_tonic()
            .with_endpoint(endpoint)
            .build()
            .map_err(|e| {
                let shown = redacted_endpoint(endpoint);
                // The error quotes the endpoint, so it is shown only if nothing of that is hidden.
                let cause = match &shown {
                    RedactedEndpoint::Whole(_) => e.to_string(),
                    RedactedEndpoint::Unparsable(reason) => reason.to_string(),
                    RedactedEndpoint::Partial(_) => {
                        "the reason is withheld, as it can quote the secrets of the endpoint"
                            .to_owned()
                    }
                };
                crate::ConfigError::unusable(
                    format!("Failed to create OTLP exporter for {shown}"),
                    cause,
                )
            })?;

        let provider = SdkTracerProvider::builder()
            .with_resource(resource)
            .with_batch_exporter(exporter)
            .build();

        let tracer = provider.tracer(config.service_name.clone());

        // Store provider for shutdown
        let _ = TRACER_PROVIDER.set(provider);

        // Log messages may quote SQL or a database error, so only spans leave the process.
        #[expect(
            clippy::redundant_closure_for_method_calls,
            reason = "the method path is not general over the metadata lifetime"
        )]
        let only_spans = filter_fn(|metadata| metadata.is_span());
        let otel_layer = tracing_opentelemetry::layer()
            .with_tracer(tracer)
            .with_filter(only_spans);

        tracing_subscriber::registry()
            .with(filter)
            .with(fmt_layer(config))
            .with(otel_layer)
            .init();

        tracing::info!(
            "OpenTelemetry initialized with endpoint: {}",
            redacted_endpoint(endpoint)
        );
        if lacks_scheme(endpoint) {
            tracing::warn!(
                "The OTLP endpoint has no scheme, so the exporter connects with TLS unless \
                 OTEL_EXPORTER_OTLP_TRACES_INSECURE, or if that is unset \
                 OTEL_EXPORTER_OTLP_INSECURE, is true; write it with http:// or https://"
            );
        }
    } else {
        tracing_subscriber::registry()
            .with(filter)
            .with(fmt_layer(config))
            .init();

        tracing::debug!("OpenTelemetry disabled (no endpoint configured)");
    }

    Ok(())
}

/// Whether the exporter chooses the transport of `endpoint` itself.
///
/// This is the rule of `opentelemetry-otlp`: a scheme is written only if `://` comes before
/// any path, query or fragment. Parsing as a URL would read `localhost` of `localhost:4317`
/// as a scheme.
fn lacks_scheme(endpoint: &str) -> bool {
    !endpoint.is_empty()
        && endpoint
            .split_once("://")
            .is_none_or(|(scheme, _)| scheme.contains(['/', '?', '#']))
}

/// Shutdown OpenTelemetry and flush pending traces
pub fn shutdown_telemetry() {
    if let Some(provider) = TRACER_PROVIDER.get()
        && let Err(e) = provider.shutdown()
    {
        tracing::warn!("Failed to shutdown tracer provider: {e:?}");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_scheme_is_judged_as_the_exporter_judges_it() {
        for endpoint in [
            "127.0.0.1:4317",
            "localhost:4317",
            "collector",
            "collector:4317/path://x",
        ] {
            assert!(lacks_scheme(endpoint), "{endpoint}");
        }
        for endpoint in [
            "http://127.0.0.1:4317",
            "https://collector",
            "unix:///tmp/otlp",
            "",
        ] {
            assert!(!lacks_scheme(endpoint), "{endpoint}");
        }
    }
}
