use player_domain::RepeatMode;

pub fn next_index(len: usize, current: usize, repeat: RepeatMode, shuffle: bool) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if shuffle {
        if len == 1 {
            return matches!(repeat, RepeatMode::All | RepeatMode::One).then_some(0);
        }
        let mut next = current;
        while next == current {
            next = rand::random::<usize>() % len;
        }
        return Some(next);
    }
    if current + 1 < len {
        return Some(current + 1);
    }
    matches!(repeat, RepeatMode::All).then_some(0)
}

pub fn previous_index(len: usize, current: usize, repeat: RepeatMode) -> Option<usize> {
    if len == 0 {
        return None;
    }
    if current > 0 {
        return Some(current - 1);
    }
    matches!(repeat, RepeatMode::All).then_some(len - 1)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeat_and_wrap() {
        assert_eq!(next_index(3, 1, RepeatMode::Off, false), Some(2));
        assert_eq!(next_index(3, 2, RepeatMode::Off, false), None);
        assert_eq!(next_index(3, 2, RepeatMode::All, false), Some(0));
        assert_eq!(previous_index(3, 0, RepeatMode::Off), None);
        assert_eq!(previous_index(3, 0, RepeatMode::All), Some(2));
    }
}
