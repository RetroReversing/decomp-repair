//! message_frame_drafts.py: stack requests whose result is written by a message recipient (osCreateMesgQueue /
//! osSendMesg / osRecvMesg frames). `evidence` and `rewrite` answer `Err(())` ("keep the Python") only where Python
//! raises: an unreadable or over-128-bit number in the target's assembly, or a request statement naming a field this
//! shape has no label for.
use super::integer_repair_support::{integer, view, IDENT, NUMBER};
use super::pattern_repairs::close;
use super::wave3_m_util::{fullmatch, strip};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type R<T> = Result<T, ()>;
const MAKE: &str = "osCreateMesgQueue";
const SEND: &str = "osSendMesg";
const RECEIVE: &str = "osRecvMesg";
const P: &str = "__repair_message_";

/// What `evidence` binds: (queue, buffer, request, extended, mailbox, ready).
pub type Evidence = (i128, i128, i128, bool, Text, Text);

fn words(t: &[char]) -> Vec<Text> {
    t.split(|&c| py_isspace(c)).filter(|p| !p.is_empty()).map(|p| p.to_vec()).collect()
}
fn norm(t: &[char]) -> Text {
    words(t).join(&' ')
}
fn fm(pattern: &str, t: &[char]) -> Option<Vec<Option<usize>>> {
    fullmatch(&[&cs(pattern)], 0, t)
}
fn gr<'a>(t: &'a [char], m: &[Option<usize>], k: usize) -> &'a [char] {
    &t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()]
}
fn num(t: &[char]) -> R<i128> {
    integer(t).ok_or(())
}
fn starts(t: &[char], p: &str) -> bool {
    t.starts_with(&cs(p))
}

/// `evidence(lines)`.
pub fn evidence(raw: &[Text]) -> R<Option<Evidence>> {
    let lines: Vec<Text> = raw
        .iter()
        .filter(|l| l.last() != Some(&':') && !starts(l, "glabel ") && !starts(l, "endlabel "))
        .map(|l| norm(l))
        .collect();
    let sites: Vec<usize> = (0..lines.len()).filter(|&i| starts(&lines[i], "jal ") || starts(&lines[i], "jalr ")).collect();
    let want: Vec<Text> = [MAKE, SEND, RECEIVE].iter().map(|n| cs(&format!("jal {n}"))).collect();
    if sites.iter().map(|&i| lines[i].clone()).collect::<Vec<_>>() != want {
        return Ok(None);
    }
    let (create, send, recv) = (sites[0], sites[1], sites[2]);
    let join = |a: &[Text]| -> Text { a.join(&'\n') };
    let head = join(&lines[..2.min(lines.len())]);
    let Some(guard) = fm(&format!(r"lui \$v0, %hi\(({IDENT})\)\nlw \$v0, %lo\(\1\)\(\$v0\)"), &head) else { return Ok(None) };
    if create < 2 || recv + 2 >= lines.len() {
        return Ok(None);
    }
    let ready = gr(&head, &guard, 1).to_vec();
    let queue = fm(&format!(r"addiu \$a0, \$sp, ({NUMBER})"), &lines[create - 2]);
    let buffer = fm(&format!(r"addiu \$a1, \$sp, ({NUMBER})"), &lines[create - 1]);
    let result = fm(&format!(r"lw \$v0, ({NUMBER})\(\$sp\)"), &lines[recv + 2]);
    let between = join(&lines[(create + 2).min(send)..send]);
    let route = super::pattern_repairs::re(&format!(
        r"lui \$a0, %hi\(({IDENT})\)\naddiu \$a0, \$a0, %lo\(\1\)\naddiu \$a1, \$sp, ({NUMBER})\naddiu \$a2, \$zero, (?:1|0x1)\n"
    ))
    .search(&between, 0);
    let (Some(queue), Some(buffer), Some(result), Some(route)) = (queue, buffer, result, route) else { return Ok(None) };
    for i in [create, recv] {
        if fm(r"addiu \$a2, \$zero, (?:1|0x1)", &lines[i + 1]).is_none() {
            return Ok(None);
        }
    }
    let q = num(gr(&lines[create - 2], &queue, 1))?;
    let b = num(gr(&lines[create - 1], &buffer, 1))?;
    let ret = num(gr(&lines[recv + 2], &result, 1))?;
    let mailbox = gr(&between, &route, 1).to_vec();
    let request = num(gr(&between, &route, 2))?;
    let Some(saved) = fm(&format!(r"sw (\$s[0-7]), ({NUMBER})\(\$sp\)"), &lines[send + 1]) else { return Ok(None) };
    if num(gr(&lines[send + 1], &saved, 2))? != request + 4 {
        return Ok(None);
    }
    let reg: String = escape(gr(&lines[send + 1], &saved, 1)).iter().collect();
    if recv != send + 4
        || fm(&format!(r"(?:move \$a0, {reg}|addu \$a0, {reg}, \$zero)"), &lines[send + 2]).is_none()
        || ![cs("move $a1, $zero"), cs("addu $a1, $zero, $zero")].contains(&lines[send + 3])
    {
        return Ok(None);
    }
    let mut any = false;
    for line in &lines[(create + 2).min(send)..send] {
        if fm(&format!(r"addiu {reg}, \$sp, ({NUMBER})"), line).is_some() {
            let last = line.rsplit(|&c| c == ' ').next().unwrap();
            if num(last)? == q {
                any = true;
                break;
            }
        }
    }
    if !any {
        return Ok(None);
    }
    let mut stores: Vec<(String, i128)> = vec![];
    for line in &lines[(create + 2).min(send)..send] {
        if let Some(m) = fm(&format!(r"(sb|sh|sw) (\$\w+), ({NUMBER})\(\$sp\)"), line) {
            stores.push((gr(line, &m, 1).iter().collect(), num(gr(line, &m, 3))?));
        }
    }
    let small = q + 24 == request && request + 16 == b;
    let extended = request + 24 == q && q + 24 == b;
    let mut expected: Vec<(String, i128)> = vec![("sh".into(), request), ("sw".into(), request + 8)];
    if extended {
        for e in [("sb".to_string(), request + 16), ("sh".to_string(), request + 18)] {
            if !expected.contains(&e) {
                expected.push(e);
            }
        }
    }
    let mut set: Vec<(String, i128)> = vec![];
    for s in &stores {
        if !set.contains(s) {
            set.push(s.clone());
        }
    }
    let mut a = set.clone();
    a.sort();
    let mut e = expected.clone();
    e.sort();
    let lowest = q.min(b).min(request);
    if !(small || extended)
        || request + 12 != ret
        || expected.len() != stores.len()
        || a != e
        || lowest < 16
        || [q, b, request].iter().any(|&x| x % 4 != 0 || x > 96)
    {
        return Ok(None);
    }
    let branch = if extended { "bnez" } else { "beqz" };
    let pat = format!(r"{branch} \$v0, \S+");
    if create - 2 <= 2 || !lines[2..create - 2].iter().any(|l| fm(&pat, l).is_some()) {
        return Ok(None);
    }
    Ok(Some((q, b, request, extended, mailbox, ready)))
}

