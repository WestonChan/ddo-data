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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Section {
    Gives,
    Sought,
    Details,
    Figures,
    Members,
}

impl Section {
    pub const ALL: [Self; 5] = [Self::Gives, Self::Sought, Self::Details, Self::Figures, Self::Members];

    pub fn ranked_word<'a>(self, normalized: &'a str, word: &str) -> Option<RankedWord<'a>> {
        if word.is_empty() {
            return None;
        }
        if let [byte] = word.as_bytes() {
            return self.strongest_hit(normalized, normalized.match_indices(char::from(*byte)));
        }
        self.strongest_hit(normalized, normalized.match_indices(word))
    }

    fn strongest_hit<'a>(
        self,
        normalized: &'a str,
        hits: impl Iterator<Item = (usize, &'a str)>,
    ) -> Option<RankedWord<'a>> {
        let mut inside = None;
        for (position, _) in hits {
            let before_hit = Some((self, &normalized[..position]));
            if is_word_start(normalized, position) {
                return Some(RankedWord { strength: self.strength(), before_hit });
            }
            inside.get_or_insert(RankedWord { strength: WordStrength::Inside, before_hit });
        }
        inside
    }

    fn strength(self) -> WordStrength {
        match self {
            Self::Gives | Self::Sought => WordStrength::Sought,
            Self::Details => WordStrength::Details,
            Self::Figures => WordStrength::Figure,
            Self::Members => WordStrength::Member,
        }
    }
}

fn normalized_line(text: &str) -> String {
    distinct_words(&normalized_text(text)).join(" ")
}

#[derive(Default)]
pub struct SearchLineCache {
    lines: std::collections::HashMap<String, String>,
}

impl SearchLineCache {
    pub fn add_to(&mut self, card: &mut SearchableText<'_>, section: Section, text: &str) -> bool {
        let line = self.lines.entry(text.to_owned()).or_insert_with(|| normalized_line(text));
        card.append_line(section, line);
        !line.is_empty()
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
        self.append_line(section, &normalized_line(text));
    }

    fn append_line(&mut self, section: Section, line: &str) {
        if !line.is_empty() {
            let lines = self.sections[section as usize].to_mut();
            if !lines.is_empty() {
                lines.push('\n');
            }
            lines.push_str(line);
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

    pub fn lines(&self, section: Section) -> std::str::Lines<'_> {
        self.sections[section as usize].lines()
    }

    pub fn choice_word_strength(&self, word: &str) -> Option<WordStrength> {
        let name = Section::Gives.ranked_word(&self.name, word).map(|hit| hit.strength);
        if name == Some(WordStrength::Sought) {
            return Some(WordStrength::Name);
        }
        Section::Gives.ranked_word(&self.sections[Section::Gives as usize], word).map(|hit| hit.strength).or(name)
    }

    pub fn ranked_word(&self, word: &str) -> Option<RankedWord<'_>> {
        if word.is_empty() {
            return None;
        }
        if self.name.contains(word) {
            return Some(RankedWord { strength: WordStrength::Name, before_hit: None });
        }
        let mut inside = None;
        for section in Section::ALL {
            if let Some(hit) = section.ranked_word(&self.sections[section as usize], word) {
                if hit.strength != WordStrength::Inside {
                    return Some(hit);
                }
                inside.get_or_insert(hit);
            }
        }
        inside
    }
}

pub struct RankedWord<'a> {
    pub strength: WordStrength,
    before_hit: Option<(Section, &'a str)>,
}

