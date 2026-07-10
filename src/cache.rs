use std::{
    collections::HashMap,
    net::IpAddr,
    sync::Arc,
    time::{Duration, Instant},
};

use asic_rs::{
    MinerFactory,
    core::{
        data::device::DeviceInfo,
        traits::miner::Miner,
    },
};
use tokio::sync::{Mutex, MutexGuard, RwLock};

#[expect(unused_imports, reason = "HasAuth must be in scope for set_auth on miner handles")]
use asic_rs::core::traits::miner::HasAuth;
use crate::{auth::AuthResolver, config::AppConfig};

pub struct MinerCache {
    entries: RwLock<HashMap<IpAddr, Arc<CachedMiner>>>,
    ttl: Duration,
    max_entries: usize,
    auth: AuthResolver,
}

pub type CachedMinerHandle = Arc<CachedMiner>;

pub struct CachedMiner {
    miner: Mutex<Box<dyn Miner>>,
    identified_at: Instant,
    pub device: DeviceInfo,
}

pub struct ResolveResult {
    pub miner: Option<CachedMinerHandle>,
    pub cache_hit: bool,
}

impl MinerCache {
    pub fn new(config: &AppConfig, auth: AuthResolver) -> Self {
        Self {
            entries: RwLock::new(HashMap::new()),
            ttl: Duration::from_secs(config.cache.ttl_secs),
            max_entries: config.cache.max_entries,
            auth,
        }
    }

    pub async fn get_or_identify(
        &self,
        factory: &MinerFactory,
        ip: IpAddr,
        firmware_key: Option<&str>,
    ) -> anyhow::Result<ResolveResult> {
        if let Some(cached) = self.get_valid(ip).await {
            return Ok(ResolveResult {
                miner: Some(cached),
                cache_hit: true,
            });
        }

        let auth = self.auth.resolve(ip, firmware_key);
        let miner = match factory.get_miner(ip).await? {
            Some(mut miner) => {
                miner.set_auth(auth);
                miner
            }
            None => {
                return Ok(ResolveResult {
                    miner: None,
                    cache_hit: false,
                });
            }
        };

        let device = miner.get_device_info();
        let cached = Arc::new(CachedMiner {
            miner: Mutex::new(miner),
            identified_at: Instant::now(),
            device,
        });
        self.insert(ip, cached.clone()).await;
        Ok(ResolveResult {
            miner: Some(cached),
            cache_hit: false,
        })
    }
    pub async fn store(&self, ip: IpAddr, miner: Box<dyn Miner>) {
        let device = miner.get_device_info();
        let cached = Arc::new(CachedMiner {
            miner: Mutex::new(miner),
            identified_at: Instant::now(),
            device,
        });
        self.insert(ip, cached).await;
    }

    pub async fn invalidate(&self, ip: IpAddr) {
        let mut entries = self.entries.write().await;
        entries.remove(&ip);
    }

    pub async fn lock<'a>(
        &'a self,
        cached: &'a CachedMinerHandle,
    ) -> MutexGuard<'a, Box<dyn Miner>> {
        cached.miner.lock().await
    }

    async fn get_valid(&self, ip: IpAddr) -> Option<CachedMinerHandle> {
        let entries = self.entries.read().await;
        let cached = entries.get(&ip)?;
        if cached.identified_at.elapsed() > self.ttl {
            return None;
        }
        Some(cached.clone())
    }

    async fn insert(&self, ip: IpAddr, cached: CachedMinerHandle) {
        let mut entries = self.entries.write().await;
        if entries.len() >= self.max_entries && !entries.contains_key(&ip) {
            if let Some(oldest_ip) = entries
                .iter()
                .min_by_key(|(_, v)| v.identified_at)
                .map(|(k, _)| *k)
            {
                entries.remove(&oldest_ip);
            }
        }
        entries.insert(ip, cached);
    }
}
