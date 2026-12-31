pub mod augments;
pub mod challenges;
pub mod classes;
pub mod clickies;
pub mod effect;
pub mod feats;
pub mod guild_buffs;
pub mod item_buffs;
pub mod items;
pub mod optional_buffs;
pub mod patrons;
pub mod quests;
pub mod races;
pub mod requirements;
pub mod sentient_gems;
pub mod set_bonuses;
pub mod spells;
pub mod stances;
pub mod trees;

use anyhow::{ensure, Context, Result};
use serde::de::DeserializeOwned;
use std::path::Path;

pub(crate) fn parse_xml_file<T: DeserializeOwned>(path: &Path) -> Result<T> {
    let file_text = std::fs::read_to_string(path).with_context(|| format!("reading {}", path.display()))?;
    let file_text = file_text.strip_prefix('\u{feff}').unwrap_or(&file_text);
    let uncoloured_text = text_without_colour_tags(file_text).with_context(|| format!("reading {}", path.display()))?;
    quick_xml::de::from_str(&uncoloured_text).with_context(|| format!("parsing {}", path.display()))
}

fn text_without_colour_tags(text: &str) -> Result<String> {
    let mut segments = text.split('{');
    let mut uncoloured_text = segments.next().unwrap_or_default().to_string();
    let mut unknown_tags = Vec::new();
    for segment in segments {
        if let Some(following_text) = text_after_colour_tag(segment) {
            uncoloured_text.push_str(following_text);
            continue;
        }
        if names_a_colour(segment) {
            unknown_tags.push(format!("{{{}", tag_excerpt(segment)));
        }
        uncoloured_text.push('{');
        uncoloured_text.push_str(segment);
    }
    ensure!(unknown_tags.is_empty(), "colour tags of an unknown form: {}", unknown_tags.join(", "));
    Ok(uncoloured_text)
}

fn text_after_colour_tag(segment: &str) -> Option<&str> {
    if let Some(following_text) = segment.strip_prefix("/colour}") {
        return Some(following_text);
    }
    let (colour, following_text) = segment.strip_prefix("colour")?.split_once('}')?;
    is_hex_colour(colour).then_some(following_text)
}

fn names_a_colour(segment: &str) -> bool {
    let tag_name = segment.trim_start_matches(['/', ' ']);
    ["colour", "color"]
        .iter()
        .any(|word| tag_name.get(..word.len()).is_some_and(|start| start.eq_ignore_ascii_case(word)))
}

fn is_hex_colour(colour: &str) -> bool {
    colour
        .strip_prefix("=#")
        .is_some_and(|digits| matches!(digits.len(), 3 | 6) && digits.chars().all(|digit| digit.is_ascii_hexdigit()))
}

fn tag_excerpt(segment: &str) -> &str {
    let excerpt_end = segment.find(['}', '<']).map_or(segment.len(), |position| {
        if segment[position..].starts_with('}') {
            position + 1
        } else {
            position
        }
    });
    &segment[..excerpt_end]
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ConditionText(pub String);

impl<'de> serde::Deserialize<'de> for ConditionText {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        struct Contents;
        impl<'de> serde::de::Visitor<'de> for Contents {
            type Value = ConditionText;
            fn expecting(&self, formatter: &mut std::fmt::Formatter) -> std::fmt::Result {
                formatter.write_str("an XML condition")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut elements: A) -> Result<Self::Value, A::Error> {
                let mut text = String::new();
                while let Some(name) = elements.next_key::<String>()? {
                    if name == "$text" {
                        text.push_str(&quick_xml::escape::escape(elements.next_value::<String>()?));
                    } else {
                        let inner = if name.starts_with('@') {
                            quick_xml::escape::escape(elements.next_value::<String>()?).into_owned()
                        } else {
                            elements.next_value::<ConditionText>()?.0
                        };
                        text.push_str(&format!("<{name}>{inner}</{name}>"));
                    }
                }
                Ok(ConditionText(text))
            }
        }
        deserializer.deserialize_map(Contents)
    }
}

pub(crate) fn next_child<'de, A: serde::de::MapAccess<'de>>(elements: &mut A) -> Result<Option<String>, A::Error> {
    while let Some(name) = elements.next_key::<String>()? {
        if name != "$text" {
            return Ok(Some(name));
        }
        let text = elements.next_value::<String>()?;
        if !text.chars().all(|c| c.is_whitespace() || matches!(c, '\u{200b}' | '\u{feff}')) {
            return Err(serde::de::Error::custom(format!("unexpected <$text> between elements: {text:?}")));
        }
    }
    Ok(None)
}

