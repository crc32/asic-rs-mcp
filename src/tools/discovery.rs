use std::{net::IpAddr, time::Instant};

use asic_rs::{MinerFactory, MinerListener};
use futures::StreamExt;
use rmcp::model::{Meta, ProgressNotificationParam};
use rmcp::service::Peer;
use rmcp::RoleServer;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};
use tokio::time::{timeout, Duration};

use crate::{
    cache::CachedMinerHandle,
    convert::capabilities_from_miner,
    error::{from_anyhow, invalid_input, not_found, target_denied},
    server::AsicRsMcpServer,
    telemetry,
};

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
pub struct ScanNetworkInput {
    pub subnet: Option<String>,
    pub range: Option<String>,
    pub octets: Option<Vec<String>>,
    #[serde(default = "default_true")]
    pub port_check: bool,
    pub identification_timeout_secs: Option<u64>,
    pub concurrency: Option<usize>,
}

fn default_true() -> bool {
    true
}

#[derive(Debug, Serialize, rmcp::schemars::JsonSchema)]
pub struct ScanMinerSummary {
    pub ip: String,
    pub make: String,
    pub model: String,
    pub firmware: String,
    pub algo: String,
    pub expected_hashboards: u8,
    pub expected_chips: u16,
    pub expected_fans: u8,
}

pub async fn scan_network(
    server: &AsicRsMcpServer,
    input: ScanNetworkInput,
    meta: Option<Meta>,
    peer: Option<Peer<RoleServer>>,
) -> Value {
    let selectors = [
        input.subnet.is_some(),
        input.range.is_some(),
        input.octets.is_some(),
    ];
    let count = selectors.iter().filter(|&&x| x).count();
    if count != 1 {
        return invalid_input("exactly one of subnet, range, or octets is required");
    }

    let mut factory = match build_factory(&input) {
        Ok(factory) => factory,
        Err(message) => return invalid_input(message),
    };

    let concurrency = input
        .concurrency
        .unwrap_or(server.config.limits.scan_concurrency_max)
        .min(server.config.limits.scan_concurrency_max);
    factory = factory.with_concurrent_limit(concurrency);
    if let Some(timeout_secs) = input.identification_timeout_secs {
        factory = factory.with_identification_timeout_secs(timeout_secs);
    }
    factory = factory.with_port_check(input.port_check);

    let scanned_total = factory.len();
    let started = Instant::now();
    let mut miners = Vec::new();
    let mut scanned = 0usize;

    let scan_timeout = Duration::from_secs(server.config.limits.scan_timeout_secs);
    let stream = factory.scan_stream_with_ip();
    let mut pinned = Box::pin(stream);

    let scan_result = timeout(scan_timeout, async {
        while let Some(item) = pinned.next().await {
            scanned += 1;
            let (ip, miner_opt) = item;
            if let Some(miner) = miner_opt {
                let device = miner.get_device_info();
                miners.push(ScanMinerSummary {
                    ip: ip.to_string(),
                    make: device.make.clone(),
                    model: device.model.clone(),
                    firmware: device.firmware.clone(),
                    algo: device.algo.to_string(),
                    expected_hashboards: device.hardware.board_count().unwrap_or(0),
                    expected_chips: device.hardware.total_chips().unwrap_or(0),
                    expected_fans: device.hardware.fans.unwrap_or(0),
                });
                server.cache.store(ip, miner).await;
            }

            if scanned.is_multiple_of(16) {
                notify_progress(meta.as_ref(), peer.as_ref(), scanned, scanned_total).await;
            }
        }
    })
    .await;

    if scan_result.is_err() {
        return json!({
            "error": {
                "kind": "timeout",
                "message": format!("scan exceeded {}s limit", server.config.limits.scan_timeout_secs),
                "transient": true
            }
        });
    }

    notify_progress(meta.as_ref(), peer.as_ref(), scanned, scanned_total).await;

    json!({
        "miners": miners,
        "scanned": scanned,
        "found": miners.len(),
        "elapsed_secs": started.elapsed().as_secs_f64(),
    })
}

