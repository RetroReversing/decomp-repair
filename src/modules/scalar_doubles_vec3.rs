//! scalar_doubles_vec3: a frame of separate `f64` scalars that are really three-double vector records.
//!
//! ```text
//! f64 sp10;               Vec3d vec0;
//! s32 sp18;               ...
//! s32 sp1C;        ->     vec0.x = a;
//! f64 sp20;               vec0.y = 0.0;
//! sp18 = 0; sp1C = 0;     vec0.z = b;
//! ```
//!
//! m2c names every stack slot it sees as a scalar of its own. Consecutive doubles (`spN`, `spN+8`, `spN+0x10`, or
//! locals declared together as `ux, uy, uz`) are offered as records of three; a word pair between two doubles that the
//! code only zeroes or negates is the middle double. A record on the frame keeps its members together and written to
//! memory, which scalars do not (a bowling game's vector routines, SN GCC 2.8.1: 4714 with scalars, 0 with records).
//! Two edits m2c's drafts need beside it are applied where they fit: a word or float parameter that is never read and
//! sits between two doubles is dropped, and a call's result stored into a slot moves to a local of its own.
use super::{cs, RustRepairMeta};

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: "scalar_doubles_vec3",
    families: &["scalar_doubles_vec3"],
    needs: &["source", "name"],
    order: 121,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

const FAMILY: &str = "scalar_doubles_vec3";

type Text = Vec<char>;

fn is_ident(c: char) -> bool {
    c.is_ascii_alphanumeric() || c == '_'
}

/// Byte positions of the whole word `word` in `text` that are not a member name.
fn hits(text: &str, word: &str) -> Vec<usize> {
    let mut out = vec![];
    for (i, _) in text.match_indices(word) {
        let before = text[..i].chars().next_back();
        let after = text[i + word.len()..].chars().next();
        if before.is_some_and(is_ident) || after.is_some_and(is_ident) {
            continue;
        }
        let head = text[..i].trim_end();
        if (head.ends_with('.') && before != Some(' ')) || head.ends_with("->") {
            continue;
        }
        out.push(i);
    }
    out
}

fn replace_word(text: &str, word: &str, value: &str) -> String {
    let mut out = text.to_string();
    for i in hits(text, word).into_iter().rev() {
        out.replace_range(i..i + word.len(), value);
    }
    out
}

fn fresh(taken: &str, stem: &str) -> String {
    (0..).map(|k| format!("{stem}{k}")).find(|c| hits(taken, c).is_empty()).unwrap()
}

/// `T name;` on a line of its own (a trailing comment allowed): (type, name).
fn declaration(line: &str) -> Option<(&str, &str)> {
    let mut l = line.trim();
    if let Some(k) = l.find("/*") {
        l = l[..k].trim_end();
    }
    let l = l.strip_suffix(';')?;
    let (ty, name) = l.split_once(char::is_whitespace)?;
    let name = name.trim();
    (matches!(ty, "f64" | "double" | "s32" | "u32") && !name.is_empty() && name.chars().all(is_ident))
        .then_some((ty, name))
}

fn slot_offset(name: &str) -> Option<u32> {
    let h = name.strip_prefix("sp")?;
    if h.is_empty() || !h.chars().all(|c| c.is_ascii_digit() || ('A'..='F').contains(&c)) {
        return None;
    }
    u32::from_str_radix(h, 16).ok()
}

#[derive(Clone, Debug)]
enum Member {
    Double(String),
    Words(String, String),
}

/// The statements a word pair may appear in once it is one double. None: it is used another way.
fn lift_pair(body: &str, lo: &str, hi: &str, member: &str) -> Option<String> {
    let mut b = body.to_string();
    for w in [lo, hi] {
        for head in ["{ long long ", "{ s64 "] {
            while let Some(at) = b.find(head) {
                let Some(end) = b[at..].find('}').map(|e| at + e) else { break };
                if hits(&b[at..end], w).is_empty() {
                    break;
                }
                b.replace_range(at..=end, "");
            }
        }
    }
    let zero_lo = format!("{lo} = 0;");
    let zero_hi = format!("{hi} = 0;");
    if b.contains(&zero_lo) || b.contains(&zero_hi) {
        if b.matches(&zero_lo).count() != b.matches(&zero_hi).count() {
            return None;
        }
        b = b.replace(&zero_lo, &format!("{member} = 0.0;")).replace(&zero_hi, "");
    }
    for cast in ["M2C_BITWISE(f64, ", "(f64) "] {
        let tail = if cast.ends_with(", ") { ")" } else { "" };
        b = b.replace(&format!("{lo} = -{cast}{lo}{tail};"), &format!("{member} = -{member};"));
    }
    // The declarations are still there, one each.
    (hits(&b, lo).len() == 1 && hits(&b, hi).len() == 1).then_some(b)
}

