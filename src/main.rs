use std::path::PathBuf;

use asic_rs_mcp::{AppConfig, AsicRsMcpServer};
use clap::Parser;
use tracing_subscriber::{layer::SubscriberExt, util::SubscriberInitExt};

#[derive(Debug, Clone, clap::ValueEnum)]
enum Transport {
    /// MCP over stdin/stdout (default; Claude Desktop, Cursor)
    Stdio,
    /// MCP Streamable HTTP (requires `--features http` at build time)
    #[cfg(feature = "http")]
    Http,
}

#[derive(Debug, Parser)]
#[command(name = "asic-rs-mcp", about = "MCP server for asic-rs miner management")]
struct Cli {
    /// Path to TOML configuration file
    #[arg(long, short = 'c')]
    config: Option<PathBuf>,

    /// MCP transport: stdio or streamable HTTP
    #[arg(long, value_enum, default_value_t = Transport::Stdio)]
    transport: Transport,

    /// Force read-only mode (overrides config)
    #[arg(long)]
    read_only: bool,

    /// HTTP listen address override (e.g. 127.0.0.1:8080)
    #[arg(long)]
    bind: Option<String>,

    /// HTTP bearer token override (prefer http.token_env in config)
    #[arg(long, env = "ASIC_RS_MCP_HTTP_TOKEN")]
    http_token: Option<String>,
}

#[cfg(feature = "otel")]
struct OtelGuard {
    provider: opentelemetry_sdk::trace::TracerProvider,
}

#[cfg(feature = "otel")]
impl Drop for OtelGuard {
    fn drop(&mut self) {
        if let Err(err) = self.provider.shutdown() {
            eprintln!("failed to shutdown OpenTelemetry provider: {err}");
        }
    }
}

#[cfg(feature = "otel")]
fn init_tracing(
    telemetry: &asic_rs_mcp::config::TelemetryConfig,
) -> anyhow::Result<Option<OtelGuard>> {
    let env_filter = tracing_subscriber::EnvFilter::try_from_default_env()
        .unwrap_or_else(|_| "info".into());
    let fmt_layer = tracing_subscriber::fmt::layer().with_writer(std::io::stderr);

    use opentelemetry::KeyValue;
    use opentelemetry::trace::TracerProvider as _;
    use opentelemetry_otlp::WithExportConfig;
    use opentelemetry_sdk::{
        Resource,
        trace::{RandomIdGenerator, Sampler, TracerProvider},
    };
    use tracing_opentelemetry::OpenTelemetryLayer;

    if telemetry.enabled {
        let exporter = opentelemetry_otlp::SpanExporter::builder()
            .with_tonic()
            .with_endpoint(telemetry.endpoint.clone())
            .build()?;

        let sampler = if telemetry.sample_ratio >= 1.0 {
            Sampler::AlwaysOn
        } else if telemetry.sample_ratio <= 0.0 {
            Sampler::AlwaysOff
        } else {
            Sampler::TraceIdRatioBased(telemetry.sample_ratio)
        };

        let provider = TracerProvider::builder()
            .with_batch_exporter(exporter, opentelemetry_sdk::runtime::Tokio)
            .with_sampler(sampler)
            .with_id_generator(RandomIdGenerator::default())
            .with_resource(Resource::new([KeyValue::new(
                "service.name",
                telemetry.service_name.clone(),
            )]))
            .build();

        let tracer = provider.tracer("asic-rs-mcp");
        let otel_layer = OpenTelemetryLayer::new(tracer);

        tracing_subscriber::registry()
            .with(env_filter)
            .with(fmt_layer)
            .with(otel_layer)
            .init();

        return Ok(Some(OtelGuard { provider }));
    }

    tracing_subscriber::registry()
        .with(env_filter)
        .with(fmt_layer)
        .init();

    Ok(None)
}

#[cfg(not(feature = "otel"))]
fn init_tracing(
    _telemetry: &asic_rs_mcp::config::TelemetryConfig,
) -> anyhow::Result<()> {
    tracing_subscriber::registry()
        .with(
            tracing_subscriber::EnvFilter::try_from_default_env()
                .unwrap_or_else(|_| "info".into()),
        )
        .with(tracing_subscriber::fmt::layer().with_writer(std::io::stderr))
        .init();

    Ok(())
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let mut config = if let Some(path) = &cli.config {
        AppConfig::from_file(path)?
    } else {
        AppConfig::default()
    };

    if cli.read_only {
        config.gates.read_only = true;
    }

    #[cfg(feature = "otel")]
    let _otel = init_tracing(&config.telemetry)?;

    #[cfg(not(feature = "otel"))]
    init_tracing(&config.telemetry)?;

    let server = AsicRsMcpServer::new(config.clone());

    match cli.transport {
        Transport::Stdio => run_stdio(server).await,
        #[cfg(feature = "http")]
        Transport::Http => {
            asic_rs_mcp::http_transport::run(
                server,
                &config.http,
                cli.bind.as_deref(),
                cli.http_token.as_deref(),
            )
            .await
        }
    }
}

#[cfg(feature = "stdio")]
async fn run_stdio(server: AsicRsMcpServer) -> anyhow::Result<()> {
    use rmcp::{ServiceExt, transport::stdio};

    tracing::info!("starting asic-rs-mcp on stdio transport");
    let service = server.serve(stdio()).await?;
    service.waiting().await?;
    Ok(())
}

#[cfg(not(feature = "stdio"))]
async fn run_stdio(_server: AsicRsMcpServer) -> anyhow::Result<()> {
    anyhow::bail!("stdio transport is disabled; rebuild with --features stdio")
}
