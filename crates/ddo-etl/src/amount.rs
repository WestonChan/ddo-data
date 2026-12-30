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
    Cosmetic => "left out as cosmetic",
    DuplicateSet => "a second set of a used name",
    MissingOwner => "not in our data",
    BuffValue => "no link, default or enhancement bonus carries this value",
}

pub(crate) fn integer(text: &str) -> Result<i64, AmountRefusal> {
    use AmountRefusal::{Fraction, OutOfRange};

    let text = text.trim();
    if !text.contains(['.', 'e', 'E']) {
        return text.parse().map_err(|_| OutOfRange);
    }
    let (mantissa, exponent) = text.split_once(['e', 'E']).unwrap_or((text, "0"));
    let (whole, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
    let digits = format!("{whole}{fraction}");
    let significant = digits.trim_end_matches('0');
    if matches!(significant, "" | "-" | "+") {
        return Ok(0);
    }
    let trailing = i64::try_from(digits.len() - significant.len()).map_err(|_| OutOfRange)?;
    let places = i64::try_from(fraction.len()).map_err(|_| OutOfRange)?;
    let exponent = exponent.parse::<i64>().map_err(|_| OutOfRange)?;
    let power = exponent.saturating_add(trailing - places);
    if power < 0 {
        return Err(Fraction);
    }
    let scale = 10_i64.checked_pow(u32::try_from(power).map_err(|_| OutOfRange)?).ok_or(OutOfRange)?;
    significant.parse::<i64>().map_err(|_| OutOfRange)?.checked_mul(scale).ok_or(OutOfRange)
}
