const APOSTROPHES: [char; 2] = ['\'', '’'];

fn normalized_text(text: &str) -> String {
    let mut normalized = String::with_capacity(text.len());
    let mut separates_next_letter = false;
    let mut characters = text.chars().filter(|character| !APOSTROPHES.contains(character)).peekable();
    while let Some(character) = characters.next() {
        let signs_a_number = character == '+' && characters.peek().is_some_and(char::is_ascii_digit);
        if !character.is_alphanumeric() {
            separates_next_letter = true;
        }
        if character.is_alphanumeric() || signs_a_number {
            if separates_next_letter && !normalized.is_empty() {
                normalized.push(' ');
            }
            separates_next_letter = false;
            normalized
                .extend(character.to_lowercase().filter(|lowercase| signs_a_number || lowercase.is_alphanumeric()));
        }
    }
    normalized
}

fn distinct_words(normalized: &str) -> Vec<&str> {
    let mut seen = std::collections::HashSet::new();
    normalized.split_whitespace().filter(|word| seen.insert(*word)).collect()
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchLines(String);

impl SearchLines {
    pub fn of_name(name: &str) -> Self {
        Self(normalized_text(name))
    }

    pub fn add_line(&mut self, text: &str) {
        let line = distinct_words(&normalized_text(text)).join(" ");
        if !line.is_empty() {
            self.0.push('\n');
            self.0.push_str(&line);
        }
    }

    pub fn add_lines_of(&mut self, other: &Self) {
        self.0.push('\n');
        self.0.push_str(&other.0);
    }

    pub fn from_stored(stored: String) -> Self {
        Self(stored)
    }

    pub fn as_stored(&self) -> &str {
        &self.0
    }

    fn name(&self) -> &str {
        self.0.split('\n').next().unwrap_or_default()
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Gives,
    Sought,
    Details,
    Figures,
    Members,
}

impl Section {
    const ALL: [Self; 5] = [Self::Gives, Self::Sought, Self::Details, Self::Figures, Self::Members];

    fn strength(self) -> WordStrength {
        match self {
            Self::Gives | Self::Sought => WordStrength::Sought,
            Self::Details => WordStrength::Details,
            Self::Figures => WordStrength::Figure,
            Self::Members => WordStrength::Member,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SearchableText<'a> {
    name: std::borrow::Cow<'a, str>,
    sections: [std::borrow::Cow<'a, str>; Section::ALL.len()],
}

impl<'a> SearchableText<'a> {
    pub fn of_name(name: &str) -> Self {
        Self { name: normalized_text(name).into(), sections: Default::default() }
    }

    pub fn add_line(&mut self, section: Section, text: &str) {
        let line = distinct_words(&normalized_text(text)).join(" ");
        if !line.is_empty() {
            let lines = self.sections[section as usize].to_mut();
            if !lines.is_empty() {
                lines.push('\n');
            }
            lines.push_str(&line);
        }
    }

    pub fn as_stored(&self) -> String {
        let mut stored = self.name.to_string();
        for section in &self.sections {
            stored.push('\t');
            stored.push_str(section);
        }
        stored
    }

    pub fn from_stored(stored: &'a str) -> Option<Self> {
        let mut fields = stored.split('\t');
        let mut card = Self { name: fields.next()?.into(), sections: Default::default() };
        for section in &mut card.sections {
            *section = fields.next()?.into();
        }
        fields.next().is_none().then_some(card)
    }

    fn strength(&self, word: &str) -> Option<WordStrength> {
        if self.name.contains(word) {
            return Some(WordStrength::Name);
        }
        let mut inside = None;
        for section in Section::ALL {
            let lines = &self.sections[section as usize];
            for (position, _) in lines.match_indices(word) {
                if is_word_start(lines, position) {
                    return Some(section.strength());
                }
                inside = Some(WordStrength::Inside);
            }
        }
        inside
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum WordStrength {
    Name,
    Sought,
    Details,
    Figure,
    Member,
    Inside,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum MatchRank {
    ExactName,
    NameStart,
    Own { weakest: WordStrength, across_lines: bool },
    Set,
    Choice,
    Augment,
}

impl TypedSearch {
    pub fn word_bits(&self, stored: &str) -> u32 {
        self.words.iter().enumerate().fold(0, |bits, (index, word)| bits | (u32::from(stored.contains(word)) << index))
    }

    pub fn given_word_bits(&self, stored: &str) -> u32 {
        let end = stored.match_indices('\t').nth(Section::Gives as usize + 1).map_or(stored.len(), |(index, _)| index);
        self.word_bits(&stored[..end])
    }

    pub fn card_rank(&self, card: &SearchableText<'_>) -> Option<MatchRank> {
        if card.name == self.text {
            return Some(MatchRank::ExactName);
        }
        if card.name.starts_with(&self.text) {
            return Some(MatchRank::NameStart);
        }
        let mut weakest = WordStrength::Name;
        for word in &self.words {
            weakest = weakest.max(card.strength(word)?);
        }
        let across_lines = weakest != WordStrength::Name
            && self.words.len() > 1
            && !card
                .sections
                .iter()
                .flat_map(|lines| lines.lines())
                .any(|line| self.words.iter().all(|word| line.contains(word)));
        Some(MatchRank::Own { weakest, across_lines })
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum SearchRank {
    ExactName,
    NameStart,
    WordsInName,
    WordStarts,
    WordsOnOneLine,
    WordsAcrossLines,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedSearch {
    text: String,
    words: Vec<String>,
}

impl TypedSearch {
    pub fn from_text(typed: &str) -> Option<Self> {
        let text = normalized_text(typed);
        let words = distinct_words(&text).into_iter().map(str::to_string).collect::<Vec<_>>();
        (!words.is_empty()).then_some(Self { text, words })
    }

    pub fn distinct_words(&self) -> &[String] {
        &self.words
    }

    pub fn rank(&self, lines: &SearchLines) -> Option<SearchRank> {
        let name = lines.name();
        let has_every_word = |text: &str| self.words.iter().all(|word| text.contains(word.as_str()));
        if !has_every_word(&lines.0) {
            None
        } else if name == self.text {
            Some(SearchRank::ExactName)
        } else if name.starts_with(&self.text) {
            Some(SearchRank::NameStart)
        } else if has_every_word(name) {
            Some(SearchRank::WordsInName)
        } else if self.words.iter().all(|word| starts_a_word(word, &lines.0)) {
            Some(SearchRank::WordStarts)
        } else if lines.0.split('\n').any(has_every_word) {
            Some(SearchRank::WordsOnOneLine)
        } else {
            Some(SearchRank::WordsAcrossLines)
        }
    }
}

fn starts_a_word(typed_word: &str, normalized: &str) -> bool {
    normalized.match_indices(typed_word).any(|(position, _)| is_word_start(normalized, position))
}

fn is_word_start(normalized: &str, position: usize) -> bool {
    position == 0 || matches!(normalized.as_bytes()[position - 1], b' ' | b'\n' | b'+')
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rank(typed: &str, name: &str, other_lines: &[&str]) -> Option<SearchRank> {
        let mut lines = SearchLines::of_name(name);
        for line in other_lines {
            lines.add_line(line);
        }
        TypedSearch::from_text(typed).expect("typed text has a word").rank(&lines)
    }

    #[test]
    fn punctuation_separates_words() {
        for mark in "-–—:;,.!?%&()[]{}/\\|\"“”*_=<>#@~`^$\t\n\u{a0}".chars() {
            assert_eq!(normalized_text(&format!("two{mark}handed")), "two handed", "{mark:?}");
            assert_eq!(normalized_text(&format!("{mark}ring {mark} of{mark}")), "ring of", "{mark:?}");
            assert_eq!(TypedSearch::from_text(&mark.to_string()), None, "{mark:?}");
        }
    }

    #[test]
    fn a_plus_belongs_to_the_number_after_it() {
        for (text, expected) in [
            ("Constitution +15", "constitution +15"),
            ("Constitution+15%", "constitution +15"),
            ("+5 Holy", "+5 holy"),
            ("Fire + Ice", "fire ice"),
            ("Fire+Ice", "fire ice"),
            ("Vitality+", "vitality"),
            ("++3", "+3"),
            ("-15", "15"),
        ] {
            assert_eq!(normalized_text(text), expected, "{text}");
        }
        assert_eq!(TypedSearch::from_text("+"), None);
    }

    #[test]
    fn apostrophes_join_the_letters_around_them() {
        for text in ["Titan's Grip", "Titan’s Grip", "titans grip", "'Titans' GRIP"] {
            assert_eq!(normalized_text(text), "titans grip", "{text}");
        }
        assert_eq!(TypedSearch::from_text("'’"), None);
    }

    #[test]
    fn case_is_ignored_beyond_ascii() {
        assert_eq!(normalized_text("ÉLAN Vital"), "élan vital");
        assert_eq!(rank("ÉLAN", "Élan Vital", &[]), Some(SearchRank::NameStart));
        assert_eq!(rank("Кольцо", "Ring", &[]), None);
        assert_eq!(TypedSearch::from_text("Кольцо").unwrap().distinct_words().len(), 1);
    }

    #[test]
    fn a_repeated_word_counts_once() {
        let typed = TypedSearch::from_text("Fire fire FIRE spell").unwrap();
        assert_eq!(typed.distinct_words(), ["fire", "spell"]);
        assert_eq!(rank("boom boom", "Boom Boom", &[]), Some(SearchRank::ExactName));
        assert_eq!(rank("boom boom", "Boom", &[]), Some(SearchRank::WordsInName));
    }

    #[test]
    fn a_text_without_words_is_no_search() {
        for text in ["", "   ", "-", ":", "%", " - : % "] {
            assert_eq!(TypedSearch::from_text(text), None, "{text:?}");
        }
    }

    #[test]
    fn splitting_a_normalized_text_again_changes_nothing() {
        for text in ["+5 Titan's Two-Handed Grip: 10% (Cold)", "İstanbul ẞ Ǆ", "a+1+2 +b", "2+'3"] {
            let normalized = normalized_text(text);
            assert_eq!(normalized_text(&normalized), normalized, "{text}");
            let typed = TypedSearch::from_text(text).unwrap();
            for word in typed.distinct_words() {
                assert!(normalized.contains(word.as_str()), "{word:?} of {text:?}");
            }
            assert_eq!(typed.rank(&SearchLines::of_name(text)), Some(SearchRank::ExactName), "{text}");
        }
    }

    #[test]
    fn lines_after_the_name_hold_each_word_once() {
        let mut lines = SearchLines::of_name("Boom Boom");
        lines.add_line("Insightful Wisdom +7 Wisdom Insight");
        lines.add_line(" - ");
        lines.add_line("Ring");
        assert_eq!(lines.as_stored(), "boom boom\ninsightful wisdom +7 insight\nring");
        assert_eq!(SearchLines::from_stored(lines.as_stored().to_string()), lines);
    }

    #[test]
    fn the_lines_of_another_text_follow_the_name() {
        let mut lines = SearchLines::of_name("Mighty Group");
        lines.add_lines_of(&SearchLines::of_name("Jump"));
        assert_eq!(lines.as_stored(), "mighty group\njump");
        assert_eq!(TypedSearch::from_text("jump").unwrap().rank(&lines), Some(SearchRank::WordStarts));
    }

    #[test]
    fn names_rank_by_how_closely_they_match() {
        assert_eq!(rank("cold ring", "Cold Ring", &["cold ring"]), Some(SearchRank::ExactName));
        assert_eq!(rank("cold ri", "Cold Ring", &[]), Some(SearchRank::NameStart));
        assert_eq!(rank("ring cold", "Cold Ring", &[]), Some(SearchRank::WordsInName));
        assert_eq!(rank("ing ol", "Cold Ring", &[]), Some(SearchRank::WordsInName));
    }

    #[test]
    fn matches_outside_the_name_rank_by_word_starts_then_shared_line() {
        let lines = ["Ring", "Fire Spell Power +15"];
        assert_eq!(rank("spell ring", "Band", &lines), Some(SearchRank::WordStarts));
        assert_eq!(rank("band pow", "Band", &lines), Some(SearchRank::WordStarts));
        assert_eq!(rank("ower fire", "Band", &lines), Some(SearchRank::WordsOnOneLine));
        assert_eq!(rank("ower ring", "Band", &lines), Some(SearchRank::WordsAcrossLines));
        assert_eq!(rank("power cold", "Band", &lines), None);
    }

    #[test]
    fn a_number_starts_its_signed_form() {
        assert_eq!(rank("15", "Band", &["Constitution +15"]), Some(SearchRank::WordStarts));
        assert_eq!(rank("+15", "Band", &["Constitution +15"]), Some(SearchRank::WordStarts));
        assert_eq!(rank("5", "Band", &["Constitution +15"]), Some(SearchRank::WordsOnOneLine));
        assert_eq!(rank("+15", "Band", &["15 charges"]), None);
    }

    #[test]
    fn ranks_order_from_best_to_worst() {
        let ranks = [
            SearchRank::ExactName,
            SearchRank::NameStart,
            SearchRank::WordsInName,
            SearchRank::WordStarts,
            SearchRank::WordsOnOneLine,
            SearchRank::WordsAcrossLines,
        ];
        assert!(ranks.is_sorted());
    }
}

#[cfg(test)]
mod card_tests {
    use super::*;
    use Section::*;

    fn card_rank(name: &str, lines: &[(Section, &str)]) -> Option<MatchRank> {
        let mut card = SearchableText::of_name(name);
        for &(section, line) in lines {
            card.add_line(section, line);
        }
        let stored = card.as_stored();
        assert_eq!(SearchableText::from_stored(&stored).unwrap(), card);
        TypedSearch::from_text("ice ring").unwrap().card_rank(&card)
    }

    #[test]
    fn card_matches_order_by_the_weakest_word_then_a_shared_line() {
        let ranks = [
            card_rank("Ice Ring", &[]),
            card_rank("Ice Ring of Cold", &[]),
            card_rank("Spring Ice", &[]),
            card_rank("", &[(Gives, "Ice Ring")]),
            card_rank("ice", &[(Sought, "ring")]),
            card_rank("", &[(Sought, "ice spring"), (Details, "ice ring")]),
            card_rank("", &[(Details, "ice"), (Figures, "ring")]),
            card_rank("", &[(Members, "ring ice")]),
            card_rank("", &[(Sought, "spice spring")]),
            Some(MatchRank::Set),
            Some(MatchRank::Choice),
            Some(MatchRank::Augment),
        ]
        .map(Option::unwrap);
        assert!(ranks.windows(2).all(|pair| pair[0] < pair[1]), "{ranks:?}");
        assert_eq!(card_rank("", &[(Sought, "ice ring")]), Some(ranks[3]));
        assert_eq!(card_rank("ice", &[(Members, "ice")]), None);
    }

    #[test]
    fn empty_sections_survive_storage_and_only_name_and_gifts_travel_to_an_item() {
        assert_eq!(card_rank("", &[]), None);
        let mut card = SearchableText::of_name("Ice");
        card.add_line(Gives, "+29 Ring");
        card.add_line(Details, "price");
        let stored = card.as_stored();
        let typed = TypedSearch::from_text("ice 29 price").unwrap();
        assert_eq!(typed.word_bits(&stored), 7);
        assert_eq!(typed.given_word_bits(&stored), 3);
        assert!(SearchableText::from_stored("broken").is_none());
        assert!(SearchableText::from_stored(&format!("{stored}\tmore")).is_none());
    }
}
