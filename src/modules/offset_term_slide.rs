//! A sum with a constant-offset term (`s3 = Y + (d * 4 - 0x3E10) - h - s3;`) written with that term staged in a local
//! of its own first (`t = d * 4 - 0x3E10; s3 = Y + t - h - s3;`), alone and with the statement after it slid down past
//! the next one to three statements (into a bare `{` block that opens there too).
//!
//! fold-const.c reassociates a constant out of a sum (`Y + (d*4 - K)` becomes `(Y - K) + d*4`), so the target's
//! `addiu rd, rs, -K` after the multiply can't come from the one expression; a separate local keeps the term whole, and
//! the subtraction lands where the target has it. An N64 camera routine (SN64 gcc 2.7.2 `-O2`, 774 instructions) went
//! from 1540 to 1760 with only the term staged: the shift that used the sum (`s3 = (s3 - cam->y) >> 5;`) now came
//! straight after, and sched.c put its loads ahead of the next statement's table lookup. Slid one statement down, past
//! that lookup, it was 970. Neither alone is better than the base, so each staging is offered with every slide.
//!
//! `constant_term_stage` stages `a - (e - K)` alone; this one takes a bracket anywhere in a longer sum, and slides.
//!
//! The term may also sit in kmc_expr_shape_repairs' two-local scaffold
//! (`{ s32 __add_b = B; s32 __add_a = A; d = __add_b + __add_a; }`), which this reads as `d = A + B;`.
//!
//! The rewrite is exact C: the staged term is computed into a fresh `s32` from the same operands, right before the
//! statement, and a statement only slides past plain local assignments that neither read nor write what it reads or
//! writes, and past a block's opening and declarations that don't shadow its names.
use super::local_line_scan::{declaration, finish, indent, is_ident, mentions_any, names, simple_assign, wrapped, Body, GONE};
use super::{cs, RustRepairMeta};

const FAMILY: &str = "offset_term_slide";
const LIMIT: usize = 16;
const SLIDE: usize = 3;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name"],
    order: 183,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

type Text = Vec<char>;

/// The top-level terms of a sum: `[(sign, term)]` with `sign` `'+'` for the first. `None` for an unbalanced text.
fn terms(e: &str) -> Option<Vec<(char, String)>> {
    let b: Vec<char> = e.chars().collect();
    let mut out = vec![];
    let (mut depth, mut start, mut sign) = (0i32, 0usize, '+');
    let mut prev = ' ';
    for i in 0..b.len() {
        let c = b[i];
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            '+' | '-' if depth == 0 => {
                let next = b.get(i + 1).copied().unwrap_or(' ');
                let binary = prev.is_ascii_alphanumeric() || prev == '_' || prev == ')' || prev == ']';
                if binary && next != '>' && next != c && !(i > 0 && b[i - 1] == c) {
                    out.push((sign, b[start..i].iter().collect::<String>().trim().to_string()));
                    sign = c;
                    start = i + 1;
                }
            }
            _ => {}
        }
        if depth < 0 {
            return None;
        }
        if !c.is_whitespace() {
            prev = c;
        }
    }
    if depth != 0 {
        return None;
    }
    out.push((sign, b[start..].iter().collect::<String>().trim().to_string()));
    out.iter().all(|(_, t)| !t.is_empty()).then_some(out)
}

fn constant(t: &str) -> bool {
    let t = t.trim().trim_end_matches(|c| c == 'u' || c == 'U' || c == 'l' || c == 'L');
    if let Some(h) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        return !h.is_empty() && h.chars().all(|c| c.is_ascii_hexdigit());
    }
    !t.is_empty() && t.chars().all(|c| c.is_ascii_digit())
}

/// `(x op K)` with a top-level `+`/`-` and a constant term, and something that is not a constant beside it: the text
/// inside the parentheses.
fn offset_term(t: &str) -> Option<String> {
    if !wrapped(t) {
        return None;
    }
    let inner = t[1..t.len() - 1].trim();
    let parts = terms(inner)?;
    (parts.len() >= 2 && parts[1..].iter().any(|(_, p)| constant(p)) && parts.iter().any(|(_, p)| !constant(p)))
        .then(|| inner.to_string())
}

