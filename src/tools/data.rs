use std::{collections::HashMap, time::Instant};

use asic_rs::MinerFactory;
use futures::StreamExt;
use rmcp::model::{Meta, ProgressNotificationParam};
use rmcp::service::Peer;
use rmcp::RoleServer;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::{timeout, Duration};

use crate::{
    convert::{miner_data_to_value, resolve_data_fields, tail_logs, DataFieldSelector},
    error::{from_anyhow, invalid_input, unsupported},
    server::AsicRsMcpServer,
    tools::discovery::{parse_ip, resolve_cached},
};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetMinerDataInput {
    pub ip: String,
    #[serde(flatten)]
    pub fields: DataFieldSelector,
}

pub async fn get_miner_data(server: &AsicRsMcpServer, input: GetMinerDataInput) -> Value {
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let exclude = match resolve_data_fields(&input.fields) {
        Ok(exclude) => exclude,
        Err(message) => return invalid_input(message),
    };

    let cached = match resolve_cached(server, ip, &input.ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };

    let timeout_duration = Duration::from_secs(server.config.limits.data_timeout_secs);
    let result = timeout(timeout_duration, async {
        let miner = server.cache.lock(&cached).await;
        if exclude.is_empty() {
            miner.get_data().await
        } else {
            miner.get_data_filtered(exclude).await
        }
    })
    .await;

    match result {
        Ok(data) => miner_data_to_value(&data),
        Err(_) => json!({
            "error": {
                "kind": "timeout",
                "message": format!("data collection exceeded {}s", server.config.limits.data_timeout_secs),
                "ip": input.ip,
                "transient": true
            }
        }),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetFleetDataInput {
    pub ips: Option<Vec<String>>,
    pub subnet: Option<String>,
    pub range: Option<String>,
    #[serde(flatten)]
    pub fields: DataFieldSelector,
    pub concurrency: Option<usize>,
    pub per_miner_timeout_secs: Option<u64>,
}

pub async fn get_fleet_data(
    server: &AsicRsMcpServer,
    input: GetFleetDataInput,
    meta: Option<Meta>,
    peer: Option<Peer<RoleServer>>,
) -> Value {
    let ips = match resolve_fleet_ips(&input) {
        Ok(ips) => ips,
        Err(value) => return value,
    };
    if ips.is_empty() {
        return invalid_input("no miner IPs to poll");
    }

    let exclude = match resolve_data_fields(&input.fields) {
        Ok(exclude) => exclude,
        Err(message) => return invalid_input(message),
    };

    let concurrency = input
        .concurrency
        .unwrap_or(server.config.limits.fleet_concurrency_max)
        .min(server.config.limits.fleet_concurrency_max);
    let per_miner_timeout = Duration::from_secs(
        input
            .per_miner_timeout_secs
            .unwrap_or(server.config.limits.data_timeout_secs),
    );

    let started = Instant::now();
    let total = ips.len();
    let mut completed = 0usize;
    let mut results = HashMap::new();
    let mut ok = 0usize;
    let mut failed = 0usize;

    let mut stream = futures::stream::iter(ips.into_iter().map(|ip| {
        let server = server.clone();
        let exclude = exclude.clone();
        async move {
            let ip_str = ip.to_string();
            let cached = match resolve_cached(&server, ip, &ip_str).await {
                Ok(cached) => cached,
                Err(value) => return (ip_str, value),
            };

            let result = timeout(per_miner_timeout, async {
                let miner = server.cache.lock(&cached).await;
                if exclude.is_empty() {
                    miner.get_data().await
                } else {
                    miner.get_data_filtered(exclude).await
                }
            })
            .await;

            let value = match result {
                Ok(data) => miner_data_to_value(&data),
                Err(_) => json!({
                    "error": {
                        "kind": "timeout",
                        "message": "per-miner data collection timed out",
                        "ip": ip_str,
                        "transient": true
                    }
                }),
            };
            (ip_str, value)
        }
    }))
    .buffer_unordered(concurrency);

    while let Some((ip, value)) = stream.next().await {
        completed += 1;
        if value.get("error").is_some() {
            failed += 1;
        } else {
            ok += 1;
        }
        results.insert(ip, value);

        if completed.is_multiple_of(8) || completed == total {
            if let (Some(meta), Some(peer)) = (meta.as_ref(), peer.as_ref())
                && let Some(token) = meta.get_progress_token()
            {
                    let _ = peer
                        .notify_progress(
                            ProgressNotificationParam::new(token.clone(), completed as f64)
                                .with_total(total as f64)
                                .with_message(format!("completed {completed} of {total} miners")),
                        )
                        .await;
            }
        }
    }

    json!({
        "results": results,
        "ok": ok,
        "failed": failed,
        "elapsed_secs": started.elapsed().as_secs_f64(),
    })
}

fn resolve_fleet_ips(input: &GetFleetDataInput) -> Result<Vec<std::net::IpAddr>, Value> {
    if let Some(ips) = &input.ips {
        let mut parsed = Vec::new();
        for ip in ips {
            parsed.push(parse_ip(ip)?);
        }
        return Ok(parsed);
    }

    let factory = if let Some(subnet) = &input.subnet {
        MinerFactory::from_subnet(subnet).map_err(|e| invalid_input(e.to_string()))?
    } else if let Some(range) = &input.range {
        MinerFactory::from_range(range).map_err(|e| invalid_input(e.to_string()))?
    } else {
        return Err(invalid_input(
            "ips, subnet, or range is required for fleet polling",
        ));
    };
    Ok(factory.hosts())
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ReadMinerLogsInput {
    pub ip: String,
    #[serde(default = "default_tail")]
    pub tail_lines: u32,
    pub grep: Option<String>,
}

fn default_tail() -> u32 {
    200
}

pub async fn read_miner_logs(server: &AsicRsMcpServer, input: ReadMinerLogsInput) -> Value {
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let cached = match resolve_cached(server, ip, &input.ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };

    {
        let miner = server.cache.lock(&cached).await;
        if !miner.supports_read_logs() {
            return unsupported("read_logs", &input.ip);
        }
    }

    let tail_max = server.config.limits.log_tail_max_lines;
    let tail_lines = input.tail_lines.min(tail_max);
    let timeout_duration = Duration::from_secs(server.config.limits.control_timeout_secs);

    let logs = timeout(timeout_duration, async {
        let miner = server.cache.lock(&cached).await;
        miner.read_logs().await
    })
    .await;

    match logs {
        Ok(Ok(blob)) => {
            let total_bytes = blob.len();
            let (lines, truncated) = tail_logs(&blob, tail_lines, input.grep.as_deref());
            json!({
                "ip": input.ip,
                "lines": lines,
                "truncated": truncated,
                "total_bytes": total_bytes,
            })
        }
        Ok(Err(err)) => from_anyhow(&err, Some(&input.ip)),
        Err(_) => json!({
            "error": {
                "kind": "timeout",
                "message": "log read timed out",
                "ip": input.ip,
                "transient": true
            }
        }),
    }
}
