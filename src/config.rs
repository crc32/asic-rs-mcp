use std::{
    collections::HashMap,
    net::IpAddr,
    path::Path,
};

use ipnet::IpNet;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct AppConfig {
    #[serde(default)]
    pub credentials: CredentialsConfig,
    #[serde(default)]
    pub gates: GatesConfig,
    #[serde(default)]
    pub targets: TargetsConfig,
    #[serde(default)]
    pub limits: LimitsConfig,
    #[serde(default)]
    pub output: OutputConfig,
    #[serde(default)]
    pub cache: CacheConfig,
    #[serde(default)]
    pub firmware: FirmwareConfig,
    #[serde(default)]
    pub http: HttpConfig,
    #[serde(default)]
    pub telemetry: TelemetryConfig,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CredentialsConfig {
    #[serde(default)]
    pub default: Option<CredentialEntry>,
    #[serde(default)]
    pub firmware: HashMap<String, CredentialEntry>,
    #[serde(default)]
    pub host: HashMap<String, CredentialEntry>,
    #[serde(default)]
    pub cidr: HashMap<String, CredentialEntry>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct CredentialEntry {
    pub username: Option<String>,
    pub password: Option<String>,
    pub password_env: Option<String>,
    pub token: Option<String>,
    pub token_env: Option<String>,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct GatesConfig {
    #[serde(default)]
    pub read_only: bool,
    #[serde(default)]
    pub enable_destructive: bool,
    #[serde(default)]
    pub enable_firmware: bool,
    #[serde(default)]
    pub enable_raw: bool,
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct TargetsConfig {
    #[serde(default)]
    pub allow: Vec<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct LimitsConfig {
    #[serde(default = "default_scan_concurrency")]
    pub scan_concurrency_max: usize,
    #[serde(default = "default_fleet_concurrency")]
    pub fleet_concurrency_max: usize,
    #[serde(default = "default_data_timeout")]
    pub data_timeout_secs: u64,
    #[serde(default = "default_control_timeout")]
    pub control_timeout_secs: u64,
    #[serde(default = "default_scan_timeout")]
    pub scan_timeout_secs: u64,
    #[serde(default = "default_log_tail")]
    pub log_tail_max_lines: u32,
    #[serde(default = "default_max_power")]
    pub max_power_watts: f64,
    #[serde(default = "default_listen_duration")]
    pub listen_duration_max_secs: u64,
}

fn default_scan_concurrency() -> usize {
    512
}
fn default_fleet_concurrency() -> usize {
    64
}
fn default_data_timeout() -> u64 {
    30
}
fn default_control_timeout() -> u64 {
    60
}
fn default_scan_timeout() -> u64 {
    300
}
fn default_log_tail() -> u32 {
    1000
}
fn default_max_power() -> f64 {
    10_000.0
}
fn default_listen_duration() -> u64 {
    300
}

impl Default for LimitsConfig {
    fn default() -> Self {
        Self {
            scan_concurrency_max: default_scan_concurrency(),
            fleet_concurrency_max: default_fleet_concurrency(),
            data_timeout_secs: default_data_timeout(),
            control_timeout_secs: default_control_timeout(),
            scan_timeout_secs: default_scan_timeout(),
            log_tail_max_lines: default_log_tail(),
            max_power_watts: default_max_power(),
            listen_duration_max_secs: default_listen_duration(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct OutputConfig {
    #[serde(default)]
    pub show_pool_passwords: bool,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct CacheConfig {
    #[serde(default = "default_cache_ttl")]
    pub ttl_secs: u64,
    #[serde(default = "default_cache_max")]
    pub max_entries: usize,
}

fn default_cache_ttl() -> u64 {
    600
}
fn default_cache_max() -> usize {
    256
}

impl Default for CacheConfig {
    fn default() -> Self {
        Self {
            ttl_secs: default_cache_ttl(),
            max_entries: default_cache_max(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct FirmwareConfig {
    pub image_dir: Option<String>,
}

#[derive(Debug, Clone, Deserialize, Serialize)]
pub struct TelemetryConfig {
    #[serde(default)]
    pub enabled: bool,
    #[serde(default = "default_otel_endpoint")]
    pub endpoint: String,
    #[serde(default = "default_sample_ratio")]
    pub sample_ratio: f64,
    #[serde(default = "default_service_name")]
    pub service_name: String,
}

fn default_otel_endpoint() -> String {
    "http://127.0.0.1:4317".into()
}

fn default_sample_ratio() -> f64 {
    1.0
}

fn default_service_name() -> String {
    "asic-rs-mcp".into()
}

impl Default for TelemetryConfig {
    fn default() -> Self {
        Self {
            enabled: false,
            endpoint: default_otel_endpoint(),
            sample_ratio: default_sample_ratio(),
            service_name: default_service_name(),
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize, Serialize)]
pub struct HttpConfig {
    /// Listen address, e.g. `127.0.0.1:8080`. Defaults to loopback when HTTP transport is used.
    pub bind: Option<String>,
    /// MCP endpoint path. Defaults to `/mcp`.
    pub path: Option<String>,
    /// Bearer token for HTTP transport (prefer `token_env` in production).
    pub token: Option<String>,
    /// Environment variable holding the bearer token.
    pub token_env: Option<String>,
    /// Stateful streamable HTTP sessions (default true).
    #[serde(default)]
    pub stateful: Option<bool>,
    /// Return JSON directly instead of SSE for simple request/response (default false).
    #[serde(default)]
    pub json_response: Option<bool>,
    /// Allowed `Host` header values (per rmcp DNS-rebinding protection).
    pub allowed_hosts: Option<Vec<String>>,
    /// Allowed browser `Origin` headers (empty = no Origin validation).
    pub allowed_origins: Option<Vec<String>>,
}

impl HttpConfig {
    pub fn effective_bind(&self) -> String {
        self.bind
            .clone()
            .unwrap_or_else(|| "127.0.0.1:8080".into())
    }

    pub fn effective_path(&self) -> String {
        match &self.path {
            None => "/mcp".into(),
            Some(path) if path.starts_with('/') => path.clone(),
            Some(path) => format!("/{path}"),
        }
    }

    pub fn stateful_mode(&self) -> bool {
        self.stateful.unwrap_or(true)
    }

    pub fn json_response_mode(&self) -> bool {
        self.json_response.unwrap_or(false)
    }

    pub fn resolved_token<'a>(&'a self, override_token: Option<&'a str>) -> anyhow::Result<&'a str> {
        if let Some(token) = override_token.filter(|t| !t.is_empty()) {
            return Ok(token);
        }
        self.token
            .as_deref()
            .filter(|t| !t.is_empty())
            .ok_or_else(|| {
                anyhow::anyhow!(
                    "HTTP transport requires a bearer token via http.token, http.token_env, or --http-token"
                )
            })
    }
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            credentials: CredentialsConfig::default(),
            gates: GatesConfig::default(),
            targets: TargetsConfig::default(),
            limits: LimitsConfig::default(),
            output: OutputConfig::default(),
            cache: CacheConfig::default(),
            firmware: FirmwareConfig::default(),
            http: HttpConfig::default(),
            telemetry: TelemetryConfig::default(),
        }
    }
}

impl AppConfig {
    pub fn from_file(path: &Path) -> anyhow::Result<Self> {
        let contents = std::fs::read_to_string(path)?;
        let mut config: AppConfig = toml::from_str(&contents)?;
        config.validate()?;
        Ok(config)
    }

    pub fn validate(&mut self) -> anyhow::Result<()> {
        self.resolve_env_credentials()?;
        self.parse_allowlist()?;
        Ok(())
    }

    fn resolve_env_credentials(&mut self) -> anyhow::Result<()> {
        resolve_entry_env(&mut self.credentials.default)?;
        for entry in self.credentials.firmware.values_mut() {
            resolve_entry(entry)?;
        }
        for entry in self.credentials.host.values_mut() {
            resolve_entry(entry)?;
        }
        for entry in self.credentials.cidr.values_mut() {
            resolve_entry(entry)?;
        }
        if let Some(token_env) = &self.http.token_env {
            if self.http.token.is_none() {
                self.http.token = Some(std::env::var(token_env)?);
            }
        }
        Ok(())
    }

    fn parse_allowlist(&self) -> anyhow::Result<()> {
        for cidr in &self.targets.allow {
            cidr.parse::<IpNet>()
                .map_err(|e| anyhow::anyhow!("invalid CIDR in targets.allow: {cidr}: {e}"))?;
        }
        Ok(())
    }

    pub fn is_ip_allowed(&self, ip: IpAddr) -> bool {
        if self.targets.allow.is_empty() {
            return true;
        }
        self.targets
            .allow
            .iter()
            .any(|cidr| match cidr.parse::<IpNet>() {
                Ok(net) => net.contains(&ip),
                Err(_) => false,
            })
    }
}

fn resolve_entry(entry: &mut CredentialEntry) -> anyhow::Result<()> {
    if entry.password.is_none() {
        if let Some(env) = &entry.password_env {
            entry.password = Some(std::env::var(env)?);
        }
    }
    if entry.token.is_none() {
        if let Some(env) = &entry.token_env {
            entry.token = Some(std::env::var(env)?);
        }
    }
    Ok(())
}

fn resolve_entry_env(entry: &mut Option<CredentialEntry>) -> anyhow::Result<()> {
    let Some(entry) = entry.as_mut() else {
        return Ok(());
    };
    resolve_entry(entry)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_config_round_trips() {
        let config = AppConfig::default();
        let serialized = toml::to_string(&config).expect("serialize");
        let parsed: AppConfig = toml::from_str(&serialized).expect("deserialize");
        assert!(!parsed.gates.read_only);
        assert_eq!(parsed.limits.data_timeout_secs, 30);
    }

    #[test]
    fn allowlist_empty_allows_all() {
        let config = AppConfig::default();
        let ip: IpAddr = "10.0.0.1".parse().expect("ip");
        assert!(config.is_ip_allowed(ip));
    }

    #[test]
    fn allowlist_restricts() {
        let mut config = AppConfig::default();
        config.targets.allow = vec!["10.0.30.0/24".into()];
        let allowed: IpAddr = "10.0.30.44".parse().expect("ip");
        let denied: IpAddr = "10.0.31.1".parse().expect("ip");
        assert!(config.is_ip_allowed(allowed));
        assert!(!config.is_ip_allowed(denied));
    }
}
