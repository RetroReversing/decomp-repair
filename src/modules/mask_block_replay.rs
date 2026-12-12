//! Constants assigned to variables an earlier block scales (`u0 = (u0 & 0x3F) * 16;` for every texture coordinate),
//! written as the unscaled values followed by the same scaling block: `v0 = v1 = 0; u0 = 0x100;` ->
//! `v0 = v1 = 0; u0 = 0x10; ... u0 = (u0 & 0x3F) * 16; v0 = (v0 & 0x3F) * 16; ...`.
//!
//! An N64 entity renderer (SN64 GCC 2.7.2) draws a textured pass whose coordinates are converted with eight
//! `x = (x & 0x3F) * 16;` statements, then a shadow pass with fixed coordinates. With the shadow's scaled values written
//! as constants (`v1 = 0; v0 = v1;`), cse folds the copy to `sh $zero` into `v0`'s spill slot; the target stores the
//! register that holds `v1` (`sh $s3`). The original wrote the raw texel values and ran the same conversion again:
//! the masked results are set through SImode arithmetic that combine folds after cse, so the copy survives and
//! reload stores the register. 5 -> 0, the last row of the function; no other family writes a constant as an
//! expression of itself.
use super::integer_repair_support::{edit, view, IDENT};
use super::pattern_repairs::{finditer, group, re, span};
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "mask_block_replay",
    families: &["mask_block_replay"],
    needs: &["source", "name"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "mask_block_replay";
const LIMIT: usize = 4;

type Text = Vec<char>;

fn text(t: &[char]) -> String {
    t.iter().collect()
}

fn number(t: &str) -> Option<i64> {
    let t = t.trim().trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        i64::from_str_radix(h, 16).ok()
    } else {
        t.parse().ok()
    }
}

fn spell(value: i64, like: &str) -> String {
    if like.trim().starts_with("0x") || like.trim().starts_with("0X") {
        format!("0x{value:X}")
    } else {
        value.to_string()
    }
}

/// One statement of a constant run: its span, the variables it assigns and, for a constant, the constant's span.
struct Assign {
    start: usize,
    end: usize,
    vars: Vec<String>,
    constant: Option<(usize, usize, String)>,
    copy_of: Option<String>,
}