/// kmc_expr_shape_repairs' scaffold on one line: `(destination, A + B)`.
fn scaffold(line: &str) -> Option<(String, String)> {
    let t = line.trim();
    let inner = t.strip_prefix('{')?.strip_suffix('}')?.trim();
    let parts: Vec<&str> = inner.split(';').map(str::trim).filter(|p| !p.is_empty()).collect();
    if parts.len() != 3 {
        return None;
    }
    let mut values = std::collections::HashMap::new();
    for p in &parts[..2] {
        let rest = p.strip_prefix("s32")?.trim_start();
        let (n, v) = rest.split_once('=')?;
        values.insert(n.trim().to_string(), v.trim().to_string());
    }
    let (dst, sum) = parts[2].split_once('=')?;
    let dst = dst.trim();
    let sum: Vec<&str> = sum.split('+').map(str::trim).collect();
    if !is_ident(dst) || sum.len() != 2 || !values.contains_key(sum[0]) || !values.contains_key(sum[1]) {
        return None;
    }
    let (first, second) = (&values["__add_a"], &values["__add_b"]);
    if !values.contains_key("__add_a") || !values.contains_key("__add_b") {
        return None;
    }
    // `__add_b + __add_a`: `A + B` reads the same, `B` joined on with its own signs
    let rest = terms(second)?;
    let mut sum = first.clone();
    for (i, (sign, t)) in rest.iter().enumerate() {
        if i == 0 {
            sum.push_str(&format!(" + {t}"));
        } else {
            sum.push_str(&format!(" {sign} {t}"));
        }
    }
    Some((dst.to_string(), sum))
}

fn join_terms(parts: &[(char, String)]) -> String {
    let mut s = String::new();
    for (i, (sign, t)) in parts.iter().enumerate() {
        if i == 0 {
            if *sign == '-' {
                s.push('-');
            }
            s.push_str(t);
        } else {
            s.push_str(&format!(" {sign} {t}"));
        }
    }
    s
}