/// Runs of members: by frame offset for `spN` names, else locals declared together as `px, py, pz`.
fn runs(body: &str) -> Vec<Vec<Member>> {
    let decls: Vec<Option<(&str, &str)>> = body.lines().map(declaration).collect();
    let mut slots: Vec<(u32, Member)> = vec![];
    let mut words: Vec<(u32, &str)> = vec![];
    for (ty, name) in decls.iter().flatten() {
        let Some(at) = slot_offset(name) else { continue };
        if matches!(*ty, "f64" | "double") {
            slots.push((at, Member::Double(name.to_string())));
        } else {
            words.push((at, name));
        }
    }
    for &(at, lo) in &words {
        if at % 8 != 0 {
            continue;
        }
        if let Some(&(_, hi)) = words.iter().find(|w| w.0 == at + 4) {
            if slots.iter().any(|s| s.0 + 8 == at || s.0 == at + 8) {
                slots.push((at, Member::Words(lo.to_string(), hi.to_string())));
            }
        }
    }
    slots.sort_by_key(|s| s.0);
    let mut out: Vec<Vec<Member>> = vec![];
    let mut last = None;
    for (at, m) in slots {
        if last.map(|l| l + 8) == Some(at) {
            out.last_mut().unwrap().push(m);
        } else {
            out.push(vec![m]);
        }
        last = Some(at);
    }
    let mut i = 0;
    while i + 2 < decls.len() {
        let named: Option<Vec<&str>> = (0..3)
            .map(|k| match decls[i + k] {
                Some(("f64" | "double", n)) if n.ends_with(['x', 'y', 'z'][k]) && slot_offset(n).is_none() => Some(n),
                _ => None,
            })
            .collect();
        match named {
            Some(n) if n.iter().all(|m| m[..m.len() - 1] == n[0][..n[0].len() - 1]) => {
                out.push(n.iter().map(|m| Member::Double(m.to_string())).collect());
                i += 3;
            }
            _ => i += 1,
        }
    }
    out.retain(|r| r.len() >= 3);
    out
}

/// A `typedef struct { f64 x, y, z; } Name;` already in the source or header.
fn vector_type(text: &str) -> Option<String> {
    let mut from = 0;
    while let Some(k) = text[from..].find("typedef struct") {
        let at = from + k;
        from = at + 14;
        let open = at + text[at..].find('{')?;
        let close = open + text[open..].find('}')?;
        let semi = close + text[close..].find(';')?;
        let flat: String = text[open + 1..close].split_whitespace().collect::<Vec<_>>().join(" ");
        if matches!(flat.as_str(), "f64 x; f64 y; f64 z;" | "f64 x, y, z;") {
            let name = text[close + 1..semi].trim();
            if !name.is_empty() && name.chars().all(is_ident) {
                return Some(name.to_string());
            }
        }
    }
    None
}

/// (start of `name(`, the `)` of its parameters, the body's braces).
fn definition(src: &str, name: &str) -> Option<(usize, usize, usize, usize)> {
    for at in hits(src, name) {
        let rest = &src[at + name.len()..];
        if !rest.trim_start().starts_with('(') {
            continue;
        }
        let close = at + src[at..].find(')')?;
        let after = src[close + 1..].trim_start();
        if !after.starts_with('{') {
            continue;
        }
        let brace = src.len() - after.len();
        let mut depth = 0i32;
        for (i, c) in src[brace..].char_indices() {
            if c == '{' {
                depth += 1;
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    return Some((at, close, brace, brace + i));
                }
            }
        }
    }
    None
}

