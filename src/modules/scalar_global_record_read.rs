//! scalar_global_record_read: a run of locals copied from scalar globals (`s6 = G1; s7 = G2;`), each read through a
//! one-member record view of its global (`s6 = ((struct { s32 a; } *)&G1)->a;`).
//!
//! The case (SN64 GCC 2.8.1, `-O2`, a 1,060-instruction N64 frame update, 1090 -> 910): two flag words saved into saved
//! registers at the top of a block and stored back at its end. The plain reads were scheduled above the stores of the
//! statement before them; the record reads (a load the scheduler treats as a member access, not a scalar) stay after
//! them, as in the target. Hypothesis from that one function: the alias test of the first scheduler differs between
//! a scalar global and a struct member. `global_read_record` makes a global a record everywhere; this changes only the
//! copies.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scalar_global_record_read",
    families: &["scalar_global_record_read"],
    needs: &["source", "name"],
    order: 100,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scalar_global_record_read";
const LIMIT: usize = 4;
const SCALARS: &[&str] = &["s32", "u32", "int", "s16", "u16", "s8", "u8", "f32", "float"];

fn is_ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(t: &str) -> bool {
    !t.is_empty() && !t.chars().next().unwrap().is_ascii_digit() && t.chars().all(is_ident_char)
}

fn globals(src: &str) -> Vec<(String, String)> {
    let mut out = vec![];
    for line in src.lines() {
        let Some(t) = line.trim().strip_prefix("extern ").and_then(|t| t.strip_suffix(';')) else { continue };
        let w: Vec<&str> = t.split_whitespace().collect();
        if w.len() == 2 && SCALARS.contains(&w[0]) && is_ident(w[1]) {
            out.push((w[1].to_string(), w[0].to_string()));
        }
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((s, e)) = find(source, name) else { return vec![] };
    let src: String = source.iter().collect();
    let pre: String = source[..s].iter().collect();
    let text: String = source[s..e.min(source.len())].iter().collect();
    let post: String = source[e.min(source.len())..].iter().collect();
    let known = globals(&src);
    let lines: Vec<&str> = text.split_inclusive('\n').collect();
    // copy lines: index -> rewritten line
    let mut copies: Vec<(usize, String)> = vec![];
    for (n, line) in lines.iter().enumerate() {
        let t = line.trim();
        let Some((l, g)) = t.strip_suffix(';').and_then(|b| b.split_once(" = ")) else { continue };
        let Some((_, ty)) = known.iter().find(|(name, _)| name == g.trim()) else { continue };
        if !is_ident(l) {
            continue;
        }
        let ind: String = line.chars().take_while(|c| *c == ' ' || *c == '\t').collect();
        copies.push((n, format!("{ind}{l} = ((struct {{ {ty} a; }} *)&{})->a;\n", g.trim())));
    }
    if copies.is_empty() {
        return vec![];
    }
    // runs of adjacent copies, then each copy alone
    let mut groups: Vec<Vec<usize>> = vec![];
    let mut run: Vec<usize> = vec![];
    for (k, (n, _)) in copies.iter().enumerate() {
        if run.last().map_or(false, |&p| copies[p].0 + 1 != *n) {
            groups.push(std::mem::take(&mut run));
        }
        run.push(k);
    }
    groups.push(run);
    groups.retain(|g| g.len() > 1);
    groups.extend((0..copies.len()).map(|k| vec![k]));
    let mut out: Vec<(Vec<char>, Vec<char>)> = vec![];
    for g in groups {
        let mut child: Vec<String> = lines.iter().map(|l| l.to_string()).collect();
        for &k in &g {
            child[copies[k].0] = copies[k].1.clone();
        }
        let whole = format!("{pre}{}{post}", child.concat());
        if whole != src && !out.iter().any(|(_, c)| c.iter().collect::<String>() == whole) {
            out.push((cs(FAMILY), cs(&whole)));
        }
        if out.len() >= LIMIT {
            break;
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_global_record_read.variants" => Some(list(&variants(&text(a[0]), &text(a[1])), |(f, t)| tuple(&[s(f), s(t)]))),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kids(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.into_iter().collect()).collect()
    }

    #[test]
    fn reads_a_run_of_copies_through_record_views() {
        let src = "extern s32 D_8002D420;\nextern s32 D_8002D424;\nvoid f(void) {\n    s6 = D_8002D420;\n    s7 = D_8002D424;\n}\n";
        let k = kids(src);
        assert_eq!(k.len(), 3);
        assert!(k[0].contains("    s6 = ((struct { s32 a; } *)&D_8002D420)->a;\n    s7 = ((struct { s32 a; } *)&D_8002D424)->a;\n"), "{}", k[0]);
    }

    #[test]
    fn a_global_not_declared_as_a_scalar_is_left_alone() {
        assert!(kids("extern Rec D;\nvoid f(void) {\n    s6 = D;\n}\n").is_empty());
    }
}
