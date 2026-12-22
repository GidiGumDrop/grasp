//! Which names a file uses, going by its text: an identifier anywhere but in a comment, strings
//! included, more often than the file defines it. That takes a name to be used in some cases
//! where it is not, and never the other way round.

use grasp_ir::Numbered;
use rustc_hash::FxHashMap;

/// The identifiers of `text` that are not inside one of `comments`.
fn words<'t>(text: &'t str, comments: &[(u32, u32)]) -> impl Iterator<Item = &'t str> {
    let ends = comments.iter().map(|c| c.1 as usize);
    let starts = comments.iter().map(|c| c.0 as usize);
    let from = std::iter::once(0).chain(ends);
    let to = starts.chain([text.len()]);
    from.zip(to)
        .filter_map(|(from, to)| text.get(from..to))
        .flat_map(|code| code.split(|c: char| c != '_' && c != '$' && !c.is_alphanumeric()))
        .filter(|w| w.starts_with(|c: char| !c.is_numeric()))
}

/// Notes in `file` the names that `text`, which it was read from, mentions, and those of
/// parameters.
pub fn note(file: &mut Numbered, text: &str, comments: &[(u32, u32)]) {
    let mut at: FxHashMap<&str, usize> = FxHashMap::default();
    let mut found: Vec<(&str, usize)> = vec![];
    for word in words(text, comments) {
        let i = *at.entry(word).or_insert(found.len());
        match found.get_mut(i) {
            Some((_, times)) => *times += 1,
            None => found.push((word, 1)),
        }
    }
    for d in &file.ir.defs {
        let name = file.names[d.sym].rsplit('.').next().unwrap_or_default();
        if let Some(&i) = at.get(name) {
            found[i].1 = found[i].1.saturating_sub(1);
        }
    }
    for (word, _) in found.iter().filter(|(_, times)| *times > 0) {
        let name = file.names.get(word);
        file.ir.mentioned.insert(name);
    }
    file.name_params();
}

#[cfg(test)]
mod tests {
    use super::words;

    #[test]
    fn words_leave_comments_out() {
        let text = "a.b1 /* no */ 'c d' 2x // not\n_e<F/>";
        let comments = [(5, 13), (23, 29)];
        let found: Vec<&str> = words(text, &comments).collect();
        assert_eq!(found, ["a", "b1", "c", "d", "_e", "F"]);
    }
}
