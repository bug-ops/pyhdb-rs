#![no_main]

use hdbconnect_session::connect_spec::ConnectSpecBuilder;

libfuzzer_sys::fuzz_target!(|input: &str| {
    // Stops before `build`, which would read the files the URL names.
    let _builder = ConnectSpecBuilder::from_url(input);
});
