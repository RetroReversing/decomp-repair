//! arm_switch_volatile_chain.py: identical-arm collapse, the grouped-label range switch and a volatile reload, as one child.
use super::{identical_arm_collapse_repairs as collapse, range_assignment_switch_repairs as range, scalar_reload_volatile_repairs as volatile};

type Text = Vec<char>;
const FAMILY: &str = "arm_switch_volatile_chain";

/// `variants(source, name)`; `None` when the range-switch step answers `None` (keep the Python).
pub fn variants(source: &[char], name: &[char]) -> Option<Vec<(String, Text)>> {
    let mut result: Vec<(String, Text)> = vec![];
    for (_, collapsed) in collapse::variants(source, name, true) {
        let switched = range::variants(&collapsed, name)?;
        for (_, sw) in switched.into_iter().take(1) {
            for (_, vol) in volatile::variants(&sw, name) {
                if !result.iter().any(|(_, t)| *t == vol) {
                    result.push((FAMILY.to_string(), vol));
                }
            }
        }
    }
    result.truncate(4);
    Some(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "arm_switch_volatile_chain.variants" => {
            Some(variants(&text(a[0]), &text(a[1])).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&f.chars().collect::<Vec<_>>()), s(t)]))))
        }
        _ => None,
    }
}
