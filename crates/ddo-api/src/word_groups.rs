use anyhow::ensure;
use ddo_model::enums::SearchedKind;
use ddo_model::search_words::{SearchableText, TypedSearch, WordStrength};
use std::collections::HashMap;
use std::ops::Range;

#[derive(Default)]
pub(crate) struct SearchTexts {
    buffer: String,
    offsets: HashMap<(SearchedKind, i64), Range<usize>>,
}

impl SearchTexts {
    pub(crate) fn retain(&mut self, kind: SearchedKind, id: i64, stored: &str) {
        let start = self.buffer.len();
        self.buffer.push_str(stored);
        self.offsets.insert((kind, id), start..self.buffer.len());
    }

    pub(crate) fn card(&self, kind: SearchedKind, id: i64) -> Option<SearchableText<'_>> {
        SearchableText::from_stored(self.stored(kind, id)?)
    }

    pub(crate) fn stored(&self, kind: SearchedKind, id: i64) -> Option<&str> {
        Some(&self.buffer[self.offsets.get(&(kind, id))?.clone()])
    }
}

#[derive(Clone, Copy, Default)]
pub(crate) struct HeldWords {
    pub(crate) given: u32,
    pub(crate) card: u32,
}

pub(crate) fn fewest_lines(masks: &[u32], needed: u32, solutions: &mut HashMap<u32, Vec<usize>>) -> Vec<usize> {
    if needed == 0 {
        return Vec::new();
    }
    if let Some(solution) = solutions.get(&needed) {
        return solution.clone();
    }
    if let Some(index) = masks.iter().position(|mask| mask & needed == needed) {
        return vec![index];
    }
    let first = 1 << needed.trailing_zeros();
    let best = masks
        .iter()
        .enumerate()
        .filter(|(_, mask)| *mask & first != 0)
        .map(|(index, mask)| {
            let mut selected = fewest_lines(masks, needed & !mask, solutions);
            selected.push(index);
            selected.sort_unstable();
            selected
        })
        .min_by(|a, b| a.len().cmp(&b.len()).then_with(|| a.cmp(b)))
        .unwrap();
    solutions.insert(needed, best.clone());
    best
}

pub(crate) fn words_in(words: &[String], mask: u32) -> impl Iterator<Item = &str> {
    words.iter().enumerate().filter(move |(index, _)| mask & (1 << index) != 0).map(|(_, word)| word.as_str())
}

pub(crate) fn matching_names<'a>(
    text: &str,
    names: &[String],
    words: impl Iterator<Item = &'a str>,
) -> anyhow::Result<Vec<String>> {
    if names.is_empty() {
        return Ok(Vec::new());
    }
    let shown = SearchableText::of_name(text);
    let missing = words.filter(|word| shown.ranked_word(word).is_none()).collect::<Vec<_>>();
    if missing.is_empty() {
        return Ok(Vec::new());
    }
    let needed = (1u32 << missing.len()) - 1;
    let mut candidates = Vec::new();
    let mut covered = 0;
    for name in names {
        let searchable = SearchableText::of_name(name);
        let mut mask = 0;
        for (index, word) in missing.iter().enumerate() {
            if searchable.ranked_word(word).is_some() {
                mask |= 1 << index;
            }
        }
        if mask == needed {
            return Ok(vec![name.clone()]);
        }
        if mask != 0 {
            candidates.push((mask, name));
            covered |= mask;
        }
    }
    ensure!(covered == needed, "names do not explain {missing:?} on {text}");
    candidates.sort_by_key(|(mask, _)| (std::cmp::Reverse(mask.count_ones()), mask.trailing_zeros()));
    let masks = candidates.iter().map(|(mask, _)| *mask).collect::<Vec<_>>();
    Ok(fewest_lines(&masks, needed, &mut HashMap::new()).into_iter().map(|index| candidates[index].1.clone()).collect())
}

#[derive(Clone, Copy)]
pub(crate) struct WordGroup {
    pub(crate) selected: u32,
    pub(crate) first: usize,
    pub(crate) count: usize,
}

