use std::str::FromStr;

use asic_rs::core::{
    config::{
        fan::FanConfig,
        pools::{PoolConfig, PoolGroupConfig},
        scaling::ScalingConfig,
        temperature::TemperatureConfig,
        tuning::TuningConfig,
    },
    data::{
        collector::DataField,
        hashrate::{HashRate, HashRateUnit},
        miner::{MiningMode, TuningTarget},
        pool::PoolURL,
    },
};
use serde::{Deserialize, Serialize};
use serde_json::Value;
#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct DataFieldSelector {
    #[serde(default)]
    pub include: Option<Vec<String>>,
    #[serde(default)]
    pub exclude: Option<Vec<String>>,
    #[serde(default)]
    pub include_chips: bool,
}

pub fn resolve_data_fields(selector: &DataFieldSelector) -> Result<Vec<DataField>, String> {
    if selector.include.is_some() && selector.exclude.is_some() {
        return Err("include and exclude are mutually exclusive".into());
    }

    let all_fields = all_data_fields();

    let mut exclude: Vec<DataField> = if let Some(include) = &selector.include {
        let include_set: std::collections::HashSet<_> = include
            .iter()
            .map(|s| parse_data_field(s))
            .collect::<Result<_, _>>()?;
        all_fields
            .into_iter()
            .filter(|field| !include_set.contains(field))
            .collect()
    } else if let Some(exclude) = &selector.exclude {
        exclude
            .iter()
            .map(|s| parse_data_field(s))
            .collect::<Result<_, _>>()?
    } else {
        Vec::new()
    };

    if !selector.include_chips {
        exclude.push(DataField::Chips);
    }
    exclude.sort_by_key(|field| field.to_string());
    exclude.dedup();
    Ok(exclude)
}

fn all_data_fields() -> Vec<DataField> {
    use DataField::*;
    vec![
        SchemaVersion,
        Timestamp,
        Ip,
        Mac,
        DeviceInfo,
        SerialNumber,
        Hostname,
        ApiVersion,
        FirmwareVersion,
        ControlBoardVersion,
        Hashboards,
        Chips,
        Hashrate,
        ExpectedHashrate,
        Fans,
        PsuFans,
        AverageTemperature,
        FluidTemperature,
        OutletFluidTemperature,
        Wattage,
        TuningPercent,
        TuningTarget,
        TuningCapabilities,
        Efficiency,
        LightFlashing,
        Messages,
        Uptime,
        IsMining,
        Pools,
    ]
}

pub fn parse_data_field(name: &str) -> Result<DataField, String> {
    DataField::from_str(name).map_err(|_| format!("unknown DataField: {name}"))
}

pub fn all_data_field_names() -> Vec<String> {
    all_data_fields().into_iter().map(|f| f.to_string()).collect()
}

pub fn miner_data_to_value(data: &asic_rs::core::data::miner::MinerData) -> Value {
    serde_json::to_value(data).unwrap_or(Value::Null)
}