macro_rules! read_children {
    (
        $ty:ident, $key:literal => $required:ident,
        optional { $($tag:literal => $field:ident),* },
        repeated { $($many:literal => $list:ident),* }
    ) => {
        impl<'de> serde::Deserialize<'de> for $ty {
            fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
                struct Children;

                impl<'de> serde::de::Visitor<'de> for Children {
                    type Value = $ty;

                    fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                        f.write_str(stringify!($ty))
                    }

                    fn visit_map<A: serde::de::MapAccess<'de>>(self, mut elements: A) -> Result<$ty, A::Error> {
                        use serde::de::Error;
                        let mut result = $ty::default();
                        let mut required = None;
                        while let Some(name) = $crate::xml::next_child(&mut elements)? {
                            match name.as_str() {
                                $key if required.is_none() => required = Some(elements.next_value()?),
                                $key => return Err(A::Error::duplicate_field($key)),
                                $(
                                    $tag if result.$field.is_none() => result.$field = Some(elements.next_value()?),
                                    $tag => return Err(A::Error::duplicate_field($tag)),
                                )*
                                $($many => result.$list.push(elements.next_value()?),)*
                                _ => return Err(A::Error::unknown_field(&name, &[$key, $($tag,)* $($many,)*])),
                            }
                        }
                        result.$required = required.ok_or_else(|| A::Error::missing_field($key))?;
                        Ok(result)
                    }
                }
                deserializer.deserialize_map(Children)
            }
        }
    };
}
pub(crate) use read_children;

#[derive(Debug, Default, Clone, serde::Deserialize)]
pub struct NumberList {
    #[serde(rename = "$text", default)]
    pub text: String,
}

impl NumberList {
    pub fn numbers(&self) -> Result<Vec<f64>, String> {
        self.text.split_whitespace().map(|n| n.parse::<f64>().map_err(|e| format!("{n:?}: {e}"))).collect()
    }

    pub fn integers(&self) -> Result<Vec<i64>, String> {
        self.numbers()?
            .into_iter()
            .map(|v| if v.fract() == 0.0 { Ok(v as i64) } else { Err(format!("{v} is not an integer")) })
            .collect()
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Deserialize)]
pub struct EmptyElement {}

#[derive(Debug, Clone, PartialEq, Eq, serde::Deserialize)]
pub struct Dice {
    #[serde(rename = "Number")]
    pub count: Option<i64>,
    #[serde(rename = "Sides")]
    pub sides: Option<i64>,
    #[serde(rename = "Bonus")]
    pub bonus: Option<i64>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(serde::Deserialize)]
    struct DescribedEntry {
        #[serde(rename = "Description")]
        description: String,
    }

    fn written_file(directory: &tempfile::TempDir, file_text: &str) -> std::path::PathBuf {
        let path = directory.path().join("described.xml");
        std::fs::write(&path, file_text).unwrap();
        path
    }

    #[test]
    fn colour_tags_are_dropped_and_their_words_kept() {
        let directory = tempfile::tempdir().unwrap();
        let path = written_file(
            &directory,
            "\u{feff}<Entry><Description>Offensive {colour=#FFD700}Gildleaf{/colour} or {colour=#008}Ceruleite{/colour} Spells deal 0.5[W} damage</Description></Entry>",
        );
        let entry: DescribedEntry = parse_xml_file(&path).unwrap();
        assert_eq!(entry.description, "Offensive Gildleaf or Ceruleite Spells deal 0.5[W} damage");
    }

    #[test]
    fn every_colour_tag_of_an_unknown_form_is_reported() {
        let directory = tempfile::tempdir().unwrap();
        let path = written_file(
            &directory,
            "<Entry><Description>{colour=gold}Gildleaf{/colour} {colour=#12345}Pyrite{/colour} {Colour=#FFD700}Topaz{/colour } {color=#FFD700}Ruby{/color} {colour Verdanite</Description></Entry>",
        );
        let error = parse_xml_file::<DescribedEntry>(&path).err().unwrap();
        let message = format!("{error:#}");
        for expected in [
            "described.xml",
            "{colour=gold}",
            "{colour=#12345}",
            "{Colour=#FFD700}",
            "{/colour }",
            "{color=#FFD700}",
            "{/color}",
            "{colour Verdanite",
        ] {
            assert!(message.contains(expected), "{expected} missing from {message}");
        }
    }

    #[test]
    fn item_buff_text_drops_colour_tags() {
        let directory = tempfile::tempdir().unwrap();
        let path = written_file(
            &directory,
            "<Buffs><Buff><Type>Gilded</Type><DisplayText>Your {colour=#FFD700}Gildleaf{/colour} spells burn</DisplayText></Buff></Buffs>",
        );
        let definitions = item_buffs::parse(&path).unwrap();
        assert_eq!(definitions["Gilded"].display_text, "Your Gildleaf spells burn");
    }
}