fn hexs(v: i128) -> String {
    if v < 0 { format!("-{:X}", -v) } else { format!("{v:X}") }
}

/// `rewrite(source, name, context, lines)`.
pub fn rewrite(source: &[char], name: &[char], context: &[char], raw: &[Text]) -> R<Option<Text>> {
    let Some((q, b, request, extended, mailbox, ready)) = evidence(raw)? else { return Ok(None) };
    let mut both = source.to_vec();
    both.extend_from_slice(context);
    if super::pattern_repairs::contains(&both, P) {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let sp = |o: i128| format!("sp{}", hexs(o));
    let (queue, buffer, command, back, data, result, flag, extra) =
        (sp(q), sp(b), sp(request), sp(request + 4), sp(request + 8), sp(request + 12), sp(request + 16), sp(request + 18));
    let n: String = escape(name).iter().collect();
    let before = &part.clean[..part.opening];
    let Some(signature) = super::pattern_repairs::re(&format!(r"\bs32\s+{n}\(([^()]*)\)\s*$")).search(before, 0) else { return Ok(None) };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|&e| e != 0) else { return Ok(None) };
    let params = before[signature[2].unwrap()..signature[3].unwrap()].to_vec();
    let args_pat = if extended { format!(r"s8 ({IDENT}), s32 ({IDENT}), s16 ({IDENT})") } else { format!(r"s32 ({IDENT})") };
    let args = fm(&args_pat, &params);
    let arg = |k: usize| -> String { args.as_ref().map_or("0".into(), |m| gr(&params, m, k).iter().collect()) };
    if args.is_none() && (!extended || params != cs("void")) {
        return Ok(None);
    }
    let statements: Text = norm(&part.clean[part.opening + 1..end - 1]);
    let (declarations, prefix, tail);
    let ready_s: String = ready.iter().collect();
    let mailbox_s: String = mailbox.iter().collect();
    if extended {
        declarations = format!("s16 {command}; M2C_UNK *{back}; s32 {data}; s8 {flag}; s16 {extra}; M2C_UNK {queue}; M2C_UNK {buffer}; ");
        prefix = format!(r"if \({ready_s} == 0\) {{ return -1; }} ");
        tail = "";
    } else {
        declarations = format!("M2C_UNK {queue}; s16 {command}; M2C_UNK *{back}; s32 {data}; M2C_UNK {buffer}; ");
        prefix = format!(r"if \({ready_s} != 0\) {{ ");
        tail = " } return 0;";
    }
    let esc = |s: &str| -> String { escape(&cs(s)).iter().collect() };
    let pattern = format!(
        "{}{}{}((?:{IDENT} = (?:{NUMBER}|{IDENT}); )+){}",
        esc(&declarations),
        prefix,
        esc(&format!("{MAKE}(&{queue}, &{buffer}, 1); ")),
        esc(&format!("{back} = &{queue}; {SEND}(&{mailbox_s}, &{command}, 1); {RECEIVE}(&{queue}, 0, 1); return {result};{tail}")),
    );
    let Some(m) = fm(&pattern, &statements) else { return Ok(None) };
    let fields = gr(&statements, &m, 1).to_vec();
    let writes: Vec<(String, String)> = super::pattern_repairs::re(r"(\w+) = (\w+);")
        .find_all(&fields)
        .iter()
        .map(|w| (fields[w[2].unwrap()..w[3].unwrap()].iter().collect(), fields[w[4].unwrap()..w[5].unwrap()].iter().collect()))
        .collect();
    let lookup = |k: &str| -> Option<&String> { writes.iter().rev().find(|w| w.0 == k).map(|w| &w.1) };
    let kind: String = lookup(&command).cloned().unwrap_or_default();
    let mut expected: Vec<(String, String)> = vec![(data.clone(), arg(if extended { 2 } else { 1 }))];
    if extended {
        expected.push((flag.clone(), arg(1)));
        expected.push((extra.clone(), arg(3)));
    }
    let kind_c = cs(&kind);
    if fm(NUMBER, &kind_c).is_none() {
        return Ok(None);
    }
    let kv = num(&kind_c)?;
    if kv > 32767 || writes.len() != expected.len() + 1 || expected.iter().any(|(k, v)| lookup(k) != Some(v)) {
        return Ok(None);
    }
    let zero = format!(r"addiu \$\w+, \$zero, ({NUMBER})");
    let mut found = false;
    for line in raw {
        let n = norm(line);
        if let Some(mm) = fm(&zero, &n) {
            if num(gr(&n, &mm, 1))? == kv {
                found = true;
                break;
            }
        }
    }
    if !found {
        return Ok(None);
    }
    let label = |k: &str| -> Option<&'static str> {
        if *k == command { Some("type") } else if *k == data { Some("data") } else if *k == flag { Some("flag") } else if *k == extra { Some("extra") } else { None }
    };
    let signature_text: String = {
        let t = &before[signature[0].unwrap()..signature[1].unwrap()];
        strip(t).iter().collect()
    };
    let (opening_text, close_wrapper, create_buffer, queue_arg, queue_field);
    if extended {
        let record = format!(
            "    struct {{\n        s16 type;\n        s16 padding;\n        s32 queue;\n        s32 data;\n        s32 result;\n        s8 flag;\n        s8 padding2;\n        s16 extra;\n    }} {P}request;\n    s32 {P}queue[6];\n    s32 {P}buffer;\n"
        );
        let helper_params = format!("s16 {P}kind{}", if args.is_some() { format!(", {}", params.iter().collect::<String>()) } else { String::new() });
        opening_text = format!("static inline s32 {P}call({helper_params}) {{\n{record}\n    if ({ready_s} == 0) return -1;\n");
        let mut call_args = vec![kind.clone()];
        if args.is_some() {
            call_args.extend([arg(1), arg(2), arg(3)]);
        }
        close_wrapper = format!("\n{signature_text} {{ return {P}call({}); }}", call_args.join(", "));
        create_buffer = format!("{P}queue, &{P}buffer");
        queue_arg = format!("{P}queue");
        queue_field = format!("(s32){P}queue");
    } else {
        opening_text = format!(
            "{signature_text} {{\n    u8 {P}queue[24];\n    u32 {P}buffer[1];\n    struct {{ s16 type; s16 pad; void *queue; s32 data; s32 result; }} {P}request;\n\n    if ({ready_s} == 0) return 0;\n"
        );
        close_wrapper = String::new();
        queue_arg = format!("(s32 *){P}queue");
        create_buffer = format!("{queue_arg}, (s32 *){P}buffer");
        queue_field = format!("{P}queue");
    }
    let mut assignments = String::new();
    for (key, value) in &writes {
        let l = label(key).ok_or(())?;
        let v = if extended && *key == command { format!("{P}kind") } else { value.clone() };
        assignments.push_str(&format!("    {P}request.{l} = {v};\n"));
    }
    let body = format!(
        "{opening_text}    {MAKE}({create_buffer}, 1);\n{assignments}    {P}request.queue = {queue_field};\n    {SEND}(&{mailbox_s}, (s16 *)&{P}request, 1);\n    {RECEIVE}({queue_arg}, 0, 1);\n    return {P}request.result;\n}}{close_wrapper}"
    );
    let mut out = source[..signature[0].unwrap()].to_vec();
    out.extend(cs(&body));
    out.extend_from_slice(&source[end.min(source.len())..]);
    Ok(Some(out))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let lines = |x: &str| -> Vec<Text> { items(x).into_iter().map(text).collect() };
    match name {
        "message_frame_drafts.evidence" => Some(match evidence(&lines(a[0])) {
            Err(()) => "ni".to_string(),
            Ok(None) => "none".to_string(),
            Ok(Some((q, b, r, e, m, y))) => tuple(&[q.to_string(), b.to_string(), r.to_string(), super::fmt::b(e), s(&m), s(&y)]),
        }),
        "message_frame_drafts.rewrite" => Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &lines(a[3])) {
            Err(()) => "ni".to_string(),
            Ok(None) => "none".to_string(),
            Ok(Some(t)) => s(&t),
        }),
        _ => None,
    }
}