impl RankedWord<'_> {
    pub fn line(&self) -> Option<(Section, usize)> {
        self.before_hit.map(|(section, prefix)| (section, prefix.bytes().filter(|&byte| byte == b'\n').count()))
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

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TypedSearch {
    text: String,
    words: Vec<String>,
    byte_bits: Option<Box<[u32; 256]>>,
}

impl TypedSearch {
    pub fn from_text(typed: &str) -> Option<Self> {
        let text = normalized_text(typed);
        let words = distinct_words(&text).into_iter().map(str::to_string).collect::<Vec<_>>();
        let byte_bits = (words.len() > 1
            && words.len() <= u32::BITS as usize
            && words.iter().all(|word| word.len() == 1))
        .then(|| {
            let mut bits = Box::new([0; 256]);
            for (index, word) in words.iter().enumerate() {
                bits[word.as_bytes()[0] as usize] = 1 << index;
            }
            bits
        });
        (!words.is_empty()).then_some(Self { text, words, byte_bits })
    }

    pub fn distinct_words(&self) -> &[String] {
        &self.words
    }

    pub fn word_bits(&self, stored: &str) -> u32 {
        if let Some(bits) = &self.byte_bits {
            return stored.as_bytes().iter().fold(0, |mask, &byte| mask | bits[byte as usize]);
        }
        self.words.iter().enumerate().fold(0, |bits, (index, word)| bits | (u32::from(stored.contains(word)) << index))
    }

    pub fn given_word_bits(&self, stored: &str) -> u32 {
        let end = stored.match_indices('\t').nth(Section::Gives as usize + 1).map_or(stored.len(), |(index, _)| index);
        self.word_bits(&stored[..end])
    }

    pub fn rank(&self, card: &SearchableText<'_>) -> Option<MatchRank> {
        if card.name == self.text {
            return Some(MatchRank::ExactName);
        }
        if card.name.starts_with(&self.text) {
            return Some(MatchRank::NameStart);
        }
        let mut weakest = WordStrength::Name;
        for word in &self.words {
            weakest = weakest.max(card.ranked_word(word)?.strength);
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

fn is_word_start(normalized: &str, position: usize) -> bool {
    position == 0 || matches!(normalized.as_bytes()[position - 1], b' ' | b'\n' | b'+')
}

#[derive(serde::Serialize)]
pub struct WordCase {
    pub text: &'static str,
    pub normalized: &'static str,
    pub words: &'static [&'static str],
    pub query: &'static str,
    pub ranges: &'static [[usize; 2]],
}

pub const WORD_CASES: &[WordCase] = &[
    WordCase { text: "! — + '’", normalized: "", words: &[], query: "...", ranges: &[] },
    WordCase {
        text: " Ring RING ring ",
        normalized: "ring ring ring",
        words: &["ring"],
        query: "ring",
        ranges: &[[1, 5], [6, 10], [11, 15]],
    },
    WordCase {
        text: "Titan's—Titan’s",
        normalized: "titans titans",
        words: &["titans"],
        query: "an's",
        ranges: &[[3, 7], [11, 15]],
    },
    WordCase {
        text: "Fire+Ice, Cold!",
        normalized: "fire ice cold",
        words: &["fire", "ice", "cold"],
        query: "fire cold",
        ranges: &[[0, 4], [10, 14]],
    },
    WordCase {
        text: "Wisdom+15% -3",
        normalized: "wisdom +15 3",
        words: &["wisdom", "+15", "3"],
        query: "+15 3",
        ranges: &[[6, 9], [12, 13]],
    },
    WordCase {
        text: "+’7 +٣ Ⅷ",
        normalized: "+7 ٣ ⅷ",
        words: &["+7", "٣", "ⅷ"],
        query: "+7 ٣",
        ranges: &[[0, 3], [5, 6]],
    },
    WordCase { text: "İΣ Σς", normalized: "iσ σς", words: &["iσ", "σς"], query: "iσ", ranges: &[[0, 2]] },
    WordCase {
        text: "🛡𐐀é 𐐨É", normalized: "𐐨é 𐐨é", words: &["𐐨é"], query: "𐐨é", ranges: &[[2, 5], [6, 9]]
    },
    WordCase {
        text: "Banana, ananas",
        normalized: "banana ananas",
        words: &["banana", "ananas"],
        query: "ana",
        ranges: &[[1, 6], [8, 13]],
    },
    WordCase { text: "A+B++3", normalized: "a b +3", words: &["a", "b", "+3"], query: "3", ranges: &[[5, 6]] },
];

#[cfg(test)]
mod tests {
    use super::*;
    use Section::*;

    fn rank(typed: &str, name: &str, other_lines: &[&str]) -> Option<MatchRank> {
        let mut lines = SearchableText::of_name(name);
        for line in other_lines {
            lines.add_line(Section::Gives, line);
        }
        TypedSearch::from_text(typed).expect("typed text has a word").rank(&lines)
    }

    #[test]
    fn published_word_cases_follow_the_search_reader() {
        for case in WORD_CASES {
            let normalized = normalized_text(case.text);
            assert_eq!(normalized, case.normalized, "{}", case.text);
            assert_eq!(distinct_words(&normalized), case.words, "{}", case.text);
        }
    }

    #[test]
    fn ranked_words_keep_the_first_line_at_the_winning_strength() {
        let mut card = SearchableText::of_name("Winterring");
        card.add_line(Sought, "ring wisdom");
        card.add_line(Gives, "...");
        card.add_line(Gives, "unwise unwise");
        card.add_line(Gives, "wisdom +6");
        card.add_line(Gives, "wisdom +8");
        card.add_line(Details, "wise");
        let stored = card.as_stored();
        let card = SearchableText::from_stored(&stored).unwrap();
        for (word, strength, line) in [
            ("ring", WordStrength::Name, None),
            ("wis", WordStrength::Sought, Some((Gives, 1))),
            ("wise", WordStrength::Details, Some((Details, 0))),
            ("ise", WordStrength::Inside, Some((Gives, 0))),
            ("6", WordStrength::Sought, Some((Gives, 1))),
        ] {
            let hit = card.ranked_word(word).unwrap();
            assert_eq!((hit.strength, hit.line()), (strength, line));
            assert_eq!(
                TypedSearch::from_text(word).unwrap().rank(&card),
                Some(MatchRank::Own { weakest: strength, across_lines: false })
            );
        }
        assert!(card.ranked_word("absent").is_none());
        assert!(card.ranked_word("").is_none());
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
        assert_eq!(rank("ÉLAN", "Élan Vital", &[]), Some(MatchRank::NameStart));
        assert_eq!(rank("Кольцо", "Ring", &[]), None);
        assert_eq!(TypedSearch::from_text("Кольцо").unwrap().distinct_words().len(), 1);
    }

    #[test]
    fn a_repeated_word_counts_once() {
        let typed = TypedSearch::from_text("Fire fire FIRE spell").unwrap();
        assert_eq!(typed.distinct_words(), ["fire", "spell"]);
        assert_eq!(rank("boom boom", "Boom Boom", &[]), Some(MatchRank::ExactName));
        assert_eq!(
            rank("boom boom", "Boom", &[]),
            Some(MatchRank::Own { weakest: WordStrength::Name, across_lines: false })
        );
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
            assert_eq!(typed.rank(&SearchableText::of_name(text)), Some(MatchRank::ExactName), "{text}");
        }
    }

    #[test]
    fn a_line_shared_by_cards_and_sections_is_normalized_once() {
        let mut cache = SearchLineCache::default();
        let mut first = SearchableText::of_name("First");
        let mut second = SearchableText::of_name("Second");
        let line = "Insightful Wisdom +7 Wisdom";
        cache.add_to(&mut first, Section::Gives, line);
        cache.add_to(&mut second, Section::Details, line);
        cache.add_to(&mut second, Section::Details, line);
        assert_eq!(cache.lines.len(), 1);
        assert_eq!(first.as_stored(), "first\tinsightful wisdom +7\t\t\t\t");
        assert_eq!(second.as_stored(), "second\t\t\tinsightful wisdom +7\ninsightful wisdom +7\t\t");
    }

    #[test]
    fn lines_after_the_name_hold_each_word_once() {
        let mut lines = SearchableText::of_name("Boom Boom");
        lines.add_line(Section::Gives, "Insightful Wisdom +7 Wisdom Insight");
        lines.add_line(Section::Gives, " - ");
        lines.add_line(Section::Gives, "Ring");
        assert_eq!(lines.as_stored(), "boom boom\tinsightful wisdom +7 insight\nring\t\t\t\t");
        let stored = lines.as_stored();
        assert_eq!(SearchableText::from_stored(&stored).unwrap(), lines);
    }

    #[test]
    fn names_rank_by_how_closely_they_match() {
        assert_eq!(rank("cold ring", "Cold Ring", &["cold ring"]), Some(MatchRank::ExactName));
        assert_eq!(rank("cold ri", "Cold Ring", &[]), Some(MatchRank::NameStart));
        assert_eq!(
            rank("ring cold", "Cold Ring", &[]),
            Some(MatchRank::Own { weakest: WordStrength::Name, across_lines: false })
        );
        assert_eq!(
            rank("ing ol", "Cold Ring", &[]),
            Some(MatchRank::Own { weakest: WordStrength::Name, across_lines: false })
        );
    }

    #[test]
    fn matches_outside_the_name_rank_by_word_starts_then_shared_line() {
        let lines = ["Ring", "Fire Spell Power +15"];
        assert_eq!(
            rank("spell ring", "Band", &lines),
            Some(MatchRank::Own { weakest: WordStrength::Sought, across_lines: true })
        );
        assert_eq!(
            rank("band pow", "Band", &lines),
            Some(MatchRank::Own { weakest: WordStrength::Sought, across_lines: true })
        );
        assert_eq!(
            rank("ower fire", "Band", &lines),
            Some(MatchRank::Own { weakest: WordStrength::Inside, across_lines: false })
        );
        assert_eq!(
            rank("ower ring", "Band", &lines),
            Some(MatchRank::Own { weakest: WordStrength::Inside, across_lines: true })
        );
        assert_eq!(rank("power cold", "Band", &lines), None);
    }

    #[test]
    fn a_number_starts_its_signed_form() {
        assert_eq!(
            rank("15", "Band", &["Constitution +15"]),
            Some(MatchRank::Own { weakest: WordStrength::Sought, across_lines: false })
        );
        assert_eq!(
            rank("+15", "Band", &["Constitution +15"]),
            Some(MatchRank::Own { weakest: WordStrength::Sought, across_lines: false })
        );
        assert_eq!(
            rank("5", "Band", &["Constitution +15"]),
            Some(MatchRank::Own { weakest: WordStrength::Inside, across_lines: false })
        );
        assert_eq!(rank("+15", "Band", &["15 charges"]), None);
    }

    fn card_rank(name: &str, lines: &[(Section, &str)]) -> Option<MatchRank> {
        let mut card = SearchableText::of_name(name);
        for &(section, line) in lines {
            card.add_line(section, line);
        }
        let stored = card.as_stored();
        assert_eq!(SearchableText::from_stored(&stored).unwrap(), card);
        TypedSearch::from_text("ice ring").unwrap().rank(&card)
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
    fn word_masks_agree_with_individual_matches_including_single_letters() {
        let mut card = SearchableText::of_name("Élan's Bay");
        card.add_line(Gives, "+19 Spring");
        let given = card.as_stored();
        card.add_line(Details, "Frost and Ice");
        let stored = card.as_stored();
        for text in [
            "a b c d e f g h i j k l m n o p q r s t",
            "é a b",
            "a b a 9",
            "b ba r +19",
            "b",
            "0 1 2 3 4 5 6 7 8 9 a b c d e f g h i j k l m n o p q r s t u v",
        ] {
            let search = TypedSearch::from_text(text).unwrap();
            let expected = |s: &str| {
                search
                    .distinct_words()
                    .iter()
                    .enumerate()
                    .filter(|(_, word)| s.contains(*word))
                    .map(|(index, _)| 1u32 << index)
                    .sum::<u32>()
            };
            assert_eq!(search.word_bits(&stored), expected(&stored), "{text}");
            assert_eq!(search.given_word_bits(&stored), expected(&given), "{text}");
        }
        assert_eq!(
            TypedSearch::from_text("0 1 2 3 4 5 6 7 8 9 a b c d e f g h i j k l m n o p q r s t u v w")
                .unwrap()
                .distinct_words()
                .len(),
            33
        );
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
