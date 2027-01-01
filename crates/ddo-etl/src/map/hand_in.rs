use super::drop_location::{is_whole_words, segment_ranges, SEGMENT_SEPARATORS};
use std::ops::Range;

pub(crate) const KNOWN_PLACES: &[&str] = &["The Marketplace", "The Subterrane"];
const CHESTS: &[&str] = &["any chest", "any end chest", "end chest", "optional chest"];
const PRICE_PREFIXES: &[&str] = &["turn in"];
const VENDOR_PREFIXES: &[&str] = &["trade with", "sold by"];
const OTHER_HAND_IN_PHRASES: &[&str] = &[
    "turned in",
    "turn-in",
    "sells for",
    "sell for",
    "exchanged",
    "upgrade of",
    "upgraded from",
    "upgraded form of",
    "trader",
];

fn first_phrase(text: &str, phrases: impl Iterator<Item = &'static str>) -> Option<Range<usize>> {
    let lowercase = text.to_ascii_lowercase();
    phrases
        .filter_map(|phrase| {
            let mut words = phrase.split_whitespace();
            let first = words.next()?;
            lowercase.match_indices(first).find_map(|(start, _)| {
                let after = words.clone().try_fold(&lowercase[start + first.len()..], |rest, word| {
                    rest.strip_prefix([' ', '\t'])?.trim_start_matches([' ', '\t']).strip_prefix(word)
                })?;
                let span = start..lowercase.len() - after.len();
                is_whole_words(text, span.clone()).then_some(span)
            })
        })
        .min_by_key(|span| span.start)
}

pub fn hand_in_start(text: &str) -> Option<usize> {
    first_phrase(text, PRICE_PREFIXES.iter().chain(VENDOR_PREFIXES).chain(OTHER_HAND_IN_PHRASES).copied())
        .map(|span| span.start)
}

pub fn names_hand_in(text: &str) -> bool {
    hand_in_start(text).is_some()
}

pub(crate) fn single_hand_in(text: &str, offers: usize) -> Result<Option<&str>, String> {
    let mut segments =
        segment_ranges(text).into_iter().map(|range| text[range].trim()).filter(|segment| names_hand_in(segment));
    let first = segments.next();
    let count = usize::from(first.is_some()) + segments.count();
    if count > 1 || offers > 1 {
        return Err(format!("several traders are not supported (hand-ins: {count}, offers: {offers})"));
    }
    Ok(first)
}

fn before_suffix<'a>(text: &'a str, suffix: &str) -> Option<&'a str> {
    let (before, end) = text.split_at_checked(text.len().checked_sub(suffix.len())?)?;
    end.eq_ignore_ascii_case(suffix).then_some(before.trim_end())
}

fn without_chest(text: &str) -> Option<&str> {
    let (place, label) = text.rsplit_once(',')?;
    CHESTS.iter().any(|chest| label.trim().eq_ignore_ascii_case(chest)).then_some(place.trim_end())
}

pub fn place_name(segment: &str) -> &str {
    let place = before_suffix(segment, " (rare)").unwrap_or(segment);
    without_chest(place).unwrap_or(place)
}

#[derive(Debug)]
pub struct HandIn<'a> {
    pub head: &'a str,
    pub things: Result<Vec<Thing<'a>>, String>,
    pub giver: Option<&'a str>,
    pub is_small_chance: bool,
    pub has_chest: bool,
    pub segment: &'a str,
}

