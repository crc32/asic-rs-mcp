use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    convert::redact_pool_config,
    error::{unsupported},
    server::AsicRsMcpServer,
    tools::discovery::{parse_ip, resolve_cached},
};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct GetMinerConfigInput {
    pub ip: String,
    pub domains: Option<Vec<String>>,
}

pub async fn get_miner_config(server: &AsicRsMcpServer, input: GetMinerConfigInput) -> Value {
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let cached = match resolve_cached(server, ip, &input.ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };

    let domains = input.domains.unwrap_or_else(|| {
        vec![
            "pools".into(),
            "fan".into(),
            "tuning".into(),
            "scaling".into(),
            "temperature".into(),
        ]
    });

    let mut response = serde_json::Map::new();
    for domain in domains {
        let entry = match domain.as_str() {
            "pools" => read_pools(server, &cached, &input.ip).await,
            "fan" => read_fan(server, &cached, &input.ip).await,
            "tuning" => read_tuning(server, &cached, &input.ip).await,
            "scaling" => read_scaling(server, &cached, &input.ip).await,
            "temperature" => read_temperature(server, &cached, &input.ip).await,
            other => json!({
                "supported": false,
                "error": format!("unknown config domain: {other}")
            }),
        };
        response.insert(domain, entry);
    }

    Value::Object(response)
}

async fn read_pools(
    server: &AsicRsMcpServer,
    cached: &crate::cache::CachedMinerHandle,
    ip: &str,
) -> Value {
    let supported = {
        let miner = server.cache.lock(cached).await;
        miner.supports_pools_config()
    };
    if !supported {
        return unsupported("pools_config", ip);
    }
    match async {
        let miner = server.cache.lock(cached).await;
        miner.get_pools_config().await
    }
    .await
    {
        Ok(config) => {
            let groups = config
                .into_iter()
                .map(|group| redact_pool_config(&group, server.config.output.show_pool_passwords))
                .collect::<Vec<_>>();
            json!({ "supported": true, "config": groups })
        }
        Err(err) => json!({ "supported": true, "error": err.to_string() }),
    }
}

async fn read_fan(
    server: &AsicRsMcpServer,
    cached: &crate::cache::CachedMinerHandle,
    ip: &str,
) -> Value {
    let supported = {
        let miner = server.cache.lock(cached).await;
        miner.supports_fan_config()
    };
    if !supported {
        return unsupported("fan_config", ip);
    }
    match async {
        let miner = server.cache.lock(cached).await;
        miner.get_fan_config().await
    }
    .await
    {
        Ok(config) => json!({
            "supported": true,
            "config": serde_json::to_value(config).unwrap_or(Value::Null)
        }),
        Err(err) => json!({ "supported": true, "error": err.to_string() }),
    }
}

async fn read_tuning(
    server: &AsicRsMcpServer,
    cached: &crate::cache::CachedMinerHandle,
    ip: &str,
) -> Value {
    let supported = {
        let miner = server.cache.lock(cached).await;
        miner.supports_tuning_config()
    };
    if !supported {
        return unsupported("tuning_config", ip);
    }
    match async {
        let miner = server.cache.lock(cached).await;
        miner.get_tuning_config().await
    }
    .await
    {
        Ok(config) => json!({
            "supported": true,
            "config": serde_json::to_value(config).unwrap_or(Value::Null)
        }),
        Err(err) => json!({ "supported": true, "error": err.to_string() }),
    }
}

async fn read_scaling(
    server: &AsicRsMcpServer,
    cached: &crate::cache::CachedMinerHandle,
    ip: &str,
) -> Value {
    let supported = {
        let miner = server.cache.lock(cached).await;
        miner.supports_scaling_config()
    };
    if !supported {
        return unsupported("scaling_config", ip);
    }
    match async {
        let miner = server.cache.lock(cached).await;
        miner.get_scaling_config().await
    }
    .await
    {
        Ok(config) => json!({
            "supported": true,
            "config": serde_json::to_value(config).unwrap_or(Value::Null)
        }),
        Err(err) => json!({ "supported": true, "error": err.to_string() }),
    }
}

async fn read_temperature(
    server: &AsicRsMcpServer,
    cached: &crate::cache::CachedMinerHandle,
    ip: &str,
) -> Value {
    let supported = {
        let miner = server.cache.lock(cached).await;
        miner.supports_temperature_config()
    };
    if !supported {
        return unsupported("temperature_config", ip);
    }
    match async {
        let miner = server.cache.lock(cached).await;
        miner.get_temperature_config().await
    }
    .await
    {
        Ok(config) => json!({
            "supported": true,
            "config": serde_json::to_value(config).unwrap_or(Value::Null)
        }),
        Err(err) => json!({ "supported": true, "error": err.to_string() }),
    }
}