pub fn redact_pool_config(
    config: &PoolGroupConfig,
    show_passwords: bool,
) -> Value {
    let mut value = serde_json::to_value(config).unwrap_or(Value::Null);
    if show_passwords {
        return value;
    }
    if let Some(groups) = value.get_mut("pool_groups").and_then(Value::as_array_mut) {
        for group in groups {
            if let Some(pools) = group.get_mut("pools").and_then(Value::as_array_mut) {
                for pool in pools {
                    if let Some(obj) = pool.as_object_mut() {
                        obj.insert("password".into(), Value::String("***".into()));
                    }
                }
            }
        }
    }
    if let Some(pools) = value.get_mut("pools").and_then(Value::as_array_mut) {
        for pool in pools {
            if let Some(obj) = pool.as_object_mut() {
                obj.insert("password".into(), Value::String("***".into()));
            }
        }
    }
    value
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct PoolGroupInput {
    pub name: String,
    pub quota: u32,
    pub pools: Vec<PoolInput>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct PoolInput {
    pub url: String,
    pub username: String,
    pub password: Option<String>,
}

pub fn pools_from_input(groups: Vec<PoolGroupInput>) -> Result<Vec<PoolGroupConfig>, String> {
    groups
        .into_iter()
        .map(|group| {
            let pools = group
                .pools
                .into_iter()
                .map(|pool| {
                    let _ = PoolURL::from(pool.url.clone());
                    Ok(PoolConfig {
                        url: PoolURL::from(pool.url),
                        username: pool.username,
                        password: pool.password.unwrap_or_default(),
                    })
                })
                .collect::<Result<Vec<_>, String>>()?;
            Ok(PoolGroupConfig {
                name: group.name,
                quota: group.quota,
                pools,
            })
        })
        .collect()
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
#[serde(tag = "mode", rename_all = "snake_case")]
pub enum FanConfigInput {
    Auto {
        target_temp_c: f64,
        idle_speed_pct: Option<u64>,
    },
    Manual {
        fan_speed_pct: u64,
    },
}

pub fn fan_from_input(input: FanConfigInput) -> Result<FanConfig, String> {
    match input {
        FanConfigInput::Auto {
            target_temp_c,
            idle_speed_pct,
        } => Ok(FanConfig::auto(target_temp_c, idle_speed_pct)),
        FanConfigInput::Manual { fan_speed_pct } => Ok(FanConfig::manual(fan_speed_pct)),
    }
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema, Default)]
pub struct TuningTargetInput {
    pub watts: Option<f64>,
    pub hashrate: Option<HashRateInput>,
    pub mode: Option<String>,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct HashRateInput {
    pub value: f64,
    pub unit: String,
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct ScalingConfigInput {
    pub step: u32,
    pub minimum: u32,
    pub shutdown: Option<bool>,
    pub shutdown_duration_hrs: Option<f32>,
}

pub fn tuning_from_input(
    target: TuningTargetInput,
    algorithm: Option<String>,
) -> Result<TuningConfig, String> {
    let targets = [
        target.watts.is_some(),
        target.hashrate.is_some(),
        target.mode.is_some(),
    ];
    let count = targets.iter().filter(|&&x| x).count();
    if count != 1 {
        return Err("exactly one tuning target key is required (watts, hashrate, or mode)".into());
    }

    let tuning_target = if let Some(watts) = target.watts {
        TuningTarget::from_watts(watts)
    } else if let Some(hashrate) = target.hashrate {
        let unit = HashRateUnit::from_str(&hashrate.unit)
            .map_err(|_| format!("unknown hashrate unit: {}", hashrate.unit))?;
        TuningTarget::HashRate(HashRate {
            value: hashrate.value,
            unit,
            algo: "SHA256".into(),
        })
    } else if let Some(mode) = target.mode {
        let mining_mode = MiningMode::from_str(&mode)
            .map_err(|_| format!("unknown mining mode: {mode}"))?;
        TuningTarget::MiningMode(mining_mode)
    } else {
        return Err("missing tuning target".into());
    };

    Ok(TuningConfig {
        target: tuning_target,
        algorithm,
    })
}

pub fn scaling_from_input(input: ScalingConfigInput) -> ScalingConfig {
    let mut config = ScalingConfig::new(input.step, input.minimum);
    if let Some(shutdown) = input.shutdown {
        config = config.with_shutdown(shutdown);
    }
    if let Some(duration) = input.shutdown_duration_hrs {
        config = config.with_shutdown_duration(duration);
    }
    config
}

#[derive(Debug, Clone, Deserialize, schemars::JsonSchema)]
pub struct TemperatureConfigInput {
    pub hot_c: Option<f64>,
    pub danger_c: Option<f64>,
    pub minimum_c: Option<f64>,
}

pub fn temperature_from_input(input: TemperatureConfigInput) -> Result<TemperatureConfig, String> {
    if input.hot_c.is_none() && input.danger_c.is_none() && input.minimum_c.is_none() {
        return Err("at least one temperature field is required".into());
    }
    Ok(TemperatureConfig {
        hot: input.hot_c,
        danger: input.danger_c,
        minimum: input.minimum_c,
    })
}

#[derive(Debug, Clone, Serialize, schemars::JsonSchema)]
pub struct CapabilitiesMatrix {
    pub restart: bool,
    pub pause: bool,
    pub resume: bool,
    pub set_fault_light: bool,
    pub set_power_limit: bool,
    pub set_tuning_percent: bool,
    pub read_logs: bool,
    pub change_password: bool,
    pub factory_reset: bool,
    pub upgrade_firmware: bool,
    pub pools_config: bool,
    pub fan_config: bool,
    pub tuning_config: bool,
    pub scaling_config: bool,
    pub temperature_config: bool,
}

pub fn capabilities_from_miner(miner: &dyn asic_rs::core::traits::miner::Miner) -> CapabilitiesMatrix {
    CapabilitiesMatrix {
        restart: miner.supports_restart(),
        pause: miner.supports_pause(),
        resume: miner.supports_resume(),
        set_fault_light: miner.supports_set_fault_light(),
        set_power_limit: miner.supports_set_power_limit(),
        set_tuning_percent: miner.supports_set_tuning_percent(),
        read_logs: miner.supports_read_logs(),
        change_password: miner.supports_change_password(),
        factory_reset: miner.supports_factory_reset(),
        upgrade_firmware: miner.supports_upgrade_firmware(),
        pools_config: miner.supports_pools_config(),
        fan_config: miner.supports_fan_config(),
        tuning_config: miner.supports_tuning_config(),
        scaling_config: miner.supports_scaling_config(),
        temperature_config: miner.supports_temperature_config(),
    }
}

pub fn tail_logs(log: &str, max_lines: u32, grep: Option<&str>) -> (Vec<String>, bool) {
    let lines: Vec<&str> = log.lines().collect();
    let truncated = lines.len() > max_lines as usize;
    let start = lines.len().saturating_sub(max_lines as usize);
    let mut result: Vec<String> = lines[start..]
        .iter()
        .map(|line| (*line).to_string())
        .collect();
    if let Some(pattern) = grep {
        result.retain(|line| line.contains(pattern));
    }
    (result, truncated)
}

pub fn firmware_key(device: &asic_rs::core::data::device::DeviceInfo) -> String {
    device.firmware.to_string().to_lowercase()
}
