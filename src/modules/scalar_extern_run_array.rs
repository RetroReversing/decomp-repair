//! A run of same-typed scalar externs at consecutive addresses (`extern f32 D_80123534; extern f32 D_80123538;
//! extern f32 D_8012353C;`, how m2c and splat name the words of one table) written as the one array the game declared
//! (`extern f32 D_80123534[3];`), every reference `D_80123538` becoming `D_80123534[1]`.
//!
//! Why (a hypothesis read from the output, not traced in the compiler): GCC 2.7.2 marks an array element reference
//! `MEM_IN_STRUCT_P` and a plain scalar global not, and its alias test then lets the scalar load move above a store
//! through a structure pointer that the array element load stays below. The same global read as a scalar is scheduled
//! earlier, so the computation that uses it is interleaved with the stores before it.
//!
//! Case: a 352-instruction KMC GCC 2.7.2 `-O2 -g` N64 task function that reads a target point from three adjacent
//! floats and stores a velocity through an actor pointer just before computing `-(z * 5.0f) / 4.0f`: the three scalar
//! externs scored 900 (the product hoisted above the velocity stores), the array read 0. `neighbour_symbol_rebase`
//! rewrites neighbours as cast byte offsets (`*(f32 *)((char *)D_X + 0x4)`), which kept 900.
use super::csource::find;
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scalar_extern_run_array",
    families: &["scalar_extern_run_array"],
    needs: &["source", "name"],
    order: 182,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scalar_extern_run_array";
const MAX_CHILDREN: usize = 8;
const MAX_RUN: usize = 64;

fn size_of(ty: &str) -> Option<i64> {
    Some(match ty {
        "s8" | "u8" | "char" | "signed char" | "unsigned char" => 1,
        "s16" | "u16" | "short" | "unsigned short" => 2,
        "s32" | "u32" | "int" | "unsigned int" | "f32" | "float" | "long" | "unsigned long" => 4,
        "s64" | "u64" | "f64" | "double" | "long long" | "unsigned long long" => 8,
        _ => return None,
    })
}

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

struct Decl {
    line: usize,
    ty: String,
    name: String,
    at: i64,
}

/// `extern T D_XXXXXXXX;` on a line of its own (scalar, no array suffix, no initializer).
fn declaration(line: &str) -> Option<(String, String, i64)> {
    let s = line.trim();
    let rest = s.strip_prefix("extern")?;
    if !rest.starts_with([' ', '\t']) {
        return None;
    }
    let rest = rest.trim().strip_suffix(';')?.trim_end();
    let split = rest.rfind([' ', '\t'])?;
    let (ty, name) = (rest[..split].split_whitespace().collect::<Vec<_>>().join(" "), &rest[split + 1..]);
    let hex = name.strip_prefix("D_")?;
    if hex.len() != 8 || !hex.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    size_of(&ty)?;
    Some((ty, name.to_string(), i64::from_str_radix(hex, 16).ok()?))
}

/// Every whole-word occurrence of `word` in `text`, as byte offsets.
fn occurrences(text: &str, word: &str) -> Vec<usize> {
    let b = text.as_bytes();
    let mut out = vec![];
    let mut from = 0;
    while let Some(p) = text[from..].find(word) {
        let at = from + p;
        let end = at + word.len();
        let before = at == 0 || !is_ident(b[at - 1] as char);
        let after = end >= b.len() || !is_ident(b[end] as char);
        if before && after {
            out.push(at);
        }
        from = end;
    }
    out
}

/// The source with one run merged: the first declaration sized, the others dropped, every reference indexed.
fn merge(lines: &[&str], run: &[&Decl]) -> String {
    let first = run[0];
    let drop: Vec<usize> = run[1..].iter().map(|d| d.line).collect();
    let mut kept: Vec<String> = vec![];
    for (i, l) in lines.iter().enumerate() {
        if drop.contains(&i) {
            continue;
        }
        if i == first.line {
            let indent = &l[..l.len() - l.trim_start().len()];
            kept.push(format!("{indent}extern {} {}[{}];", first.ty, first.name, run.len()));
            continue;
        }
        let mut line = l.to_string();
        for (k, d) in run.iter().enumerate() {
            let hits = occurrences(&line, &d.name);
            for &at in hits.iter().rev() {
                line.replace_range(at..at + d.name.len(), &format!("{}[{k}]", first.name));
            }
        }
        kept.push(line);
    }
    kept.join("\n")
}

/// `extern T D_XXXXXXXX;` or `extern T D_XXXXXXXX[];` of a word type: (line, type, name, address, is an array).
fn word_declaration(line: &str) -> Option<(String, String, i64, bool)> {
    let s = line.trim().strip_suffix(';')?.trim_end();
    let (s, array) = match s.strip_suffix("[]") {
        Some(t) => (t, true),
        None => (s, false),
    };
    let (ty, name, at) = declaration(&format!("{s};"))?;
    matches!(ty.as_str(), "s32" | "u32" | "int").then_some((ty, name, at, array))
}

