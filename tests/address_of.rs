//! No repair may look for the address-of operator with a bare `&`: it also matches the second `&` of `&&` and a bitwise
//! and. Patterns use `(?&)` (`src/address_of.rs`). This reads every module's source, so a new one is held to it too.
use std::path::Path;

/// Openings of a pattern (or of one of its alternatives) under which the next `&` may follow anything.
const BARE: [&str; 8] = [
    r##"r"&\s*"##,
    r##"|&\s*{"##,
    r##"--|&)"##,
    r##"(?<!&)&\s*{"##,
    r##"(?<!&)&(?!&)\s*{"##,
    r##"(?<!&)&(?!&)\s*\(*\s*{"##,
    r##"(?<![\w.>])(&\s*)?"##,
    r##"(?<![&\w)\]])&\s*{"##,
];

/// The patterns under those openings that look for the bitwise and itself.
const BITWISE: [&str; 9] = [
    r##"r"&\s*&|"##,
    r##"r"&\s*&\s*$"##,
    r##"cs(BYTES), &cs(r"&\s*")"##,
    r##"&\s*(0[xX]"##,
    r##"&\s*0[xX]"##,
    r##"&\s*(?P<mask>"##,
    r##"&\s*\(\s*({NUMBER})"##,
    r##"(re(r"&\s*$"), re(r"&&\s*$"))"##,
    r##"if re(r"&\s*$").search(before, 0).is_some() && re(r"&&\s*$")"##,
];

#[test]
fn no_module_finds_addresses_with_a_bare_ampersand() {
    let mut wrong = vec![];
    for entry in std::fs::read_dir(Path::new(env!("CARGO_MANIFEST_DIR")).join("src/modules")).unwrap() {
        let path = entry.unwrap().path();
        if path.extension().map_or(true, |x| x != "rs") {
            continue;
        }
        let text = std::fs::read_to_string(&path).unwrap();
        let code = text.split("#[cfg(test)]").next().unwrap();
        for (number, line) in code.lines().enumerate() {
            if !line.trim_start().starts_with("//") && BARE.iter().any(|bare| line.contains(bare)) && !BITWISE.iter().any(|and| line.contains(and)) {
                wrong.push(format!("{}:{}: {}", path.display(), number + 1, line.trim()));
            }
        }
    }
    assert!(wrong.is_empty(), "write the address-of operator as `(?&)`:\n{}", wrong.join("\n"));
}
