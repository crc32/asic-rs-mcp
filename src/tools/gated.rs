use std::path::{Component, Path, PathBuf};

use asic_rs::core::data::firmware::FirmwareImage;
use serde::Deserialize;
use serde_json::{json, Value};

use crate::{
    error::{from_anyhow, gated, invalid_input, unsupported},
    server::AsicRsMcpServer,
    tools::discovery::{parse_ip, resolve_cached},
};

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct FactoryResetInput {
    pub ip: String,
}

pub async fn factory_reset(server: &AsicRsMcpServer, input: FactoryResetInput) -> Value {
    if !server.config.gates.enable_destructive {
        return gated("factory_reset");
    }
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
        if !miner.supports_factory_reset() {
            return unsupported("factory_reset", &input.ip);
        }
    }
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.factory_reset().await
    }
    .await
    {
        Ok(_) => {
            server.cache.invalidate(ip).await;
            json!({ "ip": input.ip, "factory_reset": true })
        }
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct ChangeMinerPasswordInput {
    pub ip: String,
    pub new_password: String,
}

pub async fn change_miner_password(
    server: &AsicRsMcpServer,
    input: ChangeMinerPasswordInput,
) -> Value {
    if !server.config.gates.enable_destructive {
        return gated("change_miner_password");
    }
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
        if !miner.supports_change_password() {
            return unsupported("change_password", &input.ip);
        }
    }
    let password = input.new_password.clone();
    match async {
        let mut miner = server.cache.lock(&cached).await;
        miner.change_password(&password).await
    }
    .await
    {
        Ok(_) => {
            server.cache.invalidate(ip).await;
            json!({
                "ip": input.ip,
                "password_changed": true,
                "warning": "static config credentials for this host may now be stale"
            })
        }
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct UpgradeFirmwareInput {
    pub ip: String,
    pub image_path: String,
}

pub async fn upgrade_firmware(server: &AsicRsMcpServer, input: UpgradeFirmwareInput) -> Value {
    if !server.config.gates.enable_firmware {
        return gated("upgrade_firmware");
    }
    let image_dir = match &server.config.firmware.image_dir {
        Some(dir) => dir,
        None => return invalid_input("firmware.image_dir is not configured"),
    };

    let resolved = match resolve_firmware_path(image_dir, &input.image_path) {
        Ok(path) => path,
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
        if !miner.supports_upgrade_firmware() {
            return unsupported("upgrade_firmware", &input.ip);
        }
    }

    let image = match FirmwareImage::from_file(&resolved) {
        Ok(image) => image,
        Err(err) => return invalid_input(err.to_string()),
    };
    match async {
        let miner = server.cache.lock(&cached).await;
        miner.upgrade_firmware(image).await
    }
    .await
    {
        Ok(_) => {
            server.cache.invalidate(ip).await;
            json!({ "ip": input.ip, "upgraded": true, "image": input.image_path })
        }
        Err(err) => from_anyhow(&err, Some(&input.ip)),
    }
}

#[derive(Debug, Deserialize, schemars::JsonSchema)]
pub struct RawApiCommandInput {
    pub ip: String,
    pub command: String,
    pub parameters: Option<serde_json::Value>,
    pub method: Option<String>,
}

pub async fn raw_api_command(server: &AsicRsMcpServer, input: RawApiCommandInput) -> Value {
    if !server.config.gates.enable_raw {
        return gated("raw_api_command");
    }
    let _ = server;
    json!({
        "error": {
            "kind": "unsupported",
            "message": "raw_api_command is registered but passthrough wiring is not yet implemented",
            "ip": input.ip
        }
    })
}

fn resolve_firmware_path(image_dir: &str, image_path: &str) -> Result<PathBuf, String> {
    let base = Path::new(image_dir)
        .canonicalize()
        .map_err(|e| e.to_string())?;
    let candidate = Path::new(image_path);
    if candidate.is_absolute() {
        return Err("image_path must be relative to firmware.image_dir".into());
    }
    for component in candidate.components() {
        if matches!(
            component,
            Component::ParentDir | Component::RootDir | Component::Prefix(_)
        ) {
            return Err("path traversal is not allowed in image_path".into());
        }
    }
    let joined = base.join(candidate);
    let canonical = joined.canonicalize().map_err(|e| e.to_string())?;
    if !canonical.starts_with(&base) {
        return Err("resolved firmware path escapes image_dir".into());
    }
    Ok(canonical)
}
