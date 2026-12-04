use crate::provider::MusicProvider;
use crate::registry::ProviderRegistry;
use futures::future::join_all;
use player_domain::{Page, PageRequest, ProviderHits, ProviderId, SearchPage, Track};
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

/// 并发请求所有启用平台，再按平台轮流合并，保证各平台都有露出。
pub async fn search_all(
    registry: &ProviderRegistry,
    enabled: &[ProviderId],
    query: &str,
    page: PageRequest,
) -> SearchPage {
    let providers: Vec<Arc<crate::providers::Provider>> = registry
        .all()
        .into_iter()
        .filter(|provider| enabled.is_empty() || enabled.contains(&provider.id()))
        .collect();
    let results = join_all(providers.into_iter().map(|provider| {
        let query = query.to_owned();
        async move {
            let id = provider.id();
            (
                id,
                MusicProvider::search(provider.as_ref(), &query, page).await,
            )
        }
    }))
    .await;

    let mut per_provider: BTreeMap<ProviderId, Page<Track>> = BTreeMap::new();
    let mut hits: BTreeMap<String, ProviderHits> = BTreeMap::new();
    for (id, result) in results {
        match result {
            Ok(page) => {
                hits.insert(
                    id.to_string(),
                    ProviderHits {
                        count: page.total.unwrap_or(page.items.len() as u64),
                        has_more: page.has_more,
                        error: None,
                    },
                );
                per_provider.insert(id, page);
            }
            Err(error) => {
                hits.insert(
                    id.to_string(),
                    ProviderHits {
                        count: 0,
                        has_more: false,
                        error: Some(error.code.to_string()),
                    },
                );
            }
        }
    }

    let mut merged: Vec<Track> = Vec::new();
    let mut index = 0;
    loop {
        let mut pushed = false;
        for page in per_provider.values() {
            if let Some(track) = page.items.get(index) {
                merged.push(track.clone());
                pushed = true;
            }
        }
        if !pushed {
            break;
        }
        index += 1;
    }

    let has_more = per_provider.values().any(|page| page.has_more);
    let total: Option<u64> = if per_provider.values().all(|page| page.total.is_some()) {
        Some(per_provider.values().filter_map(|page| page.total).sum())
    } else {
        None
    };
    SearchPage {
        items: merged,
        page: page.normalized().page,
        limit: page.normalized().limit,
        has_more,
        total,
        by_provider: hits,
    }
}

pub async fn suggest_all(
    registry: &ProviderRegistry,
    enabled: &[ProviderId],
    query: &str,
) -> Vec<String> {
    let providers: Vec<_> = registry
        .all()
        .into_iter()
        .filter(|provider| enabled.is_empty() || enabled.contains(&provider.id()))
        .collect();
    let results = join_all(providers.into_iter().map(|provider| {
        let query = query.to_owned();
        async move { MusicProvider::suggest(provider.as_ref(), &query).await }
    }))
    .await;
    let mut seen = BTreeSet::new();
    let mut keywords = Vec::new();
    for result in results.into_iter().flatten() {
        for keyword in result {
            if seen.insert(keyword.clone()) {
                keywords.push(keyword);
            }
        }
    }
    keywords.truncate(20);
    keywords
}

pub async fn hot_keywords_all(registry: &ProviderRegistry, enabled: &[ProviderId]) -> Vec<String> {
    let providers: Vec<_> = registry
        .all()
        .into_iter()
        .filter(|provider| enabled.is_empty() || enabled.contains(&provider.id()))
        .collect();
    let results = join_all(
        providers
            .into_iter()
            .map(|provider| async move { MusicProvider::hot_keywords(provider.as_ref()).await }),
    )
    .await;
    let mut seen = BTreeSet::new();
    let mut keywords = Vec::new();
    for result in results.into_iter().flatten() {
        for keyword in result {
            if seen.insert(keyword.clone()) {
                keywords.push(keyword);
            }
        }
    }
    keywords.truncate(20);
    keywords
}
