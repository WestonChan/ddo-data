use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Requirement {
    pub(crate) kind: String,
    pub(crate) items: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) value: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Group {
    pub(crate) kind: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    pub(crate) requirements: Vec<Requirement>,
}

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub(crate) struct Dice {
    pub(crate) counts: Vec<String>,
    pub(crate) sides: Vec<String>,
    pub(crate) bonuses: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) damage: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
#[serde(deny_unknown_fields)]
pub struct AmountIdentity {
    #[serde(default, skip_serializing_if = "String::is_empty")]
    pub(crate) owner: String,
    pub(crate) effect: String,
    #[serde(rename = "type")]
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) amount_type: Option<String>,
    pub(crate) amount: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) items: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) bonus: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) damage: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) value: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) dice: Option<Dice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) rank: Option<i64>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) cap: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stack_source: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) display_name: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) flags: Option<Vec<Flag>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) requirements: Option<Vec<Group>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) single_requirements: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) buff_requirements: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) activation_conditions: Option<Vec<String>>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) buff: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) item: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) item2: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) bonus_type: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) description: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) display_text: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) count: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) stats: Option<Vec<String>>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub(crate) without: Option<Vec<String>>,
}

impl AmountIdentity {
    pub(crate) fn fields(&self) -> anyhow::Result<serde_json::Map<String, serde_json::Value>> {
        let serde_json::Value::Object(fields) = serde_json::to_value(self)? else {
            anyhow::bail!("expected an amount table");
        };
        Ok(fields)
    }

    pub(crate) fn validate_fields(&self) -> anyhow::Result<()> {
        use anyhow::ensure;
        static SCHEMA: std::sync::LazyLock<schemars::Schema> =
            std::sync::LazyLock::new(|| schemars::schema_for!(AmountIdentity));
        let fields = self.fields()?;
        for (name, value) in &fields {
            ensure!(
                !value.as_array().is_some_and(Vec::is_empty),
                "empty list for {name} in answered amount, omit empty lists and use without for absent source fields"
            );
        }
        for name in self.without.iter().flatten() {
            ensure!(
                !matches!(name.as_str(), "owner" | "effect" | "amount" | "count" | "stats" | "without")
                    && SCHEMA.as_value()["properties"].get(name).is_some(),
                "without cannot name {name:?}, expected an optional source field"
            );
            ensure!(!fields.contains_key(name), "answered amount gives {name} and also lists it in without");
        }
        Ok(())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize, schemars::JsonSchema)]
pub(crate) enum Flag {
    Percent,
    AppliesAsItemEffect,
    ItemSpecific,
    Rare,
    UpdatesAutomaticEffects,
}

macro_rules! amount_refusals {
    ($($cause:ident => $reason:literal),+ $(,)?) => {
        #[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
        pub enum AmountRefusal {
            $($cause),+
        }

        impl AmountRefusal {
            pub const ALL: &'static [Self] = &[$(Self::$cause),+];

            pub fn reason(self) -> &'static str {
                match self {
                    $(Self::$cause => $reason),+
                }
            }
        }
    };
}

amount_refusals! {
    NumberList => "the reader needs one number",
    MissingType => "the effect has no amount type",
    UnsupportedType => "the reader only understands Simple amounts",
    OutOfRange => "the number is outside the integer range",
    Fraction => "the amount is not a whole number",
    NonPlain => "the buff reader needs a plain effect",
    UnknownBonusType => "the bonus type is unknown",
    UnknownEffect => "the effect type is unknown",
    UnmappedTarget => "the targets do not resolve to a stat",
    NoLine => "no line carries this effect amount",
    NoNumber => "our line shows no number",
    OtherNumber => "our line shows another number",
    OtherType => "our line shows another bonus type",
    OtherRecord => "our correction does not record the change it made",
    Cosmetic => "left out as cosmetic",
    DuplicateSet => "a second set of a used name",
    MissingOwner => "not in our data",
    BuffValue => "no link, default or enhancement bonus carries this value",
}

fn decimal(text: &str) -> Option<(String, i64)> {
    let magnitude = text.trim_start_matches(['-', '+']);
    let (mantissa, exponent) = magnitude.split_once(['e', 'E']).unwrap_or((magnitude, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let digits = digits.trim_start_matches('0');
    if digits.is_empty() {
        return Some((String::new(), 0));
    }
    let significant = digits.trim_end_matches('0');
    let trailing = i64::try_from(digits.len() - significant.len()).ok()?;
    let places = i64::try_from(fraction.len()).ok()?;
    let power = exponent.parse::<i64>().ok()?.checked_add(trailing - places)?;
    Some((significant.to_owned(), power))
}

pub(crate) fn representable(text: &str, number: f64) -> bool {
    number.is_finite() && number.abs() <= 9_007_199_254_740_992.0 && decimal(text) == decimal(&number.to_string())
}

pub(crate) fn integer(text: &str) -> Result<i64, AmountRefusal> {
    let text = text.trim();
    let number = text.parse::<f64>().map_err(|_| AmountRefusal::OutOfRange)?;
    if !representable(text, number) {
        return Err(AmountRefusal::OutOfRange);
    }
    if number.fract() != 0.0 {
        return Err(AmountRefusal::Fraction);
    }
    Ok(number as i64)
}
