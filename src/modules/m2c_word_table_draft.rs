//! m2c_word_table_draft.py: a raw m2c draft over word tables, repaired as one child. Chains `word_symbol_array_index`,
//! `member_immediate_signedness`, `word_low_byte_read`, `goto_paths_written_out`, `repeated_index_argument` and
//! `m2c_value_temporaries`. `variants(source, name, asm, arch='mips')`; `None` (ni) wherever a step answers `None`
//! (Python raises there). A `None` asm or arch is outside the domain (the Python would fail on `arch not in`/steps).
use super::{
    cs, goto_paths_written_out, m2c_value_temporaries, member_immediate_signedness, repeated_index_argument,
    word_low_byte_read, word_symbol_array_index,
};

type Text = Vec<char>;
const FAMILY: &str = "m2c_word_table_draft";

pub fn variants(source: &[char], name: &[char], asm: &[char], arch: &[char]) -> Option<Vec<(String, Text)>> {
    let first = word_symbol_array_index::variants(source, name)?;
    if first.is_empty() || asm.is_empty() || (arch != cs("mips").as_slice() && arch != cs("mipsel").as_slice()) {
        return Some(vec![]);
    }
    let mut text = first[0].1.clone();
    if let Some(f) = member_immediate_signedness::variants(&text, name, Some(asm))?.first() {
        text = f.1.clone();
    }
    if let Some(f) = word_low_byte_read::variants(&text, name, asm, arch).first() {
        text = f.1.clone();
    }
    if let Some(f) = goto_paths_written_out::variants(&text, name)?.first() {
        text = f.1.clone();
    }
    if let Some(f) = repeated_index_argument::variants(&text, name).first() {
        text = f.1.clone();
    }
    let result: Vec<(String, Text)> = m2c_value_temporaries::variants(&text, name).into_iter().map(|(_, n)| (FAMILY.to_string(), n)).collect();
    Some(if result.is_empty() { vec![(FAMILY.to_string(), text)] } else { result })
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "m2c_word_table_draft.variants" => {
            if a.len() < 3 || a.len() > 4 || a[..3].iter().any(|x| *x == "none") || a.get(3) == Some(&"none") {
                return Some("ni".into());
            }
            let arch = a.get(3).map_or(cs("mips"), |x| text(x));
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &arch).map_or("ni".to_string(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