impl<'a> HandIn<'a> {
    pub fn read(segment: &'a str) -> Option<Self> {
        let prefix = first_phrase(segment, PRICE_PREFIXES.iter().chain(VENDOR_PREFIXES).copied())
            .or_else(|| first_phrase(segment, OTHER_HAND_IN_PHRASES.iter().copied()))?;
        let before = segment[..prefix.start].trim_end();
        let before = before.strip_suffix(',').unwrap_or(before).trim_end();
        let chest = before_suffix(before, " or").and_then(|head| without_chest(head.strip_suffix(',').unwrap_or(head)));
        let head = chest.unwrap_or(before);
        let head = before_suffix(head, " (centre)").unwrap_or(head);
        let act = segment[prefix.clone()].split_whitespace().collect::<Vec<_>>().join(" ").to_ascii_lowercase();
        let terms = segment[prefix.end..].trim();
        let terms = terms.strip_suffix('.').unwrap_or(terms).trim_end();
        let mut trade = Self {
            segment,
            head,
            has_chest: chest.is_some(),
            is_small_chance: false,
            giver: None,
            things: Err("no turn-in price".into()),
        };
        if VENDOR_PREFIXES.contains(&act.as_str()) {
            trade.giver = Some(terms);
        } else if PRICE_PREFIXES.contains(&act.as_str()) {
            let chance = first_phrase(terms, std::iter::once("for a small chance"));
            trade.is_small_chance = chance.is_some();
            let price = &terms[..chance.as_ref().map_or(terms.len(), |s| s.start)];
            let recipient = price
                .split_whitespace()
                .rev()
                .find(|word| word.eq_ignore_ascii_case("at") || word.eq_ignore_ascii_case("to"))
                .and_then(|word| price.substr_range(word));
            let price = if let Some(span) = recipient {
                trade.giver = Some(price[span.end..].trim());
                &price[..span.start]
            } else {
                price
            }
            .trim();
            trade.things = if segment.contains(SEGMENT_SEPARATORS) {
                Err("hand-in continues in another segment".into())
            } else if let Some(tail) = chance
                .map(|s| terms[s.end..].trim())
                .filter(|tail| !tail.is_empty() && !tail.eq_ignore_ascii_case("to get it"))
            {
                Err(format!("unexpected text after small chance {tail:?}"))
            } else if trade.giver == Some("") {
                Err("no vendor name after to or at".into())
            } else if price.eq_ignore_ascii_case("various ingredients") {
                Err("various ingredients".into())
            } else {
                price_things(price)
            };
        }
        Some(trade)
    }
}

type Thing<'a> = (Option<i64>, &'a str);

fn price_things(price: &str) -> Result<Vec<Thing<'_>>, String> {
    let mut things = Vec::new();
    let mut start = 0;
    let mut closing_brackets = Vec::new();
    for (index, character) in price.char_indices() {
        match character {
            '(' => closing_brackets.push(')'),
            '[' => closing_brackets.push(']'),
            ')' | ']' if closing_brackets.pop() != Some(character) => return Err("unmatched bracket".into()),
            ')' | ']' => continue,
            _ if !closing_brackets.is_empty() || index < start => continue,
            ',' => {
                things.push(thing(&price[start..index])?);
                start = index + 1;
            }
            _ if index == start || price[..index].ends_with(char::is_whitespace) => {
                let before = price[start..index].trim();
                let rest = &price[index..];
                if rest.get(..3).is_some_and(|word| word.eq_ignore_ascii_case("and"))
                    && is_whole_words(price, index..index + 3)
                {
                    if !before.is_empty() || !price[..start].ends_with(',') {
                        things.push(thing(before)?);
                    }
                    start = index + 3;
                } else if character.is_ascii_digit() && !before.is_empty() {
                    things.push(thing(before)?);
                    start = index;
                }
            }
            _ => {}
        }
    }
    if !closing_brackets.is_empty() {
        return Err("unmatched bracket".into());
    }
    things.push(thing(&price[start..])?);
    Ok(things)
}

fn thing(text: &str) -> Result<Thing<'_>, String> {
    let text = text.trim();
    let text = if let Some(span) = first_phrase(text, std::iter::once("from")) {
        let place = text[span.end..].trim();
        if !KNOWN_PLACES.iter().any(|known| place.eq_ignore_ascii_case(known)) {
            return Err(format!("unknown place {place:?}"));
        }
        text[..span.start].trim_end()
    } else {
        text
    };
    if text.is_empty() {
        return Err("no thing named".into());
    }
    if !text.starts_with(|c: char| c.is_ascii_digit() || c == '-') {
        return Ok((None, text));
    }
    let (number, name) = text.split_once(char::is_whitespace).ok_or("no thing after quantity")?;
    let quantity = number.parse::<i64>().ok().filter(|n| *n > 0).ok_or("invalid quantity")?;
    Ok((Some(quantity), name.trim()))
}
