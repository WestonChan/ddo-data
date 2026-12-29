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
    Fraction => "the amount is not a whole number",
    NonPlain => "the buff reader needs a plain effect",
    UnknownEffect => "the effect type is unknown",
    UnmappedTarget => "the targets do not resolve to a stat",
    NoLine => "no line carries this effect amount",
    BuffValue => "no link, default or enhancement bonus carries this value",
}