/// The body with its runs cut into records from `skip` members in. Returns (body, records' names).
fn records(body: &str, all: &str, ty: &str, from_end: bool) -> Option<(String, Vec<String>)> {
    let mut b = body.to_string();
    let mut names = vec![];
    let mut taken = all.to_string();
    for run in runs(body) {
        let skip = if from_end { run.len() % 3 } else { 0 };
        for triple in run[skip..].chunks_exact(3) {
            let rec = fresh(&taken, "vec");
            let mut next = b.clone();
            let mut ok = true;
            for (m, field) in triple.iter().zip(["x", "y", "z"]) {
                if let Member::Words(lo, hi) = m {
                    match lift_pair(&next, lo, hi, &format!("{rec}.{field}")) {
                        Some(n) => next = n,
                        None => ok = false,
                    }
                }
            }
            if !ok {
                continue;
            }
            // Declarations first: the first member's line becomes the record's, the others go.
            let members: Vec<&String> = triple
                .iter()
                .flat_map(|m| match m {
                    Member::Double(n) => vec![n],
                    Member::Words(lo, hi) => vec![lo, hi],
                })
                .collect();
            let mut lines: Vec<String> = vec![];
            let mut declared = false;
            for line in next.split('\n') {
                match declaration(line) {
                    Some((_, n)) if members.iter().any(|m| *m == n) => {
                        if !declared {
                            let indent = &line[..line.len() - line.trim_start().len()];
                            lines.push(format!("{indent}{ty} {rec};"));
                            declared = true;
                        }
                    }
                    _ => lines.push(line.to_string()),
                }
            }
            next = lines.join("\n");
            for (m, field) in triple.iter().zip(["x", "y", "z"]) {
                if let Member::Double(n) = m {
                    next = replace_word(&next, n, &format!("{rec}.{field}"));
                }
            }
            b = next;
            taken.push(' ');
            taken.push_str(&rec);
            names.push(rec);
        }
    }
    (!names.is_empty()).then_some((b, names))
}

/// Drop a never-read word or float parameter that sits between two doubles.
fn drop_parameters(src: &str, name: &str) -> Option<String> {
    let (at, close, brace, end) = definition(src, name)?;
    let open = at + src[at..].find('(')?;
    let params: Vec<&str> = src[open + 1..close].split(',').map(str::trim).collect();
    let body = &src[brace..=end];
    let split = |p: &str| -> Option<(String, String)> {
        let (t, n) = p.rsplit_once(char::is_whitespace)?;
        Some((t.trim().to_string(), n.to_string()))
    };
    let double = |p: &str| split(p).is_some_and(|(t, _)| t == "f64" || t == "double");
    let first = params.iter().position(|p| double(p))?;
    let last = params.iter().rposition(|p| double(p))?;
    let kept: Vec<&str> = params
        .iter()
        .enumerate()
        .filter(|(i, p)| {
            let gap = *i > first
                && *i < last
                && split(p).is_some_and(|(t, n)| {
                    matches!(t.as_str(), "s32" | "u32" | "f32" | "int") && hits(body, &n).is_empty()
                });
            !gap
        })
        .map(|(_, p)| *p)
        .collect();
    if kept.len() == params.len() {
        return None;
    }
    let mut out = src.to_string();
    out.replace_range(open + 1..close, &kept.join(", "));
    Some(out.replace(&format!("{name}({});", params.join(", ")), &format!("{name}({});", kept.join(", "))))
}

/// A call's result stored into a record member, read back before the member is next written, goes to its own local.
fn split_call_results(body: &str, recs: &[String]) -> Option<String> {
    let mut b = body.to_string();
    let mut decls = String::new();
    for rec in recs {
        for field in ["x", "y", "z"] {
            let member = format!("{rec}.{field}");
            let head = format!("{member} = ");
            // The first assignment of a call to the member.
            let call = b.match_indices(&head).find_map(|(at, _)| {
                let semi = at + b[at..].find(';')?;
                let value = b[at + head.len()..semi].trim();
                let callee = value.chars().take_while(|c| is_ident(*c)).count();
                (callee > 0 && value[callee..].starts_with('(') && value.ends_with(')'))
                    .then(|| (at, semi, value.to_string()))
            });
            let Some((at, semi, value)) = call else { continue };
            let tail = &b[semi + 1..];
            // Up to the next statement that writes the member.
            let stop = tail
                .match_indices(&member)
                .find(|(i, _)| {
                    let after = tail[i + member.len()..].trim_start();
                    let op = after.trim_start_matches(['+', '-', '*', '/']);
                    op.starts_with('=') && !op.starts_with("==")
                })
                .map(|(i, _)| tail[..i].rfind([';', '{', '}']).map_or(0, |k| k + 1))
                .unwrap_or(tail.len());
            if !tail[..stop].contains(&member) {
                continue;
            }
            let local = fresh(&format!("{b}{decls}"), "result");
            let middle = tail[..stop].replace(&member, &local);
            let rest = tail[stop..].to_string();
            b = format!("{}{local} = {value};{middle}{rest}", &b[..at]);
            decls.push_str(&format!("\n    f64 {local};"));
        }
    }
    if decls.is_empty() {
        return None;
    }
    b.insert_str(1, &decls);
    Some(b)
}