/// The farthest a word may lie above the first of its table.
const SPAN: i64 = 0x400;

/// Word globals scattered through one table, scalars and arrays alike (`D_X[]`, then `D_X+0x90`, `D_X+0x98[]`),
/// written as one array at the lowest of them: `D_X+0x98[i]` becomes `D_X[38 + i]`. One symbol lets the compiler
/// form each address from the others, as the target does.
///
/// The case (KMC GCC 2.7.2 `-O2 -g`, an N64 results table filled in a loop, 4085 -> 0): digits, a dot, a colon and
/// icons of one handle table, each under its own symbol.
fn one_table(text: &str, body: &str) -> Option<String> {
    let lines: Vec<&str> = text.split('\n').collect();
    let mut decls: Vec<(usize, String, String, i64, bool)> =
        lines.iter().enumerate().filter_map(|(i, l)| word_declaration(l).map(|(t, n, at, a)| (i, t, n, at, a))).collect();
    decls.sort_by_key(|d| d.3);
    decls.retain(|d| !occurrences(body, &d.2).is_empty());
    let (base_line, ty, base, start, base_array) = decls.first()?.clone();
    decls.retain(|d| d.1 == ty && d.3 - start < SPAN && (d.3 - start) % 4 == 0);
    // contiguous scalars alone are the run above
    let scattered = decls.iter().any(|d| d.4) || decls.windows(2).any(|w| w[1].3 - w[0].3 != 4);
    if decls.len() < 3 || !scattered || !decls.iter().any(|d| d.4) {
        return None;
    }
    let mut kept = vec![];
    for (i, l) in lines.iter().enumerate() {
        if i == base_line {
            kept.push(format!("extern {ty} {base}[];"));
            continue;
        }
        if decls.iter().any(|d| d.0 == i) {
            continue;
        }
        let mut line = l.to_string();
        for d in &decls {
            let k = (d.3 - start) / 4;
            if d.2 == base && base_array {
                continue;
            }
            for &at in occurrences(&line, &d.2).iter().rev() {
                let end = at + d.2.len();
                if !d.4 {
                    line.replace_range(at..end, &format!("{base}[{k}]"));
                    continue;
                }
                let rest = line[end..].trim_start();
                if !rest.starts_with('[') {
                    line.replace_range(at..end, &format!("({base} + {k})"));
                    continue;
                }
                let open = line.len() - rest.len();
                let mut depth = 0;
                let close = line[open..].char_indices().find(|&(_, c)| {
                    depth += match c {
                        '[' => 1,
                        ']' => -1,
                        _ => 0,
                    };
                    depth == 0
                });
                let close = open + close?.0;
                let index = line[open + 1..close].trim().to_string();
                let number = match index.strip_prefix("0x") {
                    Some(h) => i64::from_str_radix(h, 16).ok(),
                    None => index.parse::<i64>().ok(),
                };
                let new = match number {
                    Some(n) => format!("{}", k + n),
                    None if index.chars().all(|c| is_ident(c) || " +*.->[]".contains(c)) => format!("{k} + {index}"),
                    None => format!("{k} + ({index})"),
                };
                line.replace_range(at..=close, &format!("{base}[{new}]"));
            }
        }
        kept.push(line);
    }
    Some(kept.join("\n"))
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Vec<char>, Vec<char>)> {
    let Some((fs, fe)) = find(source, name) else {
        return vec![];
    };
    let text: String = source.iter().collect();
    let body: String = source[fs..fe].iter().collect();
    let lines: Vec<&str> = text.split('\n').collect();
    let mut decls: Vec<Decl> = vec![];
    for (i, l) in lines.iter().enumerate() {
        if let Some((ty, n, at)) = declaration(l) {
            // a symbol declared twice is left alone
            if decls.iter().any(|d| d.name == n) {
                decls.retain(|d| d.name != n);
                continue;
            }
            decls.push(Decl { line: i, ty, name: n, at });
        }
    }
    decls.sort_by_key(|d| d.at);
    let mut runs: Vec<Vec<&Decl>> = vec![];
    for d in &decls {
        let step = size_of(&d.ty).unwrap();
        match runs.last_mut() {
            Some(run) if run.len() < MAX_RUN && run.last().unwrap().ty == d.ty && d.at - run.last().unwrap().at == step => run.push(d),
            _ => runs.push(vec![d]),
        }
    }
    // only runs the function reads, beyond the first word (otherwise nothing is renamed)
    runs.retain(|r| r.len() > 1 && r[1..].iter().any(|d| !occurrences(&body, &d.name).is_empty()));
    let mut out = vec![];
    if let Some(table) = one_table(&text, &body) {
        out.push((cs(FAMILY), cs(&table)));
    }
    for run in &runs {
        if out.len() >= MAX_CHILDREN {
            break;
        }
        out.push((cs(FAMILY), cs(&merge(&lines, run))));
    }
    if runs.len() > 1 && out.len() < MAX_CHILDREN {
        let mut all = text.clone();
        for run in &runs {
            // a merge drops lines, so each run's declarations are found again in the merged text
            let ls: Vec<&str> = all.split('\n').collect();
            let names: Vec<&str> = run.iter().map(|d| d.name.as_str()).collect();
            let fresh: Vec<Decl> = ls
                .iter()
                .enumerate()
                .filter_map(|(i, l)| declaration(l).filter(|(_, n, _)| names.contains(&n.as_str())).map(|(ty, n, at)| Decl { line: i, ty, name: n, at }))
                .collect();
            let mut sorted: Vec<&Decl> = fresh.iter().collect();
            sorted.sort_by_key(|d| d.at);
            if sorted.len() == run.len() {
                all = merge(&ls, &sorted);
            }
        }
        if all != text {
            out.push((cs(FAMILY), cs(&all)));
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_extern_run_array.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    const SRC: &str = concat!(
        "extern f32 D_80123534;\nextern f32 D_80123538;\nextern f32 D_8012353C;\nextern u8 D_80123541;\n",
        "void f(struct A *a) {\n    f32 d[3];\n",
        "    d[0] = D_80123534 - a->x;\n    d[1] = D_80123538 - a->y;\n    d[2] = D_8012353C - a->z;\n",
        "    D_80123541 = 0;\n    a->vz = 2.0f;\n    g(a, -(D_8012353C * 5.0f) / 4.0f);\n}\n"
    );

    #[test]
    fn merges_adjacent_floats_into_one_array() {
        let out = texts(SRC);
        assert_eq!(out.len(), 1, "{out:?}");
        let c = &out[0];
        assert!(c.starts_with("extern f32 D_80123534[3];\nextern u8 D_80123541;\n"), "{c}");
        assert!(!c.contains("D_80123538") && !c.contains("D_8012353C"), "{c}");
        assert!(c.contains("d[0] = D_80123534[0] - a->x;"));
        assert!(c.contains("d[1] = D_80123534[1] - a->y;"));
        assert!(c.contains("g(a, -(D_80123534[2] * 5.0f) / 4.0f);"));
        assert!(c.contains("D_80123541 = 0;"));
    }

    #[test]
    fn scattered_words_and_arrays_become_one_table() {
        let src = "extern s32 D_80000100[];\nextern s32 D_80000190;\nextern s32 D_80000198[];\nextern s32 D_80000300[][4];\nvoid f(s32 i) {\n    D_80000300[i][0] = D_80000100[i + 1];\n    D_80000300[i][1] = D_80000190;\n    D_80000300[i][2] = D_80000198[i & 3];\n    g(D_80000198[2], D_80000198);\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 1, "{out:?}");
        let c = &out[0];
        assert!(c.starts_with("extern s32 D_80000100[];\nextern s32 D_80000300[][4];\n"), "{c}");
        assert!(c.contains("= D_80000100[i + 1];") && c.contains("= D_80000100[36];") && c.contains("= D_80000100[38 + (i & 3)];"), "{c}");
        assert!(c.contains("g(D_80000100[40], (D_80000100 + 38));"), "{c}");
    }

    #[test]
    fn leaves_gaps_types_and_unused_neighbours_alone() {
        // a gap (0x8 then 0x10), another type, and a run whose later words the function never reads
        let src = "extern f32 D_80000008;\nextern f32 D_80000010;\nextern s16 D_80000014;\nextern s32 D_80000016;\nextern s32 D_80000020;\nextern s32 D_80000024;\nvoid f(void) {\n    h(D_80000008, D_80000010, D_80000014, D_80000020);\n}\n";
        assert!(texts(src).is_empty(), "{:?}", texts(src));
    }

    #[test]
    fn two_runs_give_one_child_each_and_one_combined() {
        let src = "extern s16 D_80000100;\nextern s16 D_80000102;\nextern f32 D_80000200;\nextern f32 D_80000204;\nvoid f(void) {\n    h(D_80000100, D_80000102, D_80000200, D_80000204, &D_80000102);\n}\n";
        let out = texts(src);
        assert_eq!(out.len(), 3, "{out:?}");
        assert!(out[0].contains("extern s16 D_80000100[2];") && out[0].contains("&D_80000100[1]"), "{}", out[0]);
        assert!(out[1].contains("extern f32 D_80000200[2];") && out[1].contains("D_80000102"), "{}", out[1]);
        assert!(out[2].contains("h(D_80000100[0], D_80000100[1], D_80000200[0], D_80000200[1], &D_80000100[1]);"), "{}", out[2]);
    }
}
