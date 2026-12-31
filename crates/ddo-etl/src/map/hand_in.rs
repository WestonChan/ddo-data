use super::drop_location::{is_whole_words, segment_head, SEGMENT_SEPARATORS};
use std::ops::Range;

const INGREDIENT_PLACES: &[&str] = &["The Subterrane"];
const PRICE_PREFIXES: &[&str] = &["turn in", "turned in", "turn-in"];
const VENDOR_PREFIXES: &[&str] = &["trade with", "sold by"];
const OTHER_HAND_IN_PHRASES: &[&str] =
    &["sells for", "sell for", "exchanged", "upgrade of", "upgraded from", "upgraded form of", "trader"];

fn first_phrase(text: &str, phrases: impl Iterator<Item = &'static str>) -> Option<Range<usize>> {
    let lowercase = text.to_ascii_lowercase();
    phrases
        .filter_map(|phrase| {
            lowercase
                .match_indices(phrase)
                .find(|(start, _)| is_whole_words(text, *start..*start + phrase.len()))
                .map(|(start, _)| start..start + phrase.len())
        })
        .min_by_key(|span| span.start)
}

pub fn hand_in_start(text: &str) -> Option<usize> {
    first_phrase(text, PRICE_PREFIXES.iter().chain(VENDOR_PREFIXES).chain(OTHER_HAND_IN_PHRASES).copied())
        .map(|span| span.start)
}

pub(crate) fn named_giver(segment: &str) -> Result<Option<&str>, &'static str> {
    if let Some(span) = first_phrase(segment, VENDOR_PREFIXES.iter().copied()) {
        if first_phrase(segment, PRICE_PREFIXES.iter().copied()).is_some() {
            return Err("multiple traders");
        }
        return Ok(Some(segment_head(&segment[span.end..]).trim_end_matches([' ', '.'])));
    }
    match HandIn::clause(segment) {
        Ok((_, giver, _)) => Ok(giver),
        Err("no turn-in price") => Ok(None),
        Err(reason) => Err(reason),
    }
}

pub fn names_hand_in(text: &str) -> bool {
    hand_in_start(text).is_some()
}

#[derive(Debug)]
pub struct HandIn<'a> {
    pub things: Vec<Thing<'a>>,
    pub giver: Option<&'a str>,
    pub is_small_chance: bool,
}

impl<'a> HandIn<'a> {
    pub fn read(segment: &'a str) -> Result<Self, String> {
        if segment.contains(SEGMENT_SEPARATORS) {
            return Err("hand-in continues in another segment".into());
        }
        let prefix = first_phrase(segment, PRICE_PREFIXES.iter().copied()).ok_or("no turn-in price")?;
        if first_phrase(segment, VENDOR_PREFIXES.iter().copied()).is_some() {
            return Err("multiple traders".into());
        }
        let before = segment[..prefix.start].trim();
        let mut between = &before[segment_head(before).len()..];
        loop {
            between = between.trim_matches(|c: char| {
                c.is_whitespace() || c.is_ascii_punctuation() && !matches!(c, '(' | ')' | '[' | ']')
            });
            let close = match between.chars().next() {
                Some('(') => ')',
                Some('[') => ']',
                _ => break,
            };
            between = between.split_once(close).ok_or("unmatched bracket")?.1;
        }
        if !between.is_empty() && !chest_clause(between) {
            return Err(format!("unexpected text before price {between:?}"));
        }
        let clause = segment[prefix.end..].trim();
        let chance = first_phrase(clause, std::iter::once("for a small chance"));
        if let Some(span) = &chance {
            let tail = clause[span.end..].trim();
            if !tail.is_empty() && !tail.eq_ignore_ascii_case("to get it") {
                return Err(format!("unexpected text after small chance {tail:?}"));
            }
        }
        let (price, giver) = price_and_giver(&clause[..chance.as_ref().map_or(clause.len(), |s| s.start)])?;
        if price.eq_ignore_ascii_case("various ingredients") {
            return Err("various ingredients".into());
        }
        Ok(Self { things: price_things(price)?, giver, is_small_chance: chance.is_some() })
    }

    pub(crate) fn clause(segment: &'a str) -> Result<(&'a str, Option<&'a str>, bool), &'static str> {
        let prefix = first_phrase(segment, PRICE_PREFIXES.iter().copied()).ok_or("no turn-in price")?;
        let clause = segment[prefix.end..].trim();
        let chance = first_phrase(clause, std::iter::once("for a small chance"));
        let (price, giver) = price_and_giver(&clause[..chance.as_ref().map_or(clause.len(), |s| s.start)])?;
        Ok((price, giver, chance.is_some()))
    }
}

fn chest_clause(text: &str) -> bool {
    let lowercase = text.to_ascii_lowercase();
    let label = lowercase.strip_suffix(" or").unwrap_or(&lowercase).trim_end_matches([',', ' ']);
    matches!(label.split_whitespace().last(), Some("chest" | "chests")) && !label.contains(',')
}

fn price_and_giver(clause: &str) -> Result<(&str, Option<&str>), &'static str> {
    let clause = clause.trim_end();
    let lowercase = clause.to_ascii_lowercase();
    let recipient = lowercase[..clause.len()]
        .split_whitespace()
        .rev()
        .find(|word| matches!(*word, "at" | "to"))
        .and_then(|word| lowercase.substr_range(word));
    let (price, giver) = if let Some(span) = recipient {
        let giver = clause[span.end..].trim_start().trim_end_matches([' ', '.']);
        if giver.is_empty() {
            return Err("no vendor name after to or at");
        }
        (clause[..span.start].trim_end(), Some(giver))
    } else {
        (clause, None)
    };
    Ok((price, giver))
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
        if !INGREDIENT_PLACES.iter().any(|known| place.eq_ignore_ascii_case(known)) {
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
