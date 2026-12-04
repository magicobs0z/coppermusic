use lx_core::LyricInfo;
use player_domain::{LyricFormat, LyricLine, LyricWord, Lyrics};
use std::collections::BTreeMap;

pub fn lyrics_from_lx(info: &LyricInfo) -> Lyrics {
    let translation = info
        .tlyric
        .as_deref()
        .map(parse_lrc_map)
        .unwrap_or_default();
    if let Some(yrc) = info
        .lxlyric
        .as_deref()
        .filter(|value| !value.trim().is_empty())
    {
        if let Some(lines) = parse_yrc(yrc, &translation) {
            return Lyrics {
                format: LyricFormat::Yrc,
                lines,
                translation: None,
            };
        }
    }
    let mut lines: Vec<LyricLine> = parse_lrc(&info.lyric)
        .into_iter()
        .map(|(start, text)| LyricLine {
            start_ms: start,
            end_ms: 0,
            text,
            translation: translation.get(&start).cloned(),
            words: Vec::new(),
        })
        .collect();
    finish_ends(&mut lines);
    Lyrics {
        format: LyricFormat::Lrc,
        lines,
        translation: None,
    }
}

fn finish_ends(lines: &mut [LyricLine]) {
    for index in 0..lines.len() {
        if lines[index].end_ms > lines[index].start_ms {
            continue;
        }
        lines[index].end_ms = lines
            .get(index + 1)
            .map(|next| next.start_ms)
            .unwrap_or(lines[index].start_ms + 5_000);
    }
}

fn parse_lrc_map(text: &str) -> BTreeMap<u64, String> {
    parse_lrc(text).into_iter().collect()
}

fn parse_lrc(text: &str) -> Vec<(u64, String)> {
    let mut result = Vec::new();
    for line in text.lines() {
        let mut rest = line.trim_start();
        let mut stamps = Vec::new();
        while rest.starts_with('[') {
            let Some(end) = rest.find(']') else {
                break;
            };
            let tag = &rest[1..end];
            if let Some(stamp) = parse_stamp(tag) {
                stamps.push(stamp);
            }
            rest = rest[end + 1..].trim_start();
        }
        let content = rest.trim();
        if content.is_empty() {
            continue;
        }
        for stamp in stamps {
            result.push((stamp, content.to_owned()));
        }
    }
    result.sort_by_key(|(start, _)| *start);
    result
}

fn parse_stamp(tag: &str) -> Option<u64> {
    let parts: Vec<&str> = tag.trim().split(':').collect();
    let (minutes, rest) = match parts.as_slice() {
        [minutes, rest] => (minutes.parse::<u64>().ok()?, *rest),
        [hours, minutes, rest] => (
            hours.parse::<u64>().ok()? * 60 + minutes.parse::<u64>().ok()?,
            *rest,
        ),
        _ => return None,
    };
    let (seconds, fraction) = match rest.split_once('.') {
        Some((seconds, fraction)) => (seconds.parse::<u64>().ok()?, fraction),
        None => match rest.split_once(':') {
            Some((seconds, fraction)) => (seconds.parse::<u64>().ok()?, fraction),
            None => (rest.parse::<u64>().ok()?, ""),
        },
    };
    if seconds >= 60 {
        return None;
    }
    let mut millis = fraction.chars().take(3).collect::<String>();
    while millis.len() < 3 {
        millis.push('0');
    }
    let millis = millis.parse::<u64>().unwrap_or(0);
    Some(minutes * 60_000 + seconds * 1_000 + millis)
}

/// LX 逐字格式：`[mm:ss.xxx]<offsetMs,durMs>字...`
fn parse_yrc(text: &str, translation: &BTreeMap<u64, String>) -> Option<Vec<LyricLine>> {
    let mut lines = Vec::new();
    for line in text.lines() {
        let line = line.trim();
        if !line.starts_with('[') {
            continue;
        }
        let end = line.find(']')?;
        let start = parse_stamp(&line[1..end])?;
        let mut rest = &line[end + 1..];
        let mut words = Vec::new();
        let mut plain = String::new();
        while let Some(open) = rest.find('<') {
            let plain_part = &rest[..open];
            plain.push_str(plain_part);
            let Some(close) = rest[open..].find('>').map(|index| index + open) else {
                break;
            };
            let tag = &rest[open + 1..close];
            let mut numbers = tag
                .split(',')
                .filter_map(|value| value.trim().parse::<u64>().ok());
            let offset = numbers.next().unwrap_or(0);
            let duration = numbers.next().unwrap_or(0);
            let after = &rest[close + 1..];
            let next_open = after.find('<').unwrap_or(after.len());
            let word_text = &after[..next_open];
            plain.push_str(word_text);
            if !word_text.is_empty() {
                words.push(LyricWord {
                    start_ms: start + offset,
                    end_ms: start + offset + duration,
                    text: word_text.to_owned(),
                });
            }
            rest = &after[next_open..];
        }
        plain.push_str(rest);
        if plain.trim().is_empty() && words.is_empty() {
            continue;
        }
        let end_ms = words
            .last()
            .map(|word| word.end_ms)
            .unwrap_or_else(|| start + 5_000);
        lines.push(LyricLine {
            start_ms: start,
            end_ms,
            text: plain.trim().to_owned(),
            translation: translation.get(&start).cloned(),
            words,
        });
    }
    if lines.is_empty() {
        return None;
    }
    lines.sort_by_key(|line| line.start_ms);
    Some(lines)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_lrc_and_translation() {
        let info = LyricInfo {
            lyric: "[00:01.00]第一行\n[00:03.500][00:04.00]重复\n".into(),
            tlyric: Some("[00:01.00]line1\n[00:03.50]repeat\n".into()),
            ..Default::default()
        };
        let lyrics = lyrics_from_lx(&info);
        assert_eq!(lyrics.format, LyricFormat::Lrc);
        assert_eq!(lyrics.lines.len(), 3);
        let first = &lyrics.lines[0];
        assert_eq!(first.start_ms, 1_000);
        assert_eq!(first.end_ms, 3_500);
        assert_eq!(first.translation.as_deref(), Some("line1"));
    }

    #[test]
    fn parses_word_level_yrc() {
        let info = LyricInfo {
            lyric: "[00:01.00]你好\n".into(),
            lxlyric: Some("[00:01.000]<0,300>你<300,400>好<700,100>！\n".into()),
            ..Default::default()
        };
        let lyrics = lyrics_from_lx(&info);
        assert_eq!(lyrics.format, LyricFormat::Yrc);
        let line = &lyrics.lines[0];
        assert_eq!(line.text, "你好！");
        assert_eq!(line.words.len(), 3);
        assert_eq!(line.words[1].start_ms, 1_300);
        assert_eq!(line.end_ms, 1_800);
    }
}
