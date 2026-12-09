//! A pointer walked over a local (or global) array to an end address, `p = A; do { p->r = ..; p->a = ..; p++; } while
//! (p < A + N);` (or m2c's `p = A; loop: { ..; p++; } if (p < (A + ARRAY_COUNT(A))) { goto loop; }`), written as the
//! counted loop over the array, `for (i = 0; i < N; i++) { A[i].r = ..; A[i].a = ..; }`. One child per integer local
//! that is free to count (its next use after the loop sets it), and one with a counter of its own.
//!
//! Why (an N64 SN GCC 2.8.1 `-O2 -mfp64` 644-instruction particle trail, docs/learnings in decompdecomp): in the walk,
//! loop.c's stores through `p` at offsets 1, 2 and 3 are givs of the biv `p` that it combines and strength-reduces into
//! a second pointer (`addiu $v1, $sp, 0x33` and stores at -1, -2), the biv kept beside it for the `r` store and the end
//! test. With the index, `&A[i]` is one giv that is reduced to the pointer the target walks (`addiu $v1, $sp, 0x30`,
//! stores at 0..3), and `i` is eliminated into the end compare (`sltu $v0, $v1, $a1`); a goto loop has no loop notes,
//! so loop.c leaves the pool constants in the loop besides. 69 -> 48 differing rows in that function.
use super::csource::find;
use super::RustRepairMeta;

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "local_array_walk_index",
    families: &["local_array_walk_index"],
    needs: &["source", "name"],
    order: 1006,
    lanes: &["draft", "beam", "local"],
    archs: &[],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "local_array_walk_index";
const INTS: &[&str] = &["s32", "u32", "int", "unsigned", "s16", "u16", "s8", "u8", "long"];
const FRESH: &[&str] = &["i", "j", "k", "n", "idx", "walk_i"];
type S = Vec<char>;

fn ident_char(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

fn is_ident(s: &str) -> bool {
    !s.is_empty() && !s.starts_with(|c: char| c.is_ascii_digit()) && s.chars().all(ident_char)
}

fn compact(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).collect()
}

/// `s` without parentheses that wrap the whole of it.
fn unparen(mut s: &str) -> &str {
    while s.starts_with('(') && s.ends_with(')') {
        let inner = &s[1..s.len() - 1];
        let mut depth = 0i32;
        let ok = inner.chars().all(|c| {
            depth += (c == '(') as i32 - (c == ')') as i32;
            depth >= 0
        });
        if !ok || depth != 0 {
            break;
        }
        s = inner;
    }
    s
}

/// The array and the count of an end address: `A+N`, `(A+ARRAY_COUNT(A))`, `&A[N]`.
fn end_address(e: &str) -> Option<(String, String)> {
    let e = unparen(e);
    if let Some(r) = e.strip_prefix('&') {
        let (a, n) = r.strip_suffix(']')?.split_once('[')?;
        return (is_ident(a) && !n.is_empty()).then(|| (a.to_string(), n.to_string()));
    }
    let (a, n) = e.split_once('+')?;
    let (a, n) = (unparen(a), unparen(n));
    if !is_ident(a) {
        return None;
    }
    let n = if let Some(inner) = n.strip_prefix("ARRAY_COUNT(").and_then(|r| r.strip_suffix(')')) {
        if unparen(inner) != a {
            return None;
        }
        n.to_string()
    } else if n.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        n.to_string()
    } else {
        return None;
    };
    Some((a.to_string(), n))
}

fn words(line: &[char], w: &[char]) -> Vec<usize> {
    let mut out = vec![];
    let mut i = 0;
    while i + w.len() <= line.len() {
        if line[i..i + w.len()] == *w && (i == 0 || !ident_char(line[i - 1]))
            && line.get(i + w.len()).is_none_or(|&c| !ident_char(c))
        {
            out.push(i);
            i += w.len();
        } else {
            i += 1;
        }
    }
    out
}

/// `body` with `p->` as `A[i].` and `*p` as `A[i]`; None when `p` is used any other way.
fn rewrite(body: &[char], p: &[char], a: &str, i: &str) -> Option<S> {
    let mut out = vec![];
    let mut last = 0;
    for at in words(body, p) {
        let after = at + p.len();
        let mut k = after;
        while k < body.len() && body[k].is_whitespace() {
            k += 1;
        }
        let before = body[..at].iter().rev().find(|c| !c.is_whitespace()).copied();
        if body.get(k) == Some(&'-') && body.get(k + 1) == Some(&'>') {
            out.extend_from_slice(&body[last..at]);
            out.extend(format!("{a}[{i}].").chars());
            last = k + 2;
        } else if before == Some('*') {
            let star = body[..at].iter().rposition(|&c| c == '*')?;
            // a dereference, not a product: what precedes the `*` is not a value
            let prev = body[..star].iter().rev().find(|c| !c.is_whitespace()).copied();
            if prev.is_some_and(|c| ident_char(c) || c == ')' || c == ']') {
                return None;
            }
            out.extend_from_slice(&body[last..star]);
            out.extend(format!("{a}[{i}]").chars());
            last = after;
        } else {
            return None;
        }
    }
    out.extend_from_slice(&body[last..]);
    Some(out)
}

