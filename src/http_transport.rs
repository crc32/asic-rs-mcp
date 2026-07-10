//! Streamable HTTP transport (MCP 2025-11-25) with bearer-token authentication.
//!
//! TLS is intentionally not terminated in-process. Use a reverse proxy (Caddy, nginx)
//! or an encrypted overlay network (Tailscale) when exposing beyond loopback.

use std::{net::SocketAddr, sync::Arc, time::Duration};

use axum::{
    Router,
    body::Body,
    http::{Request, Response, StatusCode, header::AUTHORIZATION},
    middleware::{self, Next},
    response::IntoResponse,
};
use rmcp::transport::streamable_http_server::{
    StreamableHttpServerConfig, StreamableHttpService,
    session::local::LocalSessionManager,
};
use secrecy::{ExposeSecret, SecretString};
use subtle::ConstantTimeEq;
use tokio_util::sync::CancellationToken;

use crate::{AsicRsMcpServer, config::HttpConfig};

pub async fn run(
    server: AsicRsMcpServer,
    http: &HttpConfig,
    bind_override: Option<&str>,
    token_override: Option<&str>,
) -> anyhow::Result<()> {
    let bind = bind_override
        .filter(|value| !value.is_empty())
        .map(str::to_owned)
        .unwrap_or_else(|| http.effective_bind());
    let path = http.effective_path();
    let token = http.resolved_token(token_override)?;
    let token = Arc::new(SecretString::from(token.to_owned()));

    warn_if_insecure_bind(&bind);

    let listener = tokio::net::TcpListener::bind(&bind)
        .await
        .map_err(|err| anyhow::anyhow!("failed to bind HTTP listener on {bind}: {err}"))?;
    let bound_addr = listener.local_addr().map_err(|err| {
        anyhow::anyhow!("failed to read bound address for {bind}: {err}")
    })?;

    let cancellation = CancellationToken::new();
    let streamable_config = build_streamable_config(http, &bind, cancellation.clone());

    let mcp_service = StreamableHttpService::new(
        move || Ok(server.clone()),
        Arc::new(LocalSessionManager::default()),
        streamable_config,
    );

    let router = Router::new()
        .nest_service(&path, mcp_service)
        .layer(middleware::from_fn_with_state(token, bearer_auth_middleware));

    tracing::info!(
        transport = "streamable-http",
        bind = %bound_addr,
        path = %path,
        stateful = http.stateful_mode(),
        json_response = http.json_response_mode(),
        "starting MCP streamable HTTP server (TLS not in-process; use reverse proxy or Tailscale for encryption)"
    );

    let shutdown = cancellation.clone();
    tokio::spawn(async move {
        if shutdown_on_signal().await {
            tracing::info!("shutdown signal received, stopping HTTP server");
            shutdown.cancel();
        }
    });

    axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            cancellation.cancelled().await;
        })
        .await
        .map_err(|err| anyhow::anyhow!("HTTP server exited with error: {err}"))?;

    Ok(())
}

fn build_streamable_config(
    http: &HttpConfig,
    bind: &str,
    cancellation: CancellationToken,
) -> StreamableHttpServerConfig {
    let mut config = StreamableHttpServerConfig::default()
        .with_stateful_mode(http.stateful_mode())
        .with_json_response(http.json_response_mode())
        .with_cancellation_token(cancellation)
        .with_sse_keep_alive(Some(Duration::from_secs(15)))
        .with_sse_retry(Some(Duration::from_secs(3)));

    if let Some(hosts) = &http.allowed_hosts {
        if hosts.is_empty() {
            config = config.disable_allowed_hosts();
        } else {
            config = config.with_allowed_hosts(hosts.iter().cloned());
        }
    } else if is_wildcard_bind(bind) {
        tracing::warn!(
            bind = bind,
            "binding to all interfaces without http.allowed_hosts; disabling Host header validation — rely on bearer token and network isolation"
        );
        config = config.disable_allowed_hosts();
    } else {
        config = config.with_allowed_hosts(default_allowed_hosts(bind));
    }

    if let Some(origins) = &http.allowed_origins {
        if origins.is_empty() {
            config = config.disable_allowed_origins();
        } else {
            config = config.with_allowed_origins(origins.iter().cloned());
        }
    }

    config
}

