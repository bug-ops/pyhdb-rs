#![no_main]

libfuzzer_sys::fuzz_target!(|input: &[u8]| {
    hdbconnect_mcp::fuzzing::json_numbers(input);
});
