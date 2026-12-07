#![no_main]

libfuzzer_sys::fuzz_target!(|input: &str| {
    hdbconnect_mcp::fuzzing::tool_arguments(input);
});
