//! A narrow parameter the original used as its own working variable: m2c seeds a local from it (`x = x0;`) and resets
//! the local from it later, which keeps the parameter alive on the stack and shifts every saved register. The parameter
//! becomes the variable, under the local's name, and a copy made in the declarations serves the resets (an N64 text
//! drawer: 1317 -> 30). A rule cannot say it: the parameter takes the local's name, its type comes from the casts the
//! local is read through, and the later seeds take a name that is new.
use super::integer_repair_support::{edit, view};
use super::pattern_repairs::{re, slice};
use super::{cs, escape, RustRepairMeta};

type Text = Vec<char>;

pub const FAMILY: &str = "parameter_working_variable";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 176,
    lanes: &["beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

fn words(t: &[char], word: &str) -> Vec<(usize, usize)> {
    re(&format!(r"(?<![\w.>]){word}\b")).find_all(t).iter().filter_map(|m| Some((m[0]?, m[1]?))).collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let Some(part) = view(source, name) else { return vec![] };
    let clean = &part.clean;
    let function: String = escape(name).iter().collect();
    let Some(signature) = re(&format!(r"\b{function}\s*\(([^(){{}};]*)\)\s*\{{")).search(slice(clean, 0, part.opening + 1), 0)
    else {
        return vec![];
    };
    let (params_at, params_end) = (signature[2].unwrap(), signature[3].unwrap());
    let base = part.opening + 1;
    let body = slice(clean, base, part.end.saturating_sub(1));
    let group = |t: &[char], m: &[Option<usize>], n: usize| -> String { t[m[2 * n].unwrap()..m[2 * n + 1].unwrap()].iter().collect() };
    let mut out: Vec<(Text, Text)> = vec![];
    for p in re(r"\b(u8|s8|u16|s16)\s+([A-Za-z_]\w*)\s*(?=,|$)").find_all(slice(clean, params_at, params_end)) {
        let params = slice(clean, params_at, params_end);
        let (kind, param) = (group(params, &p, 1), group(params, &p, 2));
        // Every use of the parameter is a seed of one and the same local, and there are at least two.
        let seeds = re(&format!(r"(?m)^[ \t]*([A-Za-z_]\w*)\s*=\s*{param}\s*;[ \t]*\n")).find_all(body);
        if seeds.len() < 2 || words(body, &param).len() != seeds.len() {
            continue;
        }
        let local = group(body, &seeds[0], 1);
        if local == param || seeds.iter().any(|m| group(body, m, 1) != local) {
            continue;
        }
        let declarations = re(&format!(r"(?m)^([ \t]*)(?:s32|u32|s16|u16|s8|u8|int)\s+{local}\s*;")).find_all(body);
        let [declaration] = declarations.as_slice() else { continue };
        // The first seed is the local's first mention after its declaration: nothing reads it before.
        let first = words(body, &local).into_iter().find(|&(a, _)| a >= declaration[1].unwrap());
        if first.map(|(a, _)| a) != Some(seeds[0][2].unwrap()) {
            continue;
        }
        let start = format!("{local}Start");
        if !words(clean, &start).is_empty() {
            continue;
        }
        let casts: Vec<String> = re(&format!(r"\(\s*(u8|s8|u16|s16)\s*\)\s*{local}\b"))
            .find_all(body)
            .iter()
            .map(|m| group(body, m, 1))
            .collect();
        let typed = match casts.first() {
            Some(c) if casts.iter().all(|x| x == c) => c.clone(),
            _ => kind.clone(),
        };
        let indent = group(body, declaration, 1);
        let mut edits = vec![
            (params_at + p[0].unwrap(), params_at + p[1].unwrap(), cs(&format!("{typed} {local}"))),
            (base + declaration[0].unwrap(), base + declaration[1].unwrap(), cs(&format!("{indent}{typed} {start} = {local};"))),
            (base + seeds[0][0].unwrap(), base + seeds[0][1].unwrap(), vec![]),
        ];
        for seed in &seeds[1..] {
            let at = base + seed[0].unwrap();
            let from = at + clean[at..base + seed[1].unwrap()].iter().position(|&c| c == '=').unwrap_or(0) + 1;
            if let Some(&(a, b)) = words(&clean[from..base + seed[1].unwrap()], &param).first() {
                edits.push((from + a, from + b, cs(&start)));
            }
        }
        out.push((cs(FAMILY), edit(source, &edits)));
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "parameter_working_variable.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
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

    #[test]
    fn the_parameter_becomes_the_local_and_a_copy_serves_the_resets() {
        let src = "void f(u8 *t, u16 x0, s16 y) {\n    s32 x;\n\n    x = x0;\n    while (*t) {\n        x += g((s16) x);\n        if (*t == 10) {\n            x = x0;\n        }\n    }\n}\n";
        let want = "void f(u8 *t, s16 x, s16 y) {\n    s16 xStart = x;\n\n    while (*t) {\n        x += g((s16) x);\n        if (*t == 10) {\n            x = xStart;\n        }\n    }\n}\n";
        assert_eq!(run(src), vec![want.to_string()]);
    }

    #[test]
    fn a_parameter_read_otherwise_or_seeded_once_is_left_alone() {
        assert!(run("void f(u16 x0) {\n    s32 x;\n    x = x0;\n    g(x);\n}\n").is_empty());
        assert!(run("void f(u16 x0) {\n    s32 x;\n    x = x0;\n    g(x0);\n    x = x0;\n}\n").is_empty());
    }
}