/// `text` without the parentheses that wrap all of it.
fn unwrapped(text: &str) -> &str {
    let mut t = text.trim();
    while t.starts_with('(') && t.ends_with(')') {
        let mut depth = 0i32;
        let early = t[..t.len() - 1].chars().any(|c| {
            depth += i32::from(c == '(') - i32::from(c == ')');
            depth == 0
        });
        if early {
            break;
        }
        t = t[1..t.len() - 1].trim();
    }
    t
}

/// The two sides of the last `op` of `text` that is outside every parenthesis.
fn split_last<'a>(text: &'a str, op: &str) -> Option<(&'a str, &'a str)> {
    let mut depth = 0i32;
    let mut found = None;
    for (i, c) in text.char_indices() {
        depth += i32::from(c == '(') - i32::from(c == ')');
        if depth == 0 && text[i..].starts_with(op) {
            found = Some(i);
        }
    }
    found.map(|i| (&text[..i], &text[i + op.len()..]))
}

/// The `(u + p.f) * q.f` terms of a three-term dot product: (u, p.f, q.f) per axis.
fn dot_terms(expr: &str) -> Option<Vec<(String, String, String)>> {
    let (head, z) = split_last(unwrapped(expr), " + ")?;
    let (x, y) = split_last(unwrapped(head), " + ")?;
    [x, y, z]
        .iter()
        .zip(['x', 'y', 'z'])
        .map(|(term, axis)| {
            let (sum, q) = split_last(unwrapped(term), " * ")?;
            let (u, p) = split_last(unwrapped(sum), " + ")?;
            let member = |m: &str| m.trim().ends_with(&format!(".{axis}")) || m.trim().ends_with(&format!("->{axis}"));
            (member(p) && member(q)).then(|| (unwrapped(u).to_string(), p.trim().to_string(), q.trim().to_string()))
        })
        .collect()
}

/// A dot product over `vector expression + vector` is a vector m2c folded away: its stores are the call-free frame
/// slots it took for outgoing arguments. Declare it first and write it copy first, then compound add.
fn lift_dot_sum(body: &str, ty: &str, recs: &[String]) -> Option<String> {
    let mut at = 0;
    for line in body.split_inclusive('\n') {
        let found = line.trim().strip_suffix(';').and_then(|l| l.split_once(" = ")).and_then(|(to, e)| {
            dot_terms(e).map(|t| (to.to_string(), t))
        });
        let Some((to, terms)) = found else {
            at += line.len();
            continue;
        };
        let rec = fresh(body, "rel");
        let indent = &line[..line.len() - line.trim_start().len()];
        let mut new = String::new();
        for ((u, _, _), f) in terms.iter().zip(['x', 'y', 'z']) {
            new.push_str(&format!("{indent}{rec}.{f} = {u};\n"));
        }
        for ((_, p, _), f) in terms.iter().zip(['x', 'y', 'z']) {
            new.push_str(&format!("{indent}{rec}.{f} += {p};\n"));
        }
        let dot: Vec<String> = terms.iter().zip(['x', 'y', 'z']).map(|((_, _, q), f)| format!("({rec}.{f} * {q})")).collect();
        new.push_str(&format!("{indent}{to} = {};\n", dot.join(" + ")));
        let mut b = body.to_string();
        b.replace_range(at..at + line.len(), &new);
        let first = recs.iter().filter_map(|r| b.find(&format!("{ty} {r};"))).min()?;
        let start = b[..first].rfind('\n').map_or(0, |k| k + 1);
        b.insert_str(start, &format!("{}{ty} {rec};\n", &b[start..first].to_string()));
        return Some(b);
    }
    None
}