fn default_allowed_hosts(bind: &str) -> Vec<String> {
    let mut hosts = vec![bind.to_owned(), "localhost".into(), "127.0.0.1".into(), "::1".into()];
    if let Some((host, port)) = bind.rsplit_once(':') {
        hosts.push(format!("localhost:{port}"));
        if host != "localhost" && host != "127.0.0.1" && host != "::1" {
            hosts.push(host.to_owned());
        }
    }
    hosts.sort();
    hosts.dedup();
    hosts
}

fn is_wildcard_bind(bind: &str) -> bool {
    bind.starts_with("0.0.0.0:") || bind == "0.0.0.0" || bind.starts_with("[::]:") || bind == "[::]"
}

fn is_loopback_addr(addr: &SocketAddr) -> bool {
    match addr {
        SocketAddr::V4(v4) => v4.ip().is_loopback(),
        SocketAddr::V6(v6) => v6.ip().is_loopback(),
    }
}

fn warn_if_insecure_bind(bind: &str) {
    let Ok(addr) = bind.parse::<SocketAddr>() else {
        tracing::warn!(
            bind = bind,
            "could not parse bind address; ensure HTTP is only reachable on a trusted network"
        );
        return;
    };

    if is_loopback_addr(&addr) {
        return;
    }

    tracing::warn!(
        bind = %addr,
        "HTTP transport is bound beyond loopback without in-process TLS. \
         Restrict network access (miner VLAN, Tailscale, firewall) and terminate TLS at a reverse proxy, \
         or accept Tailscale's wire-level encryption as transport security."
    );
}

async fn bearer_auth_middleware(
    token: axum::extract::State<Arc<SecretString>>,
    request: Request<Body>,
    next: Next,
) -> Response<Body> {
    let authorized = request
        .headers()
        .get(AUTHORIZATION)
        .and_then(|value| value.to_str().ok())
        .is_some_and(|header| bearer_tokens_equal(header, token.expose_secret()));

    if authorized {
        next.run(request).await
    } else {
        (
            StatusCode::UNAUTHORIZED,
            "Unauthorized: valid Bearer token required",
        )
            .into_response()
    }
}

fn bearer_tokens_equal(header: &str, expected: &str) -> bool {
    let Some(provided) = header.strip_prefix("Bearer ") else {
        return false;
    };
    provided
        .as_bytes()
        .ct_eq(expected.as_bytes())
        .into()
}

async fn shutdown_on_signal() -> bool {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};

        let mut interrupt = match signal(SignalKind::interrupt()) {
            Ok(signal) => signal,
            Err(err) => {
                tracing::warn!("failed to register SIGINT handler: {err}");
                return false;
            }
        };
        let mut terminate = match signal(SignalKind::terminate()) {
            Ok(signal) => signal,
            Err(err) => {
                tracing::warn!("failed to register SIGTERM handler: {err}");
                return false;
            }
        };

        tokio::select! {
            _ = interrupt.recv() => true,
            _ = terminate.recv() => true,
        }
    }

    #[cfg(not(unix))]
    {
        tokio::signal::ctrl_c().await.is_ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_tokens_equal_accepts_valid_header() {
        assert!(bearer_tokens_equal(
            "Bearer secret-token",
            "secret-token"
        ));
    }

    #[test]
    fn bearer_tokens_equal_rejects_missing_prefix() {
        assert!(!bearer_tokens_equal("secret-token", "secret-token"));
    }

    #[test]
    fn bearer_tokens_equal_rejects_wrong_token() {
        assert!(!bearer_tokens_equal("Bearer wrong", "secret-token"));
    }

    #[test]
    fn default_allowed_hosts_includes_bind_and_localhost() {
        let hosts = default_allowed_hosts("127.0.0.1:8080");
        assert!(hosts.contains(&"127.0.0.1:8080".to_owned()));
        assert!(hosts.contains(&"localhost:8080".to_owned()));
    }

    #[test]
    fn effective_path_normalizes_missing_leading_slash() {
        let mut http = HttpConfig::default();
        http.path = Some("mcp".into());
        assert_eq!(http.effective_path(), "/mcp");
    }
}
