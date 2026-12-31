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
    SharedCorrection => "one correction could cover this amount or another of his here",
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
