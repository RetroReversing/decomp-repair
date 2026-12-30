//! widened_field_read_repairs.py: a halfword field m2c read narrowly, cast to int and compared, read as the word it is.
//! Nothing in the source says the target reads the word, and reading it takes in the next halfword, so this module offers
//! nothing: only a word load in the target shows the rewrite is right, and no saved draft has both the shape and that load.
use super::cs;

type Text = Vec<char>;

/// `variants(source, name)`: none, see the module comment.
pub fn variants(_source: &[char], _name: &[char]) -> Vec<(Text, Text)> {
    let _ = cs("");
    vec![]
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "widened_field_read_repairs.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}
