//! collapsed_guard_fence_inline.py: identical-arm collapse, one-shot scope unwrap and adjacent inline as one child
//! (`variants(source, name, header='')`). `ni` only when `compiler_shape_repairs.variants` hands back.
use super::identical_arm_collapse_repairs;
use super::compiler_shape_repairs;
use super::integer_repair_support::view;
use super::local_inline_repairs::adjacent;
use super::wave21a_util::*;
use super::cs;

const FAMILY: &str = "collapsed_guard_fence_inline";

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Option<Vec<(&'static str, Text)>> {
    let mut out: Vec<Text> = vec![];
    for (_, collapsed) in identical_arm_collapse_repairs::variants(source, name, true).into_iter().take(3) {
        if collapsed == source {
            continue;
        }
        let unwrapped: Vec<Text> = compiler_shape_repairs::variants(&collapsed, name, Some(&cs("mips")), header)?
            .into_iter().filter(|(f, t)| f == "one_shot_scope" && *t != collapsed).map(|(_, t)| t).take(2).collect();
        for fenced in unwrapped {
            let Some(part) = view(&fenced, name) else { continue };
            for (_, t) in adjacent(&fenced, &part).into_iter().take(4) {
                if t != fenced {
                    out.push(t);
                }
            }
        }
    }
    let mut seen: Vec<Text> = vec![];
    for t in out {
        if !seen.contains(&t) {
            seen.push(t);
        }
    }
    Some(seen.into_iter().map(|t| (FAMILY, t)).collect())
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::text;
    match name {
        "collapsed_guard_fence_inline.variants" => {
            let h = text(a.get(2).copied().unwrap_or("-"));
            Some(variants(&text(a[0]), &text(a[1]), &h).map_or("ni".to_string(), |r| encode(&r)))
        }
        _ => None,
    }
}