struct Line {
    start: usize,
    end: usize,
    text: String,
    canon: String,
}

fn indent(s: &str) -> String {
    s.chars().take_while(|c| *c == ' ' || *c == '\t').collect()
}

pub fn variants(source: &[char], name: &[char]) -> Vec<(S, S)> {
    let Some((lo, hi)) = find(source, name) else { return vec![] };
    let hi = hi.min(source.len());
    let Some(open) = (lo..hi).find(|&i| source[i] == '{') else { return vec![] };
    let mut lines = vec![];
    let mut s = open + 1;
    for i in open + 1..hi {
        if source[i] == '\n' {
            let text: String = source[s..i].iter().collect();
            lines.push(Line { start: s, end: i + 1, canon: compact(&text), text });
            s = i + 1;
        }
    }
    let filled: Vec<usize> = (0..lines.len()).filter(|&k| !lines[k].canon.is_empty()).collect();
    let decls: Vec<(String, String)> = lines
        .iter()
        .filter_map(|l| {
            let t = l.text.trim().strip_suffix(';')?;
            let mut parts = t.split_whitespace();
            let ty = parts.next()?;
            let v = parts.next()?;
            (parts.next().is_none() && is_ident(v)).then(|| (ty.to_string(), v.to_string()))
        })
        .collect();
    let mut out: Vec<(S, S)> = vec![];
    for (fi, &n) in filled.iter().enumerate() {
        // `p = A;` or `p = &A[0];`
        let c = &lines[n].canon;
        let Some((p, rhs)) = c.strip_suffix(';').and_then(|c| c.split_once('=')) else { continue };
        if !is_ident(p) {
            continue;
        }
        let base = rhs.strip_prefix('&').and_then(|r| r.strip_suffix("[0]")).unwrap_or(rhs);
        if !is_ident(base) {
            continue;
        }
        // the loop: `do {` .. `} while (p < END);`, or `label:` `{` .. `}` `if (p < END)` `{` `goto label;` `}`
        let next = |k: usize| filled.get(fi + k).map(|&m| lines[m].canon.as_str()).unwrap_or("");
        let (_head, body_from, close) = if next(1) == "do{" {
            (1, fi + 2, None::<String>)
        } else if next(1) == "do" && next(2) == "{" {
            (2, fi + 3, None)
        } else if next(1).ends_with(':') && is_ident(next(1).trim_end_matches(':')) && next(2) == "{" {
            (2, fi + 3, Some(next(1).trim_end_matches(':').to_string()))
        } else {
            continue;
        };
        // the body: up to the `}` that closes the `{` at depth 0
        let mut depth = 1i32;
        let mut end = None;
        for k in body_from..filled.len() {
            let t = &lines[filled[k]].canon;
            for ch in t.chars() {
                depth += (ch == '{') as i32 - (ch == '}') as i32;
            }
            if depth == 0 {
                end = Some(k);
                break;
            }
        }
        let Some(end) = end else { continue };
        let endc = &lines[filled[end]].canon;
        let (cond, last) = if close.is_none() {
            let Some(cond) = endc.strip_prefix("}while(").and_then(|r| r.strip_suffix(");")) else { continue };
            (cond.to_string(), end)
        } else {
            if endc != "}" {
                continue;
            }
            let label = close.as_ref().unwrap();
            let Some(cond) = filled.get(end + 1).and_then(|&m| lines[m].canon.strip_prefix("if(")).and_then(|r| r.strip_suffix(')')) else { continue };
            let goto = format!("goto{label};");
            let rest: Vec<&str> = (end + 2..(end + 5).min(filled.len())).map(|k| lines[filled[k]].canon.as_str()).collect();
            if rest.len() < 3 || rest[0] != "{" || rest[1] != goto || rest[2] != "}" {
                continue;
            }
            // the label is used by that goto only
            if lines.iter().map(|l| l.canon.matches(&goto).count()).sum::<usize>() != 1 {
                continue;
            }
            (cond.to_string(), end + 4)
        };
        let cond = unparen(&cond);
        let Some(rest) = cond.strip_prefix(&format!("{p}<")) else { continue };
        let Some((array, count)) = end_address(rest) else { continue };
        if array != base {
            continue;
        }
        // the step `p++;` is the body's last statement
        let step = filled[end - 1];
        if ![format!("{p}++;"), format!("++{p};"), format!("{p}+=1;")].contains(&lines[step].canon) {
            continue;
        }
        let body_lines = &filled[body_from..end - 1];
        if body_lines.is_empty() {
            continue;
        }
        let (bs, be) = (lines[body_lines[0]].start, lines[step].start);
        let body = &source[bs..be];
        // `p` named nowhere after the loop (it is dead)
        let after_at = lines[filled[last]].end;
        let pw: Vec<char> = p.chars().collect();
        if !words(&source[after_at..hi], &pw).is_empty() {
            continue;
        }
        // counters: integer locals whose next use after the loop sets them and that the body does not name, then fresh
        let mut counters: Vec<(String, bool)> = vec![];
        for (ty, v) in &decls {
            if !INTS.contains(&ty.as_str()) || v == p {
                continue;
            }
            let vw: Vec<char> = v.chars().collect();
            if !words(body, &vw).is_empty() {
                continue;
            }
            let later = &source[after_at..hi];
            let free = match words(later, &vw).first() {
                None => true,
                Some(&at) => {
                    let rest: String = later[at + vw.len()..].iter().take(4).collect();
                    let rest = rest.trim_start();
                    rest.starts_with('=') && !rest.starts_with("==")
                }
            };
            if free {
                counters.push((v.clone(), false));
            }
        }
        if let Some(f) = FRESH.iter().find(|f| words(source, &f.chars().collect::<Vec<_>>()).is_empty()) {
            counters.push((f.to_string(), true));
        }
        let ind = indent(&lines[n].text);
        for (i, fresh) in counters {
            let Some(new_body) = rewrite(body, &pw, &array, &i) else { break };
            let mut t: S = source[..lines[n].start].to_vec();
            if fresh {
                t.extend(format!("{ind}{{\n{ind}s32 {i};\n").chars());
            }
            t.extend(format!("{ind}for ({i} = 0; {i} < {count}; {i}++)\n{ind}{{\n").chars());
            t.extend(new_body);
            t.extend(format!("{ind}}}\n").chars());
            if fresh {
                t.extend(format!("{ind}}}\n").chars());
            }
            t.extend_from_slice(&source[after_at..]);
            if t != source && !out.iter().any(|(_, o)| *o == t) {
                out.push((FAMILY.chars().collect(), t));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "local_array_walk_index.variants" => {
            let v = variants(&text(a[0]), &text(a[1]));
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::cs;
    use super::*;

    const DO: &str = "void f(P *p) {
  Color colors[4];
  u32 alpha;
  Color *color;
  u32 i;
  color = colors;
  do
  {
    color->r = color->g = color->b = (u32) (p->a / p->b * 255.0f);
    color->a = ((u8 *) &alpha)[3];
    color++;
  } while (color < &colors[4]);
  for (i = 0; i < 3; i++) g(i);
  g(colors[0].r);
}
";

    const GOTO: &str = "void f(P *p) {
  Color colors[4];
  u32 alpha;
  Color *color;
  color = colors;
  loop_0:
  {
    color->r = (color->g = (color->b = (u32) (p->a * 255.0f)));
    color->a = ((u8 *) (&alpha))[3];
    color++;
  }

  if (color < (colors + ARRAY_COUNT(colors)))
  {
    goto loop_0;
  }
  g(colors[0].r);
}
";

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("f")).into_iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn do_while_walk_as_the_counted_loop() {
        let out = texts(DO);
        assert_eq!(out.len(), 2, "{out:?}");
        assert!(out[0].contains("  for (i = 0; i < 4; i++)\n  {\n    colors[i].r = colors[i].g = colors[i].b = (u32) (p->a / p->b * 255.0f);\n    colors[i].a = ((u8 *) &alpha)[3];\n  }\n  for (i = 0;"), "{}", out[0]);
        assert!(!out[0].contains("color++"), "{}", out[0]);
        assert!(out[1].contains("  {\n  s32 j;\n  for (j = 0; j < 4; j++)\n"), "{}", out[1]);
    }

    #[test]
    fn goto_walk_as_the_counted_loop() {
        let out = texts(GOTO);
        assert_eq!(out.len(), 1, "{out:?}");
        assert!(out[0].contains("  for (i = 0; i < ARRAY_COUNT(colors); i++)\n  {\n    colors[i].r = (colors[i].g = (colors[i].b = (u32) (p->a * 255.0f)));\n"), "{}", out[0]);
        assert!(!out[0].contains("goto"), "{}", out[0]);
        assert!(!out[0].contains("loop_0"), "{}", out[0]);
    }

    #[test]
    fn keeps_a_walk_whose_pointer_is_read_after() {
        let src = DO.replace("  g(colors[0].r);\n", "  g(color->r);\n");
        assert!(texts(&src).is_empty());
    }

    #[test]
    fn keeps_a_live_counter() {
        let src = DO.replace("  for (i = 0; i < 3; i++) g(i);\n", "  g(i);\n").replace("  u32 i;\n", "  u32 i = 2;\n");
        let out = texts(&src);
        assert!(out.iter().all(|t| !t.contains("for (i = 0; i < 4")), "{out:?}");
    }
}
