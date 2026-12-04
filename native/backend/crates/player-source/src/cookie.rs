use std::collections::BTreeMap;

/// 从 `a=1; b=2` 形式的 Cookie 头里取一个值。
pub fn cookie_value<'a>(header: &'a str, name: &str) -> Option<&'a str> {
    header.split(';').find_map(|part| {
        let (key, value) = part.trim().split_once('=')?;
        (key.trim() == name && !value.is_empty()).then_some(value)
    })
}

pub fn cookie_pairs(header: &str) -> BTreeMap<String, String> {
    let mut pairs = BTreeMap::new();
    for part in header.split(';') {
        if let Some((key, value)) = part.trim().split_once('=') {
            let key = key.trim();
            if !key.is_empty() && !value.is_empty() {
                pairs.insert(key.to_owned(), value.to_owned());
            }
        }
    }
    pairs
}

/// 把 Set-Cookie 合并进已有 cookie；`Max-Age=0` 或空值的项视为删除。
/// 只保留名字在 `wanted` 里的项；`wanted` 为空表示全部保留。
pub fn merge_set_cookies(
    existing: Option<&str>,
    set_cookies: &[String],
    wanted: &[&str],
) -> String {
    let mut pairs = existing.map(cookie_pairs).unwrap_or_default();
    for header in set_cookies {
        let Some(first) = header.split(';').next() else {
            continue;
        };
        let Some((name, value)) = first.trim().split_once('=') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if name.is_empty() {
            continue;
        }
        let expired = value.is_empty()
            || header
                .split(';')
                .any(|part| part.trim().eq_ignore_ascii_case("max-age=0"));
        if !wanted.is_empty() && !wanted.contains(&name) {
            continue;
        }
        if expired {
            pairs.remove(name);
        } else {
            pairs.insert(name.to_owned(), value.to_owned());
        }
    }
    pairs
        .into_iter()
        .map(|(key, value)| format!("{key}={value}"))
        .collect::<Vec<_>>()
        .join("; ")
}

/// QQ Music 的 g_tk 哈希。
pub fn hash33(key: &str) -> u32 {
    let mut hash: u32 = 5381;
    for ch in key.chars() {
        hash = hash.wrapping_add(hash << 5).wrapping_add(ch as u32);
    }
    hash & 0x7fff_ffff
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn merges_and_filters_cookies() {
        let merged = merge_set_cookies(
            Some("os=pc; MUSIC_U=old"),
            &[
                "MUSIC_U=new; Path=/; HttpOnly".into(),
                "__csrf=token; Path=/".into(),
                "NMTID=; Max-Age=0".into(),
                "ignored=1; Path=/".into(),
            ],
            &["MUSIC_U", "__csrf", "NMTID"],
        );
        assert_eq!(merged, "MUSIC_U=new; __csrf=token; os=pc");
        assert_eq!(cookie_value(&merged, "MUSIC_U"), Some("new"));
        assert_eq!(cookie_value(&merged, "NMTID"), None);
    }

    #[test]
    fn hash33_is_stable() {
        assert_eq!(hash33(""), 5381);
        assert_eq!(hash33("a"), 177670);
    }
}
