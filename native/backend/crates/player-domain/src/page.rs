use serde::{Deserialize, Serialize};

pub const DEFAULT_PAGE: u32 = 1;
pub const DEFAULT_LIMIT: u32 = 30;
pub const MAX_LIMIT: u32 = 100;

/// 分页请求参数。越界值在 `normalized` 里收敛，避免把非法分页传给平台。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PageRequest {
    #[serde(default = "default_page")]
    pub page: u32,
    #[serde(default = "default_limit")]
    pub limit: u32,
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            page: DEFAULT_PAGE,
            limit: DEFAULT_LIMIT,
        }
    }
}

impl PageRequest {
    pub fn new(page: u32, limit: u32) -> Self {
        Self { page, limit }
    }

    pub fn normalized(self) -> Self {
        Self {
            page: self.page.max(1),
            limit: self.limit.clamp(1, MAX_LIMIT),
        }
    }

    pub fn offset(self) -> u32 {
        let page = self.normalized();
        (page.page - 1) * page.limit
    }
}

fn default_page() -> u32 {
    DEFAULT_PAGE
}

fn default_limit() -> u32 {
    DEFAULT_LIMIT
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Page<T> {
    pub items: Vec<T>,
    pub page: u32,
    pub limit: u32,
    pub has_more: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub total: Option<u64>,
}

impl<T> Page<T> {
    pub fn new(items: Vec<T>, request: PageRequest, total: Option<u64>) -> Self {
        let request = request.normalized();
        let has_more = match total {
            Some(total) => request.offset() as u64 + (items.len() as u64) < total,
            None => items.len() as u64 == request.limit as u64,
        };
        Self {
            items,
            page: request.page,
            limit: request.limit,
            has_more,
            total,
        }
    }

    pub fn empty(request: PageRequest) -> Self {
        Self::new(Vec::new(), request, Some(0))
    }

    pub fn map<U>(self, f: impl FnMut(T) -> U) -> Page<U> {
        Page {
            items: self.items.into_iter().map(f).collect(),
            page: self.page,
            limit: self.limit,
            has_more: self.has_more,
            total: self.total,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn normalizes_and_computes_has_more() {
        let request = PageRequest::new(0, 500).normalized();
        assert_eq!(request, PageRequest::new(1, MAX_LIMIT));
        assert_eq!(PageRequest::new(3, 10).offset(), 20);
        let page = Page::new(vec![1, 2, 3], PageRequest::new(1, 3), Some(4));
        assert!(page.has_more);
        let last = Page::new(vec![4], PageRequest::new(2, 3), Some(4));
        assert!(!last.has_more);
    }
}
