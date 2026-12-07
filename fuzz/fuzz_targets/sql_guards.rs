#![no_main]

libfuzzer_sys::fuzz_target!(|input: &str| {
    hdbconnect_mcp::fuzzing::sql_guards(input);
});
