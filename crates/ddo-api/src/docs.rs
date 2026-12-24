pub struct ResponseExample {
    pub route: &'static str,
    pub file_name: &'static str,
    pub example_json: &'static str,
    pub name: Option<&'static str>,
}

macro_rules! declare_response_examples {
    ($api_version:literal: $(($route:literal, $example_file:literal $(, $name:literal)?)),* $(,)?) => {
        pub(crate) const RESPONSE_EXAMPLES: &[crate::docs::ResponseExample] = &[$(crate::docs::ResponseExample {
            route: $route,
            file_name: concat!($example_file, ".json"),
            example_json: include_str!(concat!("../../../docs/examples/", $api_version, "/", $example_file, ".json")),
            name: declare_response_examples!(@name $($name)?),
        }),*];
    };
    (@name $name:literal) => { Some($name) };
    (@name) => { None };
}
pub(crate) use declare_response_examples;
