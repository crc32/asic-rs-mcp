use std::time::Duration;

use measurements::Power;
use serde::Deserialize;
use serde_json::{json, Value};
use tokio::time::timeout;

use crate::{
    convert::{
        fan_from_input, pools_from_input, scaling_from_input, temperature_from_input,
        tuning_from_input, FanConfigInput, PoolGroupInput, ScalingConfigInput,
        TemperatureConfigInput, TuningTargetInput,
    },
    error::{from_anyhow, gated, invalid_input, unsupported},
    server::AsicRsMcpServer,
    tools::discovery::{parse_ip, resolve_cached},
};

pub async fn restart_miner(server: &AsicRsMcpServer, ip: String) -> Value {
    let parsed = match parse_ip(&ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let cached = match resolve_cached(server, parsed, &ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };
    let supported = {
        let miner = server.cache.lock(&cached).await;
        miner.supports_restart()
    };
    let result = control_body(server, &ip, "restart", supported, async {
        let miner = server.cache.lock(&cached).await;
        miner.restart().await
    })
    .await;
    if result.get("ok").and_then(Value::as_bool) == Some(true) {
        server.cache.invalidate(parsed).await;
        json!({ "ip": ip, "restarted": true })
    } else {
        result
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct PauseResumeInput {
    pub ip: String,
    pub delay_secs: Option<u64>,
}

pub async fn pause_mining(server: &AsicRsMcpServer, input: PauseResumeInput) -> Value {
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let cached = match resolve_cached(server, ip, &input.ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };
    if server.config.gates.read_only {
        return gated("pause");
    }
    {
        let miner = server.cache.lock(&cached).await;
        if !miner.supports_pause() {
            return unsupported("pause", &input.ip);
        }
    }
    let delay = input.delay_secs.map(Duration::from_secs);
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.pause(delay).await
    }
    .await
    {
        Ok(_) => json!({ "ip": input.ip, "paused": true }),
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

pub async fn resume_mining(server: &AsicRsMcpServer, input: PauseResumeInput) -> Value {
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let cached = match resolve_cached(server, ip, &input.ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };
    if server.config.gates.read_only {
        return gated("resume");
    }
    {
        let miner = server.cache.lock(&cached).await;
        if !miner.supports_resume() {
            return unsupported("resume", &input.ip);
        }
    }
    let delay = input.delay_secs.map(Duration::from_secs);
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.resume(delay).await
    }
    .await
    {
        Ok(_) => json!({ "ip": input.ip, "resumed": true }),
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetFaultLightInput {
    pub ip: String,
    pub on: bool,
}

pub async fn set_fault_light(server: &AsicRsMcpServer, input: SetFaultLightInput) -> Value {
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let cached = match resolve_cached(server, ip, &input.ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };
    let on = input.on;
    let supported = {
        let miner = server.cache.lock(&cached).await;
        miner.supports_set_fault_light()
    };
    control_body(
        server,
        &input.ip,
        "set_fault_light",
        supported,
        async {
            let miner = server.cache.lock(&cached).await;
            miner.set_fault_light(on).await
        },
    )
    .await
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetPowerLimitInput {
    pub ip: String,
    pub watts: f64,
}

pub async fn set_power_limit(server: &AsicRsMcpServer, input: SetPowerLimitInput) -> Value {
    if input.watts > server.config.limits.max_power_watts {
        return invalid_input(format!(
            "watts {} exceeds configured max {}",
            input.watts, server.config.limits.max_power_watts
        ));
    }
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let cached = match resolve_cached(server, ip, &input.ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };
    let watts = input.watts;
    let supported = {
        let miner = server.cache.lock(&cached).await;
        miner.supports_set_power_limit()
    };
    control_body(
        server,
        &input.ip,
        "set_power_limit",
        supported,
        async {
            let miner = server.cache.lock(&cached).await;
            miner.set_power_limit(Power::from_watts(watts)).await
        },
    )
    .await
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetTuningPercentInput {
    pub ip: String,
    pub percent: u8,
}

pub async fn set_tuning_percent(server: &AsicRsMcpServer, input: SetTuningPercentInput) -> Value {
    if input.percent > 100 {
        return invalid_input("percent must be between 0 and 100");
    }
    let ip = match parse_ip(&input.ip) {
        Ok(ip) => ip,
        Err(value) => return value,
    };
    let cached = match resolve_cached(server, ip, &input.ip).await {
        Ok(cached) => cached,
        Err(value) => return value,
    };
    let percent = input.percent;
    let supported = {
        let miner = server.cache.lock(&cached).await;
        miner.supports_set_tuning_percent()
    };
    control_body(
        server,
        &input.ip,
        "set_tuning_percent",
        supported,
        async {
            let miner = server.cache.lock(&cached).await;
            miner.set_tuning_percent(percent).await
        },
    )
    .await
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetPoolsConfigInput {
    pub ip: String,
    pub pool_groups: Vec<PoolGroupInput>,
}

pub async fn set_pools_config(server: &AsicRsMcpServer, input: SetPoolsConfigInput) -> Value {
    if server.config.gates.read_only {
        return gated("set_pools_config");
    }
    let groups = match pools_from_input(input.pool_groups) {
        Ok(groups) => groups,
        Err(message) => return invalid_input(message),
    };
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
        if !miner.supports_pools_config() {
            return unsupported("pools_config", &input.ip);
        }
    }
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.set_pools_config(groups).await
    }
    .await
    {
        Ok(_) => json!({ "ip": input.ip, "updated": true }),
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetFanConfigInput {
    pub ip: String,
    #[serde(flatten)]
    pub config: FanConfigInput,
}

pub async fn set_fan_config(server: &AsicRsMcpServer, input: SetFanConfigInput) -> Value {
    if server.config.gates.read_only {
        return gated("set_fan_config");
    }
    let config = match fan_from_input(input.config) {
        Ok(config) => config,
        Err(message) => return invalid_input(message),
    };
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
        if !miner.supports_fan_config() {
            return unsupported("fan_config", &input.ip);
        }
    }
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.set_fan_config(config).await
    }
    .await
    {
        Ok(_) => json!({ "ip": input.ip, "updated": true }),
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetTuningConfigInput {
    pub ip: String,
    pub target: TuningTargetInput,
    pub algorithm: Option<String>,
    pub scaling: Option<ScalingConfigInput>,
}

pub async fn set_tuning_config(server: &AsicRsMcpServer, input: SetTuningConfigInput) -> Value {
    if server.config.gates.read_only {
        return gated("set_tuning_config");
    }
    let config = match tuning_from_input(input.target, input.algorithm) {
        Ok(config) => config,
        Err(message) => return invalid_input(message),
    };
    let scaling = input.scaling.map(scaling_from_input);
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
        if !miner.supports_tuning_config() {
            return unsupported("tuning_config", &input.ip);
        }
    }
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.set_tuning_config(config, scaling).await
    }
    .await
    {
        Ok(_) => json!({ "ip": input.ip, "updated": true }),
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetScalingConfigInput {
    pub ip: String,
    #[serde(flatten)]
    pub scaling: ScalingConfigInput,
}

pub async fn set_scaling_config(server: &AsicRsMcpServer, input: SetScalingConfigInput) -> Value {
    if server.config.gates.read_only {
        return gated("set_scaling_config");
    }
    let config = scaling_from_input(input.scaling);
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
        if !miner.supports_scaling_config() {
            return unsupported("scaling_config", &input.ip);
        }
    }
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.set_scaling_config(config).await
    }
    .await
    {
        Ok(_) => json!({ "ip": input.ip, "updated": true }),
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct SetTemperatureConfigInput {
    pub ip: String,
    #[serde(flatten)]
    pub temperature: TemperatureConfigInput,
}

pub async fn set_temperature_config(
    server: &AsicRsMcpServer,
    input: SetTemperatureConfigInput,
) -> Value {
    if server.config.gates.read_only {
        return gated("set_temperature_config");
    }
    let config = match temperature_from_input(input.temperature) {
        Ok(config) => config,
        Err(message) => return invalid_input(message),
    };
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
        if !miner.supports_temperature_config() {
            return unsupported("temperature_config", &input.ip);
        }
    }
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.set_temperature_config(config).await
    }
    .await
    {
        Ok(_) => json!({ "ip": input.ip, "updated": true }),
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

async fn control_body(
    server: &AsicRsMcpServer,
    ip_str: &str,
    capability: &str,
    supported: bool,
    operation: impl std::future::Future<Output = anyhow::Result<bool>>,
) -> Value {
    if server.config.gates.read_only {
        return gated(capability);
    }
    if !supported {
        return unsupported(capability, ip_str);
    }
    let timeout_duration = Duration::from_secs(server.config.limits.control_timeout_secs);
    match timeout(timeout_duration, operation).await {
        Ok(Ok(_)) => json!({ "ip": ip_str, "ok": true }),
        Ok(Err(err)) => from_anyhow(&err, Some(ip_str)),
        Err(_) => json!({
            "error": {
                "kind": "timeout",
                "message": "control operation timed out",
                "ip": ip_str,
                "transient": true
            }
        }),
    }
}
