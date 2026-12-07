#![no_main]

libfuzzer_sys::fuzz_target!(|input: &str| {
    hdbconnect::fuzz_connection_url(input);
});
