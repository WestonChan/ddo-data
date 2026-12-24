const LINKER_SETTINGS: [&str; 11] = [
    "-sEXPORTED_FUNCTIONS=_main,_incoming_buffer,_open_database,_answer_request,_outgoing_pointer,_outgoing_byte_count",
    "-sEXPORTED_RUNTIME_METHODS=HEAPU8",
    "-sEXPORT_NAME=createGameDataApi",
    "-sMODULARIZE=1",
    "-sEXPORT_ES6=1",
    "-sSINGLE_FILE=1",
    "-sENVIRONMENT=worker,node",
    "-sALLOW_MEMORY_GROWTH=1",
    "-sSTACK_SIZE=1048576",
    "-Wno-deprecated",
    "-Werror",
];

fn main() {
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=js/open.js");
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("emscripten") {
        return;
    }
    let crate_directory = std::env::var("CARGO_MANIFEST_DIR").expect("cargo names the crate's directory");
    let opening_function_path = format!("{crate_directory}/js/open.js");
    for linker_argument in LINKER_SETTINGS.into_iter().chain(["--extern-post-js", &opening_function_path]) {
        println!("cargo::rustc-link-arg-bins={linker_argument}");
    }
}