/// At most four children: each cut of the runs into records, with and without the two draft edits.
pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let src: String = source.iter().collect();
    let fname: String = name.iter().collect();
    let head: String = header.iter().collect();
    let Some((_, _, brace, end)) = definition(&src, &fname) else { return vec![] };
    let existing = vector_type(&format!("{head}\n{src}"));
    let ty = existing.clone().unwrap_or_else(|| {
        if hits(&src, "Vec3d").is_empty() { "Vec3d".to_string() } else { fresh(&src, "Vec3d_") }
    });
    let mut out: Vec<(Text, Text)> = vec![];
    for from_end in [false, true] {
        let Some((body, recs)) = records(&src[brace..=end], &src, &ty, from_end) else { continue };
        let build = |body: &str| {
            let mut child = format!("{}{}{}", &src[..brace], body, &src[end + 1..]);
            if existing.is_none() {
                let at = definition(&child, &fname).map_or(0, |d| child[..d.0].rfind('\n').map_or(0, |k| k + 1));
                child.insert_str(at, &format!("typedef struct {{ f64 x; f64 y; f64 z; }} {ty};\n\n"));
            }
            child
        };
        let plain = build(&body);
        let split = split_call_results(&body, &recs).unwrap_or_else(|| body.clone());
        let mut full = build(&lift_dot_sum(&split, &ty, &recs).unwrap_or(split));
        if let Some(d) = drop_parameters(&full, &fname) {
            full = d;
        }
        for child in [full, plain] {
            let child = cs(&child);
            if !out.iter().any(|(_, t)| *t == child) {
                out.push((cs(FAMILY), child));
            }
        }
    }
    out
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "scalar_doubles_vec3.variants" => {
            let h = text(a.get(2).copied().unwrap_or(""));
            let v = variants(&text(a[0]), &text(a[1]), &h);
            Some(list(&v, |(f, t)| tuple(&[s(f), s(t)])))
        }
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn texts(src: &str) -> Vec<String> {
        variants(&cs(src), &cs("move_it"), &cs("")).iter().map(|(_, t)| t.iter().collect()).collect()
    }

    #[test]
    fn slots_with_a_word_pair_become_one_record() {
        let src = "void move_it(f64 a, f32 unused, f64 b) {\n    f64 sp10;\n    s32 sp18;\n    s32 sp1C;\n    f64 sp20;\n\n    sp18 = 0;\n    sp1C = 0;\n    sp10 = a;\n    sp20 = b;\n    sp10 = length(sp10);\n    if (sp10 < sp20) {\n        sp18 = -M2C_BITWISE(f64, sp18);\n        sp10 = -sp10;\n    }\n    obj->sp10 = sp10;\n}\n";
        let t = texts(src);
        assert_eq!(t.len(), 2, "{t:?}");
        let c = &t[0];
        assert!(c.contains("typedef struct { f64 x; f64 y; f64 z; } Vec3d;\n\nvoid move_it(f64 a, f64 b) {"), "{c}");
        assert!(c.contains("Vec3d vec0;") && c.contains("vec0.y = 0.0;") && c.contains("vec0.y = -vec0.y;"), "{c}");
        assert!(c.contains("result0 = length(vec0.x);") && c.contains("if (result0 < vec0.z)"), "{c}");
        assert!(c.contains("vec0.x = -vec0.x;") && c.contains("obj->sp10 = vec0.x;"), "{c}");
        assert!(t[1].contains("vec0.x = length(vec0.x);"), "{}", t[1]);
    }

    #[test]
    fn locals_named_by_axis_become_records() {
        let src = "typedef struct { f64 x, y, z; } Vec;\nvoid move_it(Vec *o) {\n    f64 ux;\n    f64 uy;\n    f64 uz;\n\n    ux = o->x;\n    uy = o->y;\n    uz = o->z;\n    o->x = ux + uy + uz;\n}\n";
        let t = texts(src);
        assert_eq!(t.len(), 1, "{t:?}");
        assert!(t[0].contains("    Vec vec0;\n") && t[0].contains("o->x = vec0.x + vec0.y + vec0.z;"), "{}", t[0]);
    }

    #[test]
    fn folded_vector_of_a_dot_product_is_declared_first() {
        let src = "typedef struct { f64 x, y, z; } Vec3d;\nvoid move_it(Obj *o, Vec3d *v) {\n    f64 sp28;\n    f64 sp30;\n    f64 sp38;\n    f64 d;\n\n    d = (((((o->a * o->b) - o->c) + o->vel.x) * v->x) + ((o->d + o->vel.y) * v->y)) + ((o->e + o->vel.z) * v->z);\n    sp28 = d;\n    sp30 = d;\n    sp38 = d;\n}\n";
        let c = &texts(src)[0];
        assert!(c.contains("    Vec3d rel0;\n    Vec3d vec0;\n"), "{c}");
        assert!(c.contains("rel0.x = (o->a * o->b) - o->c;") && c.contains("rel0.z += o->vel.z;"), "{c}");
        assert!(c.contains("d = (rel0.x * v->x) + (rel0.y * v->y) + (rel0.z * v->z);"), "{c}");
    }

    #[test]
    fn nothing_without_three_together() {
        assert!(texts("void move_it(void) {\n    f64 sp0;\n    f64 sp8;\n    f64 sp20;\n    sp0 = sp8 + sp20;\n}\n").is_empty());
        assert!(texts("void f(void) {\n}\n").is_empty());
    }
}
