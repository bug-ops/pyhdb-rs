//! Turns every `rust,ignore` block of the `hdbconnect-arrow` README into a module of this crate.

use std::error::Error;
use std::fmt::Write as _;
use std::path::PathBuf;
use std::{env, fs};

const README: &str = "../../crates/hdbconnect-arrow/README.md";

fn main() -> Result<(), Box<dyn Error>> {
    println!("cargo::rerun-if-changed={README}");

    let readme = fs::read_to_string(README)?;
    let mut lines = (1..).zip(readme.lines());
    let mut modules = String::new();
    while let Some((number, line)) = lines.next() {
        if !line.starts_with("```rust,ignore") {
            continue;
        }
        writeln!(
            modules,
            "#[expect(dead_code, reason = \"README examples are compiled, never called\")]\n\
             mod readme_line_{number} {{"
        )?;
        for (_, code) in lines.by_ref().take_while(|(_, code)| *code != "```") {
            writeln!(modules, "{code}")?;
        }
        modules.push_str("}\n");
    }
    if modules.is_empty() {
        return Err(format!("no `rust,ignore` block found in {README}").into());
    }

    let out = PathBuf::from(env::var("OUT_DIR")?).join("readme_examples.rs");
    fs::write(out, modules)?;
    Ok(())
}
