//! 模组内 i18n：键与启动器模块语言包对齐（`scripts/gen-mod-i18n.mjs` 生成）。
//!
//! 覆盖层不读启动器的语言包文件：数据在构建期导出成 `i18n_data.rs`，
//! 运行时只按当前语言查表，缺键回退到键名本身（便于发现漏翻）。

use crate::i18n_data::ENTRIES;
use std::collections::HashMap;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::OnceLock;

/// 覆盖层语言。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lang {
    ZhCn,
    EnUs,
}

impl Lang {
    const fn code(self) -> u8 {
        match self {
            Lang::ZhCn => 0,
            Lang::EnUs => 1,
        }
    }

    fn from_code(code: u8) -> Self {
        match code {
            1 => Lang::EnUs,
            _ => Lang::ZhCn,
        }
    }
}

static LANG: AtomicU8 = AtomicU8::new(0);

/// 切换语言（默认 zh-CN）。
pub fn set_lang(lang: Lang) {
    LANG.store(lang.code(), Ordering::Release);
}

pub fn lang() -> Lang {
    Lang::from_code(LANG.load(Ordering::Acquire))
}

type Table = HashMap<&'static str, (&'static str, &'static str)>;

fn table() -> &'static Table {
    static TABLE: OnceLock<Table> = OnceLock::new();
    TABLE.get_or_init(|| {
        ENTRIES
            .iter()
            .map(|entry| (entry.key, (entry.zh_cn, entry.en_us)))
            .collect()
    })
}

/// 取文案；缺键返回键名本身。
pub fn t(key: &str) -> &'static str {
    match table().get(key) {
        Some((zh, en)) => {
            if lang() == Lang::EnUs {
                en
            } else {
                zh
            }
        }
        // 漏翻必须能看出来：返回键名而不是空串。
        None => leak(key),
    }
}

/// 取文案并替换 `{name}` 占位符。
pub fn t_with(key: &str, args: &[(&str, &str)]) -> String {
    let mut text = t(key).to_owned();
    for (name, value) in args {
        text = text.replace(&format!("{{{name}}}"), value);
    }
    text
}

/// 缺键时把键名泄漏成 `&'static str`：只在开发期出现，次数极少。
fn leak(key: &str) -> &'static str {
    Box::leak(key.to_owned().into_boxed_str())
}

/// 语言包条目数（自检用）。
pub fn entry_count() -> usize {
    ENTRIES.len()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    /// 语言是全局状态：并行测试必须串行切换。
    static LANGUAGE: Mutex<()> = Mutex::new(());

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        LANGUAGE.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[test]
    fn both_languages_resolve_the_same_keys() {
        let _guard = lock();
        for entry in ENTRIES {
            set_lang(Lang::ZhCn);
            assert_eq!(t(entry.key), entry.zh_cn);
            set_lang(Lang::EnUs);
            assert_eq!(t(entry.key), entry.en_us);
        }
        set_lang(Lang::ZhCn);
    }

    #[test]
    fn default_language_is_zh_cn() {
        let _guard = lock();
        set_lang(Lang::ZhCn);
        assert_eq!(lang(), Lang::ZhCn);
        assert_eq!(t("back"), "返回");
        set_lang(Lang::EnUs);
        assert_eq!(t("back"), "Back");
        set_lang(Lang::ZhCn);
    }

    #[test]
    fn missing_key_falls_back_to_the_key_itself() {
        let _guard = lock();
        assert_eq!(t("no.such.key"), "no.such.key");
    }

    #[test]
    fn placeholders_are_replaced() {
        let _guard = lock();
        for lang in [Lang::ZhCn, Lang::EnUs] {
            set_lang(lang);
            let text = t_with("trackCount", &[("count", "12")]);
            assert!(text.contains("12"), "{text} 应包含替换值");
            assert!(!text.contains("{count}"), "{text} 不应残留占位符");
        }
        set_lang(Lang::ZhCn);
    }

    #[test]
    fn every_entry_is_non_empty_in_both_languages() {
        assert!(entry_count() > 100);
        for entry in ENTRIES {
            assert!(!entry.zh_cn.is_empty(), "{} 的中文为空", entry.key);
            assert!(!entry.en_us.is_empty(), "{} 的英文为空", entry.key);
        }
    }
}