fn build_factory(input: &ScanNetworkInput) -> Result<MinerFactory, String> {
    if let Some(subnet) = &input.subnet {
        return MinerFactory::from_subnet(subnet).map_err(|e| e.to_string());
    }
    if let Some(range) = &input.range {
        return MinerFactory::from_range(range).map_err(|e| e.to_string());
    }
    let octets = input.octets.as_ref().ok_or_else(|| "octets required".to_string())?;
    if octets.len() != 4 {
        return Err("octets must contain exactly four entries".into());
    }
    MinerFactory::from_octets(&octets[0], &octets[1], &octets[2], &octets[3])
        .map_err(|e| e.to_string())
}

async fn notify_progress(
    meta: Option<&Meta>,
    peer: Option<&Peer<RoleServer>>,
    progress: usize,
    total: usize,
) {
    let (Some(meta), Some(peer)) = (meta, peer) else {
        return;
    };
    let Some(token) = meta.get_progress_token() else {
        return;
    };
    let _ = peer
        .notify_progress(
            ProgressNotificationParam::new(token.clone(), progress as f64)
                .with_total(total as f64)
                .with_message(format!("found {progress} of {total} scanned")),
        )
        .await;
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
pub struct GetMinerInput {
    pub ip: String,
}

pub async fn get_miner(server: &AsicRsMcpServer, input: GetMinerInput) -> Value {
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    if !server.config.is_ip_allowed(ip) {
        return target_denied(&input.ip);
    }

    let cached = match server
        .cache
        .get_or_identify(&server.factory, ip, None)
        .await
    {
        Ok(result) => {
            telemetry::record_cache_hit(result.cache_hit);
            match result.miner {
                Some(cached) => cached,
                None => return not_found(&input.ip),
            }
        }
        Err(err) => return from_anyhow(&err, Some(&input.ip)),
    };

    let device = cached.device.clone();
    let miner = server.cache.lock(&cached).await;
    let capabilities = capabilities_from_miner(miner.as_ref());

    json!({
        "ip": input.ip,
        "device_info": {
            "make": device.make,
            "model": device.model,
            "firmware": device.firmware,
            "algo": device.algo.to_string(),
            "hardware": {
                "expected_hashboards": device.hardware.board_count(),
                "expected_chips": device.hardware.total_chips(),
                "expected_fans": device.hardware.fans,
            }
        },
        "capabilities": capabilities,
    })
}

#[derive(Debug, Deserialize, rmcp::schemars::JsonSchema)]
pub struct ListenForMinersInput {
    pub duration_secs: u64,
}

pub async fn listen_for_miners(server: &AsicRsMcpServer, input: ListenForMinersInput) -> Value {
    let duration_secs = input
        .duration_secs
        .min(server.config.limits.listen_duration_max_secs);
    let deadline = Instant::now() + Duration::from_secs(duration_secs);
    let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();

    std::thread::spawn(move || {
        let runtime = match tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
        {
            Ok(runtime) => runtime,
            Err(_) => return,
        };
        runtime.block_on(async {
            let listener = MinerListener::new();
            let mut stream = listener.listen_ip_only().await;
            while let Some(item) = stream.next().await {
                if let Ok(Some(ip)) = item {
                    let _ = tx.send(ip);
                }
            }
        });
    });

    let mut miners = Vec::new();
    while Instant::now() < deadline {
        let remaining = deadline.saturating_duration_since(Instant::now());
        match timeout(remaining, rx.recv()).await {
            Ok(Some(ip)) => {
                miners.push(json!({ "ip": ip.to_string() }));
            }
            Ok(None) => break,
            Err(_) => break,
        }
    }

    json!({
        "miners": miners,
        "duration_secs": duration_secs,
    })
}

pub(crate) fn parse_ip(ip: &str) -> Result<IpAddr, Value> {
    ip.parse::<IpAddr>()
        .map_err(|_| invalid_input(format!("invalid IP address: {ip}")))
}

pub(crate) async fn resolve_cached(
    server: &AsicRsMcpServer,
    ip: IpAddr,
    ip_str: &str,
) -> Result<CachedMinerHandle, Value> {
    if !server.config.is_ip_allowed(ip) {
        return Err(target_denied(ip_str));
    }
    match server.cache.get_or_identify(&server.factory, ip, None).await {
        Ok(result) => {
            telemetry::record_cache_hit(result.cache_hit);
            match result.miner {
                Some(cached) => Ok(cached),
                None => Err(not_found(ip_str)),
            }
        }
        Err(err) => Err(from_anyhow(&err, Some(ip_str))),
    }
}
