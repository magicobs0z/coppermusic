use crate::http::HttpClient;
use crate::provider::MusicProvider;
use crate::providers::{Provider, ProviderKind};
use player_domain::{PlayerError, PlayerResult, ProviderId, ProviderInfo};
use std::collections::BTreeMap;
use std::sync::Arc;

/// 进程内唯一的平台集合。只构造启用平台，禁用平台不会发任何请求。
pub struct ProviderRegistry {
    providers: BTreeMap<ProviderId, Arc<Provider>>,
}

impl ProviderRegistry {
    pub fn new(enabled: &[ProviderId]) -> Self {
        let http = HttpClient::new();
        let mut providers = BTreeMap::new();
        for kind in ProviderKind::ALL {
            let id = kind.id();
            if enabled.contains(&id) || enabled.is_empty() {
                providers.insert(id, Arc::new(Provider::new(kind, http.clone())));
            }
        }
        Self { providers }
    }

    pub fn get(&self, id: ProviderId) -> PlayerResult<Arc<Provider>> {
        self.providers.get(&id).cloned().ok_or_else(|| {
            PlayerError::new(
                player_domain::ErrorCode::ProviderUnsupported,
                format!("{} 未启用", id.label()),
            )
        })
    }

    pub fn find(&self, id: ProviderId) -> Option<Arc<Provider>> {
        self.providers.get(&id).cloned()
    }

    pub fn all(&self) -> Vec<Arc<Provider>> {
        self.providers.values().cloned().collect()
    }

    pub fn ids(&self) -> Vec<ProviderId> {
        self.providers.keys().copied().collect()
    }

    pub fn infos(&self) -> Vec<ProviderInfo> {
        self.providers
            .values()
            .map(|provider| provider.info())
            .collect()
    }

    pub fn set_cookie(&self, id: ProviderId, cookie: Option<String>) {
        if let Some(provider) = self.providers.get(&id) {
            provider.set_cookie(cookie);
        }
    }

    pub fn as_trait(&self, id: ProviderId) -> Option<Arc<dyn MusicProvider>> {
        self.providers
            .get(&id)
            .cloned()
            .map(|provider| provider as Arc<dyn MusicProvider>)
    }
}
