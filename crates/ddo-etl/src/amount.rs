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
    UnknownEffect => "the effect type is unknown",
    UnmappedTarget => "the targets do not resolve to a stat",
    NoLine => "no line carries this effect amount",
    BuffValue => "no link, default or enhancement bonus carries this value",
}

pub(crate) fn integer(text: &str) -> Result<i64, AmountRefusal> {
    let text = text.trim();
    if !text.contains(['e', 'E']) {
        let whole = if let Some((whole, fraction)) = text.split_once('.') {
            if !fraction.bytes().all(|digit| digit == b'0') {
                return Err(AmountRefusal::Fraction);
            }
            if matches!(whole, "" | "+" | "-") {
                return Ok(0);
            }
            whole
        } else {
            text
        };
        return whole.parse().map_err(|_| AmountRefusal::OutOfRange);
    }
    let number = text.parse::<f64>().map_err(|_| AmountRefusal::OutOfRange)?;
    if !(i64::MIN as f64..-(i64::MIN as f64)).contains(&number) {
        return Err(AmountRefusal::OutOfRange);
    }
    if number.fract() != 0.0 {
        return Err(AmountRefusal::Fraction);
    }
    Ok(number as i64)
}
