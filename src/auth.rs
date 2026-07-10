use std::net::IpAddr;

use asic_rs::core::traits::miner::MinerAuth;
use ipnet::IpNet;

use crate::config::{AppConfig, CredentialEntry, CredentialsConfig};

pub struct AuthResolver {
    credentials: CredentialsConfig,
}

impl AuthResolver {
    pub fn new(config: &AppConfig) -> Self {
        Self {
            credentials: config.credentials.clone(),
        }
    }

    pub fn resolve(&self, ip: IpAddr, firmware_key: Option<&str>) -> MinerAuth {
        if let Some(auth) = self.resolve_host(ip) {
            return auth;
        }
        if let Some(auth) = self.resolve_cidr(ip) {
            return auth;
        }
        if let Some(firmware) = firmware_key {
            if let Some(auth) = self.resolve_firmware(firmware) {
                return auth;
            }
        }
        self.resolve_default()
    }

    fn resolve_host(&self, ip: IpAddr) -> Option<MinerAuth> {
        self.credentials
            .host
            .get(&ip.to_string())
            .and_then(entry_to_auth)
    }

    fn resolve_cidr(&self, ip: IpAddr) -> Option<MinerAuth> {
        let mut matches: Vec<_> = self
            .credentials
            .cidr
            .iter()
            .filter_map(|(cidr, entry)| {
                let net = cidr.parse::<IpNet>().ok()?;
                if net.contains(&ip) {
                    Some((net.prefix_len(), entry))
                } else {
                    None
                }
            })
            .collect();
        matches.sort_by(|a, b| b.0.cmp(&a.0));
        matches.first().and_then(|(_, entry)| entry_to_auth(entry))
    }

    fn resolve_firmware(&self, firmware: &str) -> Option<MinerAuth> {
        self.credentials
            .firmware
            .get(firmware)
            .and_then(entry_to_auth)
    }

    fn resolve_default(&self) -> MinerAuth {
        self.credentials
            .default
            .as_ref()
            .and_then(entry_to_auth)
            .unwrap_or_else(|| MinerAuth::new("", ""))
    }
}

fn entry_to_auth(entry: &CredentialEntry) -> Option<MinerAuth> {
    if let Some(token) = &entry.token {
        return Some(MinerAuth::from_token(token.clone()));
    }
    let username = entry.username.clone().unwrap_or_default();
    let password = entry.password.clone().unwrap_or_default();
    Some(MinerAuth::new(username, password))
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::*;
    use crate::config::{AppConfig, CredentialEntry, CredentialsConfig};

    fn config_with(credentials: CredentialsConfig) -> AuthResolver {
        let mut config = AppConfig::default();
        config.credentials = credentials;
        AuthResolver::new(&config)
    }

    #[test]
    fn resolution_order_host_over_cidr() {
        let resolver = config_with(CredentialsConfig {
            default: Some(CredentialEntry {
                username: Some("default".into()),
                password: Some("default".into()),
                ..Default::default()
            }),
            cidr: [(
                "10.0.31.0/24".into(),
                CredentialEntry {
                    username: Some("cidr".into()),
                    password: Some("cidr".into()),
                    ..Default::default()
                },
            )]
            .into(),
            host: [(
                "10.0.31.44".into(),
                CredentialEntry {
                    username: Some("host".into()),
                    password: Some("host".into()),
                    ..Default::default()
                },
            )]
            .into(),
            firmware: HashMap::new(),
        });
        let ip: IpAddr = "10.0.31.44".parse().expect("ip");
        let auth = resolver.resolve(ip, None);
        assert_eq!(auth.username(), "host");
    }

    #[test]
    fn firmware_fallback() {
        let resolver = config_with(CredentialsConfig {
            default: Some(CredentialEntry {
                username: Some("default".into()),
                password: Some("default".into()),
                ..Default::default()
            }),
            firmware: [(
                "whatsminer".into(),
                CredentialEntry {
                    username: Some("admin".into()),
                    password: Some("admin".into()),
                    ..Default::default()
                },
            )]
            .into(),
            ..Default::default()
        });
        let ip: IpAddr = "10.0.0.1".parse().expect("ip");
        let auth = resolver.resolve(ip, Some("whatsminer"));
        assert_eq!(auth.username(), "admin");
    }
}