impl HeldWords {
    fn strength(&self, words: &[String], card: SearchableText<'_>) -> (usize, usize, u32) {
        let mut starts = 0;
        let mut names = 0;
        for word in words_in(words, self.given) {
            let strength = card.choice_word_strength(word).expect("word in name or bonus");
            starts += usize::from(strength != WordStrength::Inside);
            names += usize::from(strength == WordStrength::Name);
        }
        (starts, names, self.given.reverse_bits())
    }
}

impl WordGroup {
    pub(crate) fn select<'a, F: Fn() -> SearchableText<'a>, O: Ord>(
        words: &[String],
        needed: u32,
        gives_first: bool,
        candidates: impl Iterator<Item = (HeldWords, F, O)> + Clone,
    ) -> Option<Self> {
        let eligible = candidates.clone().filter(|(held, ..)| held.given != 0 && held.given & needed == needed);
        let size = eligible.clone().map(|(held, ..)| held.given.count_ones()).max()?;
        let largest = eligible.filter(|(held, ..)| held.given.count_ones() == size);
        let mask = largest.clone().next()?.0.given;
        let selected = if largest.clone().all(|(held, ..)| held.given == mask) {
            mask
        } else {
            largest.max_by_key(|(held, card, _)| held.strength(words, card()))?.0.given
        };
        let query = TypedSearch::from_text(&words_in(words, selected).collect::<Vec<_>>().join(" "))?;
        let matching = candidates.enumerate().filter(|(_, (held, ..))| held.card & selected == selected);
        let count = matching.clone().count();
        let (first, _) = matching
            .filter(|(_, (held, ..))| !gives_first || held.given & selected == selected)
            .map(|(index, (_, card, order))| (index, (query.rank(&card()).expect("all group words on card"), order)))
            .min_by(|a, b| a.1.cmp(&b.1))?;
        Some(Self { selected, first, count })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use ddo_model::search_words::Section;

    fn group(cards: &[(&str, &str, &str)], needed: u32, gives_first: bool) -> Option<WordGroup> {
        let query = TypedSearch::from_text("ring wisdom").unwrap();
        let cards = cards
            .iter()
            .map(|&(name, gives, sought)| {
                let mut card = SearchableText::of_name(name);
                card.add_line(Section::Gives, gives);
                card.add_line(Section::Sought, sought);
                let stored = card.as_stored();
                (HeldWords { given: query.given_word_bits(&stored), card: query.word_bits(&stored) }, card)
            })
            .collect::<Vec<_>>();
        WordGroup::select(
            query.distinct_words(),
            needed,
            gives_first,
            cards.iter().map(|(held, card)| (*held, || card.clone(), ())),
        )
    }

    #[test]
    fn groups_prefer_size_then_word_starts_then_name_starts_then_typed_order() {
        let ring = ("Ring", "", "");
        let wisdom = ("Wisdom", "", "");
        for (pair, first) in [
            ([ring, ("Alluring", "Wisdom", "")], 1),
            ([("Alluring", "", ""), ("", "Wisdom", "")], 1),
            ([("", "Ring", ""), wisdom], 1),
            ([wisdom, ring], 1),
            ([ring, ring], 0),
        ] {
            assert_eq!(group(&pair, 0, false).unwrap().first, first, "{pair:?}");
        }
        assert_eq!(group(&[ring, wisdom], 2, true).unwrap().first, 1);
        assert!(group(&[ring, wisdom], 3, true).is_none());
        assert!(group(&[("", "", "ring")], 0, false).is_none());
        assert!(group(&[], 0, false).is_none());
    }

    #[test]
    fn only_slot_lists_put_gives_before_rank_but_both_count_the_whole_card() {
        let cards = [("Ring", "", "Wisdom"), ("", "Ring", "Wisdom"), ("", "Alluring Wisdom", "")];
        for (gives_first, first) in [(false, 0), (true, 2)] {
            let group = group(&cards, 0, gives_first).unwrap();
            assert_eq!((group.first, group.count, group.selected), (first, 3, 3));
        }
    }
}
