//! Advance a private cursor when capturing the packet and publish it after the stores.
//!
//! SN64 GCC 2.8.1 produced the expected register allocation for this spelling
//! of a two-word packet writer. The global assignment stays after both stores,
//! including when a store aliases the cursor object at the machine level.
use super::integer_repair_support::{edit, plain_repair_view, IDENT, NUMBER};
use super::jutil::named;
use super::pattern_repairs::{close, re, re_m, span};
use super::{cs, RustRepairMeta};

type Text = Vec<char>;
const FAMILY: &str = "local_postincrement_before_cursor_publish";

pub const REPAIR_META: RustRepairMeta = RustRepairMeta {
    module: FAMILY,
    families: &[FAMILY],
    needs: &["source", "name", "header"],
    order: 95,
    lanes: &["draft", "beam", "local"],
    archs: &["mips"],
    directives: false,
    sdk: false,
};

fn s(t: &[char]) -> String {
    t.iter().collect()
}

pub fn variants(source: &[char], name: &[char], header: &[char]) -> Vec<(Text, Text)> {
    let header_text = s(header);
    let directives: Text = header_text.lines().filter(|l| l.trim_start().starts_with('#'))
        .flat_map(|l| l.chars().chain(std::iter::once('\n'))).collect();
    let Some(part) = plain_repair_view(source, name, &directives) else { return vec![] };
    let sig = re(&format!(r"\bvoid\s+{}\s*\(\s*void\s*\)\s*\{{", s(name)));
    if sig.search(&part.clean[..part.opening + 1], 0).is_none() {
        return vec![];
    }
    let Some(end) = close(&part.clean, part.opening, '{', '}') else { return vec![] };
    let body = &part.clean[part.opening + 1..end - 1];
    let shape = re_m(&format!(concat!(
        r"\A\s*(?P<block>\{{)?\s*?",
        r"(?P<init>(?P<type>{id})\s*\*\s*(?P<packet>{id})\s*=\s*(?P<global>{id})\s*;)",
        r"\s*(?P=packet)\s*->\s*(?P<first>{id})\s*=\s*{num}\s*;",
        r"\s*(?P=packet)\s*->\s*(?P<second>{id})\s*=\s*(?P<value>[^;{{}}]+);",
        r"\s*(?P=global)\s*=\s*(?P<next>(?P=packet)\s*\+\s*1)\s*;",
        r"\s*(?(block)\}})\s*\Z"
    ), id = IDENT, num = NUMBER));
    let Some(hit) = shape.match_at(body, 0) else { return vec![] };
    let g = |key| named(&shape, body, &hit, key).unwrap();
    let (kind, packet, global, first, second) = (s(g("type")), s(g("packet")), s(g("global")), s(g("first")), s(g("second")));

    // The payload expression may name another object, but it cannot
    // write, step, invoke a call, or change the captured pointer.
    let effect = re(&format!(r"\b{packet}\b|\+\+|--|=|,|\b{IDENT}\s*\("));
    if packet == global || first == second || effect.search(g("value"), 0).is_some() {
        return vec![];
    }
    let mut context = header.to_vec();
    context.push('\n');
    context.extend(&part.clean[..part.opening]);
    let cursor = re_m(&format!(r"^[ \t]*extern\s+{kind}\s*\*\s*{global}\s*;"));
    let record = re(&format!(
        r"\btypedef\s+struct\s*\{{\s*(?:unsigned\s+int|u32)\s+{first}\s*;\s*(?:unsigned\s+int|u32)\s+{second}\s*;\s*\}}\s*{kind}\s*;"
    ));
    if cursor.find_all(&context).len() != 1 || record.find_all(&context).len() != 1 {
        return vec![];
    }
    let prefix = part.opening + 1;
    let (a, b) = span(&hit, shape.names["init"]);
    let (x, y) = span(&hit, shape.names["next"]);
    let line_start = part.clean[..prefix + a].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    let indent = &part.clean[line_start..prefix + a];
    if indent.iter().any(|c| !c.is_whitespace()) {
        return vec![];
    }
    let mut fresh = "cursor".to_string();
    let contains = |t: &[char], ident: &str| re(&format!(r"\b{ident}\b")).search(t, 0).is_some();
    while contains(source, &fresh) || contains(header, &fresh) {
        fresh.push('_');
    }
    let init = format!("{kind} *{fresh} = {global};\n{}{kind} *{packet} = {fresh}++;", s(indent));
    vec![(cs(FAMILY), edit(source, &[(prefix + a, prefix + b, cs(&init)), (prefix + x, prefix + y, cs(&fresh))]))]
}

pub fn dispatch(function: &str, args: &[&str]) -> Option<String> {
    use super::fmt::*;
    if function != "local_postincrement_before_cursor_publish.variants" {
        return None;
    }
    let found = variants(&text(args[0]), &text(args[1]), &text(args[2]));
    Some(list(&found, |(family, source)| tuple(&[s(family), s(source)])))
}

#[cfg(test)]
mod tests {
    use super::*;

    const SOURCE: &str = "typedef struct { unsigned int first; unsigned int second; } Packet;
extern Packet *gHead;
void f(void) {
    {
        Packet *command = gHead;
        command->first = 0x6000000;
        command->second = (unsigned int)(char *)&payload;
        gHead = command + 1;
    }
}
";

    fn proposals(source: &str) -> Vec<(Text, Text)> {
        variants(&cs(source), &cs("f"), &[])
    }

    #[test]
    fn advances_only_the_private_cursor_and_keeps_the_store_order() {
        let found = proposals(SOURCE);
        assert_eq!(found.len(), 1);
        let expected = SOURCE.replace("Packet *command = gHead;", "Packet *cursor = gHead;\n        Packet *command = cursor++;")
            .replace("gHead = command + 1;", "gHead = cursor;");
        assert_eq!(s(&found[0].1), expected);
    }

    #[test]
    fn leaves_early_publication_and_other_record_orders_alone() {
        let early = SOURCE.replace("        gHead = command + 1;\n", "")
            .replace("        command->first", "        gHead = command + 1;\n        command->first");
        let reversed = SOURCE.replace("command->first", "command->later")
            .replace("command->second", "command->first")
            .replace("command->later", "command->second");
        for source in [early, reversed, SOURCE.replace("command + 1", "command + 2")] {
            assert!(proposals(&source).is_empty());
        }
    }

    #[test]
    fn declines_cursor_changes_before_publication() {
        for source in [
            SOURCE.replace("extern Packet *gHead;", "extern Packet *volatile gHead;"),
            SOURCE.replace("(unsigned int)(char *)&payload", "next_payload(command++)"),
            SOURCE.replace("gHead = command + 1;", "gHead = other + 1;"),
        ] {
            assert!(proposals(&source).is_empty());
        }
    }
}
