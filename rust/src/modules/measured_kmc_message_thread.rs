//! measured_kmc_message_thread.py: recover stack buffers and loop control in a measured KMC message thread.
//! Public: [`variants`]`(source, name, header, rows)`; `rows` are `(tag, left, right)`. `None` (`ni`) only where the Python
//! raises (`normalized_integer_lines` on a non-ASCII hex digit).
use super::integer_repair_support::{edit, view};
use super::large_stack_drafts::shape;
use super::mips::normalized_integer_lines;
use super::pattern_repairs::{close, group, re, slice};
use super::{cs, escape};
use crate::scan::py_isspace;

type Text = Vec<char>;
type Row = (Text, Text, Text);

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

const SOURCE: &str = "
    M2C_UNK @client; M2C_UNK @messages; s32 @message;
    s32 (*@callback)(s32); void *@node;
    @create(&@queue, &@messages, 8);
    @add(&@client, &@queue, 3);
    @loop:
    @receive(&@queue, &@message, 1);
    @node = @head;
    if (@node == NULL) { goto @loop; }
    do {
        @callback = M2C_FIELD(@node, s32 (**)(s32), 4);
        if ((@callback != NULL) && (@callback(@message) != 0)) { goto @loop; }
        @node = M2C_FIELD(@node, void **, 0);
    } while (@node != NULL);
    goto @loop;
";

/// `' '.join(text.split())`.
pub fn collapse(t: &[char]) -> Text {
    let mut out: Text = vec![];
    for w in t.split(|c| py_isspace(*c)).filter(|w| !w.is_empty()) {
        if !out.is_empty() {
            out.push(' ');
        }
        out.extend_from_slice(w);
    }
    out
}

/// `variants(source, name, header, rows)`.
pub fn variants(source: &[char], name: &[char], _header: &[char], rows: &[Row]) -> Option<Vec<(String, Text)>> {
    let none = Some(vec![]);
    if !(35..=40).contains(&rows.len()) {
        return none;
    }
    let lefts: Vec<Text> = rows.iter().filter(|r| !r.1.is_empty()).map(|r| r.1.clone()).collect();
    let target = normalized_integer_lines(&lefts)?.join(&'\n');
    let mut changes: Vec<Vec<Text>> = vec![];
    for r in rows.iter().filter(|r| r.0 != [' ']) {
        changes.push(normalized_integer_lines(&[r.1.clone(), r.2.clone()])?);
    }
    let has = |a: &str, b: &str| changes.iter().any(|c| c[0] == cs(a) && c[1] == cs(b));
    if !has("addiu $sp, $sp, -80", "addiu $sp, $sp, -40") || !has("addiu $a1, $sp, 32", "addiu $a1, $sp, 16") || !has("addiu $a1, $sp, 64", "addiu $a1, $sp, 24") {
        return none;
    }
    let Some(mut part) = view(source, name) else { return none };
    let Some(end) = close(&part.clean, part.opening, '{', '}').filter(|x| *x != 0) else { return none };
    part.end = end;
    let sh = shape(SOURCE, &[]);
    let body = collapse(part.body());
    let Some(draft) = sh.match_at(&body, 0) else { return none };
    let before = slice(&part.clean, 0, part.opening);
    if re(&format!(r"\bvoid {}\(void\)\s*$", e(name))).search(before, 0).is_none()
        || re(r"\bvolatile\b").search(slice(&part.clean, part.opening, part.end), 0).is_some()
    {
        return none;
    }
    let d = |k: &str| group(&body, &draft, sh.names[k]).to_vec();
    let (create, add, receive) = (e(&d("create")), e(&d("add")), e(&d("receive")));
    let checks = [
        format!(r"addiu \$a1, \$sp, 32\nsw \$ra, 76\(\$sp\)\njal {create}\naddiu \$a2, \$zero, 8"),
        format!(r"addiu \$a0, \$sp, 16\nmove \$a1, \$s0\njal {add}\naddiu \$a2, \$zero, 3"),
        format!(r"addiu \$a1, \$sp, 64\njal {receive}\naddiu \$a2, \$zero, 1"),
        format!(r"bnez \$s0, 88\nnop\nj {}\+52\nnop", e(name)),
    ];
    if checks.iter().any(|c| re(c).search(&target, 0).is_none()) {
        return none;
    }
    let [client, messages, message, callback, node] = ["client", "messages", "message", "callback", "node"].map(d);
    let mut uniq = vec![client.clone(), messages.clone(), message.clone(), callback.clone(), node.clone()];
    uniq.sort();
    uniq.dedup();
    if uniq.len() != 5 {
        return none;
    }
    let (client, messages, message, callback, node) = (st(&client), st(&messages), st(&message), st(&callback), st(&node));
    let (queue, head) = (st(&d("queue")), st(&d("head")));
    let (create, add, receive) = (st(&d("create")), st(&d("add")), st(&d("receive")));
    let text = format!(
        "\n    M2C_UNK {client}[4];\n    M2C_UNK {messages}[8];\n    s32 {message};\n    s32 (*{callback})(s32);\n    void *{node};\n\n    {create}(&{queue}, {messages}, 8);\n    {add}({client}, &{queue}, 3);\n    for (;;) {{\n        {receive}(&{queue}, &{message}, 1);\n        {node} = {head};\n        while ({node} != NULL) {{\n            {callback} = M2C_FIELD({node}, s32 (**)(s32), 4);\n            if (({callback} != NULL) && ({callback}({message}) != 0)) break;\n            {node} = M2C_FIELD({node}, void **, 0);\n        }}\n    }}\n"
    );
    Some(vec![("measured_message_thread_stack_and_loop".to_string(), edit(source, &[(part.opening + 1, part.end - 1, cs(&text))]))])
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "measured_kmc_message_thread.variants" => {
            if a.len() != 4 || a.iter().any(|x| *x == "none") {
                return Some("ni".into());
            }
            let rows: Vec<Row> = items(a[3])
                .iter()
                .map(|r| {
                    let p = items(r);
                    (text(p[0]), text(p[1]), text(p[2]))
                })
                .collect();
            Some(variants(&text(a[0]), &text(a[1]), &text(a[2]), &rows).map_or("ni".into(), |v| list(&v, |(f, t)| tuple(&[s(&cs(f)), s(t)]))))
        }
        _ => None,
    }
}
