//! reused_counter_split_scope.py: a loop counter's name reused by an earlier value, split and its start weighted in one step.
//! Public Python-named function: `variants(source, name, header)`; `Err(())` where a dependency hands back (answered `ni`).
use super::pattern_repairs::{group, re};
use super::{cs, loop_weight_repairs, reused_temp_split_repairs};
use std::collections::BTreeSet;

type Text = Vec<char>;

pub const FAMILY: &str = "reused_counter_split_scope";
pub const LIMIT: usize = 6;
const SINGLE: &str = r"/\*__repair_loop_weight\*/do \{ ([A-Za-z_]\w*) = (?:0[xX][0-9A-Fa-f]+|\d+); \} while \(0\);";
const MARK: &str = "/*__repair_loop_weight*/";

fn words(t: &[char]) -> BTreeSet<Text> {
    re(r"[A-Za-z_]\w*").find_all(t).iter().map(|m| t[m[0].unwrap()..m[1].unwrap()].to_vec()).collect()
}

/// `variants(source, name, header='')`: every `reused_temp_split` result with one counter-start wrapper on the new name.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Result<Vec<(&'static str, Text)>, ()> {
    let mut result = vec![];
    let single = re(SINGLE);
    let mark = cs(MARK);
    let before = words(source);
    for (family, split) in reused_temp_split_repairs::variants(source, name).map_err(|_| ())? {
        if family != reused_temp_split_repairs::FAMILY {
            continue;
        }
        let created: BTreeSet<Text> = words(&split).difference(&before).cloned().collect();
        for (kind, weighted) in loop_weight_repairs::variants(&split, name, header, &[], &[1, 2, 3]).ok_or(())? {
            let wrapped = if kind == "loop_weight_scope" { single.search(&weighted, 0) } else { None };
            if let Some(m) = wrapped {
                let count = weighted.windows(mark.len()).filter(|w| *w == &mark[..]).count();
                if created.contains(group(&weighted, &m, 1)) && count == 1 {
                    result.push((FAMILY, weighted));
                    if result.len() >= LIMIT {
                        return Ok(result);
                    }
                }
            }
        }
    }
    Ok(result)
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    if a.len() != 3 || a.iter().any(|x| *x == "none") {
        return Some("ni".into());
    }
    match name {
        "reused_counter_split_scope.variants" => Some(match variants(&text(a[0]), &text(a[1]), &text(a[2])) {
            Ok(v) => list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)])),
            Err(_) => "ni".into(),
        }),
        _ => Some("ni".into()),
    }
}