/// `variants(source, name)`: `[(family, new_source)]`, at most `LIMIT`.
pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let num = r"(?:0[xX][0-9a-fA-F]+|[0-9]+)[uUlL]*";
    let mask = re(&format!(r"[ \t]*({IDENT})\s*=\s*\(\s*(\1)\s*&\s*({num})\s*\)\s*\*\s*({num})\s*;[ \t]*\n"));
    // the scaling blocks: runs of at least two mask statements with one mask and one factor
    let hits = finditer(&mask, clean, part.opening + 1, part.end);
    let mut blocks: Vec<(usize, Vec<String>, i64, i64, String, String)> = vec![];
    let mut k = 0;
    while k < hits.len() {
        let (m, f) = (text(group(clean, &hits[k], 3)), text(group(clean, &hits[k], 4)));
        let mut vars = vec![text(group(clean, &hits[k], 1))];
        let mut end = span(&hits[k], 0).1;
        let mut j = k + 1;
        while j < hits.len()
            && span(&hits[j], 0).0 == end
            && number(&text(group(clean, &hits[j], 3))) == number(&m)
            && number(&text(group(clean, &hits[j], 4))) == number(&f)
        {
            vars.push(text(group(clean, &hits[j], 1)));
            end = span(&hits[j], 0).1;
            j += 1;
        }
        if let (true, Some(mv), Some(fv)) = (vars.len() >= 2, number(&m), number(&f)) {
            if fv > 1 && mv > 0 {
                blocks.push((end, vars, mv, fv, m.clone(), f.clone()));
            }
        }
        k = j;
    }
    let stmt = re(&format!(r"([ \t]*)((?:{IDENT}\s*=(?!=)\s*)+)([^;{{}}=]*);[ \t]*\n"));
    let ident = re(IDENT);
    let mut out: Vec<(Text, Text)> = vec![];
    for (block_end, vars, mv, fv, m, f) in &blocks {
        // every statement start after the block where a run of constant assignments to its variables begins
        let mut at = *block_end;
        while at < part.end {
            let mut run: Vec<Assign> = vec![];
            let mut pos = at;
            let mut indent = String::new();
            while let Some(s) = stmt.match_at(clean, pos) {
                let (ss, se) = span(&s, 0);
                let lhs = text(group(clean, &s, 2));
                let rhs = group(clean, &s, 3);
                let names: Vec<String> =
                    finditer(&ident, &cs(&lhs), 0, lhs.len()).iter().map(|x| text(group(&cs(&lhs), x, 0))).collect();
                if names.iter().any(|n| !vars.contains(n)) {
                    break;
                }
                let r = text(rhs);
                let (constant, copy_of) = if let Some(v) = number(&r) {
                    let _ = v;
                    let (rs, re_) = span(&s, 3);
                    (Some((rs, re_, r.trim().to_string())), None)
                } else if vars.contains(&r.trim().to_string()) {
                    (None, Some(r.trim().to_string()))
                } else {
                    break;
                };
                if run.is_empty() {
                    indent = text(group(clean, &s, 1));
                }
                run.push(Assign { start: ss, end: se, vars: names, constant, copy_of });
                pos = se;
            }
            if run.is_empty() {
                // move to the next line
                match clean[at..part.end].iter().position(|&c| c == '\n') {
                    Some(n) => at += n + 1,
                    None => break,
                }
                continue;
            }
            let assigned: Vec<&String> = run.iter().flat_map(|a| a.vars.iter()).collect();
            let constants: Vec<i64> = run.iter().filter_map(|a| a.constant.as_ref().and_then(|c| number(&c.2))).collect();
            let fits = constants.iter().all(|&c| c >= 0 && c % fv == 0 && c / fv <= *mv);
            let distinct = vars.iter().filter(|v| assigned.contains(v)).count();
            // a copy must read a variable the run set before it (its value is then a raw value as well)
            let mut set_so_far: Vec<&String> = vec![];
            let mut copies_ok = true;
            for a in &run {
                if let Some(src) = &a.copy_of {
                    if !set_so_far.contains(&src) {
                        copies_ok = false;
                    }
                }
                set_so_far.extend(a.vars.iter());
            }
            // already followed by the scaling block: nothing to do
            let replayed = mask.match_at(clean, pos).is_some();
            if fits && copies_ok && distinct >= 2 && !constants.is_empty() && !replayed {
                let mut edits: Vec<(usize, usize, Text)> = run
                    .iter()
                    .filter_map(|a| a.constant.as_ref())
                    .map(|(s, e, c)| (*s, *e, cs(&spell(number(c).unwrap() / fv, c))))
                    .collect();
                let mut replay = String::new();
                for v in vars.iter().filter(|v| assigned.contains(v)) {
                    replay.push_str(&format!("{indent}{v} = ({v} & {m}) * {f};\n"));
                }
                edits.push((pos, pos, cs(&replay)));
                let candidate = edit(source, &edits);
                if candidate.as_slice() != source && !out.iter().any(|(_, c)| *c == candidate) {
                    out.push((cs(FAMILY), candidate));
                }
            }
            at = pos.max(at + 1);
            if out.len() >= LIMIT {
                return out;
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "mask_block_replay.variants" => {
            Some(list(&variants(&super::fmt::text(a[0]), &super::fmt::text(a[1])), |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = "void f(Tex *t) {\n    u16 u0, v0, u1, v1;\n    u0 = t->u;\n    v0 = v1 = t->v;\n    u1 = t->u + t->w;\n    u0 = (u0 & 0x3F) * 16;\n    v0 = (v0 & 0x3F) * 16;\n    u1 = (u1 & 0x3F) * 16;\n    v1 = (v1 & 0x3F) * 16;\n    draw(u0, v0, u1, v1);\n    g();\n    v1 = 0;\n    v0 = v1;\n    u0 = 0x100;\n    u1 = 0x2E0;\n    draw(u0, v0, u1, v1);\n}\n";

    #[test]
    fn replays_the_scaling_on_raw_constants() {
        let got = run(SRC);
        assert_eq!(got.len(), 1, "{got:?}");
        assert!(
            got[0].contains("    v1 = 0;\n    v0 = v1;\n    u0 = 0x10;\n    u1 = 0x2E;\n    u0 = (u0 & 0x3F) * 16;\n    v0 = (v0 & 0x3F) * 16;\n    u1 = (u1 & 0x3F) * 16;\n    v1 = (v1 & 0x3F) * 16;\n    draw(u0, v0, u1, v1);\n}"),
            "{}",
            got[0]
        );
    }

    #[test]
    fn handles_chains() {
        let src = SRC.replace("    v1 = 0;\n    v0 = v1;\n    u0 = 0x100;\n    u1 = 0x2E0;\n", "    u0 = u1 = 0x100;\n    v0 = v1 = 0;\n");
        let got = run(&src);
        assert!(got[0].contains("    u0 = u1 = 0x10;\n    v0 = v1 = 0;\n    u0 = (u0 & 0x3F) * 16;"), "{}", got[0]);
    }

    #[test]
    fn leaves_constants_the_scaling_cannot_make() {
        // 0x108 is not a multiple of 16; 0x500 / 16 is above the mask
        assert!(run(&SRC.replace("u0 = 0x100;", "u0 = 0x108;")).is_empty());
        assert!(run(&SRC.replace("u1 = 0x2E0;", "u1 = 0x500;")).is_empty());
        // no scaling block at all
        assert!(run("void f(void) {\n    u0 = 0x100;\n    u1 = 0x2E0;\n    g(u0, u1);\n}\n").is_empty());
    }
}
