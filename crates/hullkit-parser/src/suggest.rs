//! "Did you mean" suggestions by edit distance.

/// The candidate closest to `input`, if it is within two edits and closer than a full rewrite.
pub(crate) fn closest<'a>(
    input: &str,
    candidates: impl IntoIterator<Item = &'a str>,
) -> Option<&'a str> {
    candidates
        .into_iter()
        .map(|candidate| (distance(input, candidate), candidate))
        .filter(|&(d, candidate)| {
            d <= 2 && d < input.chars().count().max(candidate.chars().count())
        })
        .min_by_key(|&(d, _)| d)
        .map(|(_, candidate)| candidate)
}

/// Levenshtein distance, counting characters.
fn distance(a: &str, b: &str) -> usize {
    let b: Vec<char> = b.chars().collect();
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, ca) in a.chars().enumerate() {
        let mut diagonal = row.first().copied().unwrap_or_default();
        if let Some(first) = row.first_mut() {
            *first = i + 1;
        }
        for (j, cb) in b.iter().enumerate() {
            let substitute = diagonal + usize::from(ca != *cb);
            let delete = row.get(j + 1).copied().unwrap_or_default() + 1;
            let insert = row.get(j).copied().unwrap_or_default() + 1;
            diagonal = row.get(j + 1).copied().unwrap_or_default();
            if let Some(cell) = row.get_mut(j + 1) {
                *cell = substitute.min(delete).min(insert);
            }
        }
    }
    row.last().copied().unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::{closest, distance};

    #[test]
    fn distances() {
        assert_eq!(distance("", ""), 0);
        assert_eq!(distance("env", "env"), 0);
        assert_eq!(distance("evn", "env"), 2);
        assert_eq!(distance("enviroment", "environment"), 1);
        assert_eq!(distance("", "abc"), 3);
    }

    #[test]
    fn suggestions() {
        assert_eq!(
            closest("enviroment", ["environment", "force"]),
            Some("environment")
        );
        assert_eq!(closest("xyz", ["environment", "force"]), None);
        assert_eq!(closest("ab", ["cd"]), None);
    }
}