/// The lines after `at` the statement on `at` may be moved below (each with the indentation to use), at most `SLIDE`.
fn slides(b: &Body, lines: &[String], at: usize) -> Vec<(usize, String)> {
    let Some((lhs, rhs)) = simple_assign(&lines[at]) else { return vec![] };
    let mut theirs = names(&rhs);
    theirs.push(lhs.clone());
    let mut out = vec![];
    let mut l = at + 1;
    let mut opened = false;
    while l < b.last && out.len() < SLIDE {
        let line = &lines[l];
        let t = line.trim();
        if t.is_empty() || line == GONE {
            l += 1;
            continue;
        }
        if t == "{" && !opened {
            opened = true;
            l += 1;
            continue;
        }
        if let Some(ds) = declaration(line) {
            if !opened || ds.iter().any(|(_, n)| theirs.contains(n)) {
                break;
            }
            l += 1;
            continue;
        }
        let Some((plhs, prhs)) = simple_assign(line) else { break };
        if theirs.contains(&plhs) || mentions_any(&prhs, &lhs) || !b.locals.iter().any(|v| v.name == plhs) {
            break;
        }
        out.push((l, indent(line)));
        l += 1;
    }
    out
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let Some(b) = Body::new(&src, &fname) else { return vec![] };
    // where a new top-level local is declared: after the last declaration of the body's first block
    let Some(decl_end) = (b.first..b.last).take_while(|&l| b.decl_lines[l] || b.lines[l].trim().is_empty()).filter(|&l| b.decl_lines[l]).last()
    else {
        return vec![];
    };
    let mut out: Vec<(Text, Text)> = vec![];
    let mut seen: Vec<String> = vec![];
    for l in decl_end + 1..b.last {
        let line = &b.lines[l];
        let (dst, sum) = match scaffold(line).or_else(|| simple_assign(line)) {
            Some(x) => x,
            None => continue,
        };
        let Some(parts) = terms(&sum) else { continue };
        if parts.len() < 2 {
            continue;
        }
        let ind = indent(line);
        let local = b.fresh("term");
        for (k, (_, t)) in parts.iter().enumerate() {
            let Some(inner) = offset_term(t) else { continue };
            let mut staged = parts.clone();
            staged[k].1 = local.clone();
            let mut lines = b.lines.clone();
            lines[l] = format!("{ind}{dst} = {};", join_terms(&staged));
            let stage = format!("{ind}{local} = {inner};");
            let decl = format!("{}s32 {local};", indent(&b.lines[decl_end]));
            let mut children = vec![];
            // staged where it was
            let mut plain = lines.clone();
            plain[l] = format!("{stage}\n{}", lines[l]);
            children.push(plain);
            // and with the next statement slid down
            if let Some(next) = (l + 1..b.last).find(|&n| !lines[n].trim().is_empty() && lines[n] != GONE) {
                for (after, ind2) in slides(&b, &lines, next) {
                    let mut moved = lines.clone();
                    moved[l] = format!("{stage}\n{}", lines[l]);
                    let text = format!("{ind2}{}", lines[next].trim());
                    moved[next] = GONE.to_string();
                    moved[after] = format!("{}\n{text}", lines[after]);
                    children.push(moved);
                }
            }
            for mut c in children {
                c[decl_end] = format!("{}\n{decl}", c[decl_end]);
                let child = finish(&c);
                if child != src && !seen.contains(&child) && out.len() < LIMIT {
                    seen.push(child.clone());
                    out.push((cs(FAMILY), cs(&child)));
                }
            }
        }
        // the scaffold read back as the plain sum
        if scaffold(line).is_some() && out.len() < LIMIT {
            let mut lines = b.lines.clone();
            lines[l] = format!("{ind}{dst} = {sum};");
            let child = finish(&lines);
            if !seen.contains(&child) {
                seen.push(child.clone());
                out.push((cs(FAMILY), cs(&child)));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "offset_term_slide.variants" if args.len() == 2 => {
            let children = variants(&text(args[0]), &text(args[1]));
            Some(list(&children, |(family, child)| tuple(&[s(family), s(child)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, c)| c.into_iter().collect()).collect()
    }

    const HEIGHT: &str = concat!(
        "typedef struct { s32 x, y, z; s16 dist, height; } C;\n",
        "extern s32 Y0[2];\n",
        "extern s32 X0;\n",
        "s32 g(s32, s32);\n",
        "s32 f(C *cam, s32 s3) {\n",
        "    s32 lx;\n",
        "\n",
        "    { s32 __add_b = (cam->dist * 4 - 0x3E10) - cam->height - s3; s32 __add_a = Y0[0]; s3 = __add_b + __add_a; }\n",
        "    s3 = (s3 - cam->y) >> 5;\n",
        "    {\n",
        "        s32 t;\n",
        "        t = X0 + cam->x;\n",
        "        lx = (t - s3) >> 5;\n",
        "    }\n",
        "    return g(lx, s3);\n",
        "}\n",
    );

    #[test]
    fn stages_the_term_and_slides_the_next_statement_into_the_block() {
        let out = run(HEIGHT);
        let want = concat!(
            "    term = cam->dist * 4 - 0x3E10;\n",
            "    s3 = Y0[0] + term - cam->height - s3;\n",
            "    {\n",
            "        s32 t;\n",
            "        t = X0 + cam->x;\n",
            "        s3 = (s3 - cam->y) >> 5;\n",
            "        lx = (t - s3) >> 5;\n",
        );
        assert!(out.iter().any(|c| c.contains(want) && c.contains("    s32 lx;\n    s32 term;\n")), "{}", out.join("\n-----\n"));
        assert!(out.iter().any(|c| c.contains("    s3 = Y0[0] + (cam->dist * 4 - 0x3E10) - cam->height - s3;\n")));
        // never past a statement that reads what it writes
        assert!(out.iter().all(|c| !c.contains("lx = (t - s3) >> 5;\n        s3 = (s3 - cam->y) >> 5;")));
    }

    #[test]
    fn splits_sums_only_at_binary_operators() {
        assert_eq!(terms("a - -b + c->d").unwrap(), vec![('+', "a".to_string()), ('-', "-b".to_string()), ('+', "c->d".to_string())]);
        assert_eq!(offset_term("(d * 4 - 0x3E10)"), Some("d * 4 - 0x3E10".to_string()));
        assert_eq!(offset_term("(1 + 2)"), None);
        assert_eq!(offset_term("(a - b)"), None);
    }
}
