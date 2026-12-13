//! channel_status_drafts.py: recover a channel status buffer with overlapping byte and halfword reads.
//! `evidence(lines)` returns the `re.Match` of the status block in Python; here `Evidence` holds its spans (`slot`,
//! `flags`, `start`), the DMA callee and the joined text. `None` ("keep the Python") from `evidence`/`rewrite`'s
//! `Err(())` means Python raises (an unreadable number); an `Ok(None)` is Python's `None`.
use super::csource::strip;
use super::integer_repair_support::{edit, integer, view, IDENT};
use super::pattern_repairs::{close, re, slice};
use super::{cs, escape};
use crate::pyre::Regex;
use crate::scan::py_isspace;

const REQUEST: &str = "__osPfsRequestOneChannel";
const RESULT: &str = "__osPfsGetOneChannelData";
const NUMBER: &str = super::integer_repair_support::NUMBER;

type Text = Vec<char>;

pub struct Evidence {
    pub text: Text,
    pub slot: Text,
    pub flags: Text,
    pub value_start: usize,
    pub dma: Text,
}

fn t(x: &[char]) -> String {
    x.iter().collect()
}

fn group(text: &[char], rx: &Regex, m: &[Option<usize>], name: &str) -> Option<Text> {
    let n = *rx.names.get(name)?;
    match (m[2 * n], m[2 * n + 1]) {
        (Some(a), Some(b)) => Some(text[a..b].to_vec()),
        _ => None,
    }
}

fn split_ws(line: &[char]) -> Text {
    let words: Vec<&[char]> = line.split(|&c| py_isspace(c)).filter(|w| !w.is_empty()).collect();
    words.join(&' ')
}

/// `evidence(lines)`: `Ok(None)` is Python's `None`; `Err(())` means Python's `int()` would raise or overflow.
pub fn evidence(lines: &[Text]) -> Result<Option<Evidence>, ()> {
    let kept: Vec<Text> = lines.iter().filter(|l| l.last() != Some(&':')).map(|l| split_ws(l)).collect();
    let text: Text = kept.join(&'\n');
    let call_rx = re(&format!(r"(?m)^jal ({IDENT})$"));
    let calls: Vec<Text> = call_rx.find_all(&text).iter().map(|m| text[m[2].unwrap()..m[3].unwrap()].to_vec()).collect();
    if calls.len() != 6
        || [0usize, 2, 4, 5].iter().map(|&i| t(&calls[i])).collect::<Vec<_>>() != [REQUEST, "osRecvMesg", "osRecvMesg", RESULT]
        || calls[1] != calls[3]
    {
        return Ok(None);
    }
    let status_rx = re(&format!(
        r"jal {RESULT}\naddiu \$a1, \$sp, (?P<slot>{NUMBER})\nlbu \$v1, (?P<flags>{NUMBER})\(\$sp\)\nandi \$v0, \$v1, (?:1|0x1)\nbeqz \$v0, \S+\nandi \$v0, \$v1, (?:2|0x2)\nbnez \$v0, \S+\naddiu \$v0, \$zero, (?:2|0x2)\nlhu \$v0, (?P=flags)\(\$sp\)\naddiu \$v1, \$zero, (?:256|0x100)\nandi \$v0, \$v0, (?:511|0x1[fF][fF])\nbeq \$v0, \$v1, \S+\nnop\nj \S+\naddiu \$v0, \$zero, (?:1|0x1)\nlbu \$v1, (?P=flags)\(\$sp\)\nandi \$v1, \$v1, (?:4|0x4)\nbnez \$v1, \S+\naddiu \$v0, \$zero, (?:4|0x4)\n"
    ));
    let Some(status) = status_rx.search(&text, 0) else { return Ok(None) };
    let slot = group(&text, &status_rx, &status, "slot").unwrap();
    let flags = group(&text, &status_rx, &status, "flags").unwrap();
    let start = integer(&slot).ok_or(())?;
    if start % 4 != 0 || !(16..=64).contains(&start) || integer(&flags).ok_or(())? != start + 2 {
        return Ok(None);
    }
    let value_start = status[0].unwrap();
    let before = slice(&text, 0, value_start);
    let buffer_rx = re(&format!(r"addiu (?P<reg>\$s[0-7]), \$sp, (?P<buffer>{NUMBER})\n"));
    let Some(buffer) = buffer_rx.search(before, 0) else { return Ok(None) };
    if integer(&group(before, &buffer_rx, &buffer, "buffer").unwrap()).ok_or(())? != start + 8 {
        return Ok(None);
    }
    let reg = t(&escape(&group(before, &buffer_rx, &buffer, "reg").unwrap()));
    let receive = re(&format!(
        r"(?:move \$a1, {reg}|addu \$a1, {reg}, \$zero)\n(?:addiu \$a2, \$zero, (?:1|0x1)\n)?jal osRecvMesg\n"
    ));
    if receive.find_all(before).len() != 2 {
        return Ok(None);
    }
    Ok(Some(Evidence { text, slot, flags, value_start, dma: calls[1].clone() }))
}

fn replace(text: &[char], needle: &str, repl: &str) -> Text {
    let (needle, repl) = (cs(needle), cs(repl));
    let mut out = vec![];
    let mut i = 0;
    while i < text.len() {
        if !needle.is_empty() && text[i..].starts_with(&needle) {
            out.extend_from_slice(&repl);
            i += needle.len();
        } else {
            out.push(text[i]);
            i += 1;
        }
    }
    out
}

/// `rewrite(source, name, context, lines)`: `Ok(None)` is Python's `None`; `Err(())` hands the case back.
pub fn rewrite(source: &[char], name: &[char], context: &[char], lines: &[Text]) -> Result<Option<Text>, ()> {
    let Some(proven) = evidence(lines)? else { return Ok(None) };
    let mut both = source.to_vec();
    both.extend_from_slice(context);
    if super::pattern_repairs::contains(&both, "__repair_channel_timeout") {
        return Ok(None);
    }
    let Some(part) = view(source, name) else { return Ok(None) };
    let (text, dma) = (&proven.text, &proven.dma);
    let slot_value = integer(&proven.slot).ok_or(())?;
    let (data, queue, flags) = (format!("sp{:X}", slot_value), format!("sp{:X}", slot_value + 8), format!("sp{:X}", slot_value + 2));
    let sig_rx = re(&format!(r"\bs32\s+{}\(s32 ({IDENT}), (?:s32|M2C_UNK) ({IDENT})\)\s*$", t(&escape(name))));
    let head = slice(&part.clean, 0, part.opening);
    let Some(signature) = sig_rx.search(head, 0) else { return Ok(None) };
    let Some(close_at) = close(&part.clean, part.opening, '{', '}') else { return Ok(None) };
    let mail = t(&head[signature[2].unwrap()..signature[3].unwrap()]);
    let channel = t(&head[signature[4].unwrap()..signature[5].unwrap()]);
    let begin = part.opening + 1;
    let body = slice(&part.clean, begin, close_at - 1);
    let decl_rx = re(&format!(
        r"\s*(?P<a>M2C_UNK {data});\s*(?P<b>M2C_UNK {queue});\s*s32 (?P<result>{IDENT});[ \t]*\n(?P<unused>[ \t]*s32 (?P<scratch>{IDENT});[ \t]*\n)"
    ));
    let Some(declarations) = decl_rx.match_at(body, 0) else { return Ok(None) };
    let dg = |n: &str| group(body, &decl_rx, &declarations, n).unwrap();
    let span_of = |n: &str| {
        let k = decl_rx.names[n];
        (declarations[2 * k].unwrap(), declarations[2 * k + 1].unwrap())
    };
    let (result, scratch) = (t(&dg("result")), t(&dg("scratch")));
    let dma_s = t(dma);
    let protocol_rx = re(&format!(
        r"(?:(?P<prefix>\s*(?:void \*{IDENT};\s*)?(?P<timeout>{IDENT} = (?P<value>{NUMBER});\s*)?{REQUEST}\({channel}\);\s*(?:(?P<pointer>{IDENT}) = (?:\(char \*\))?&(?P<base>{IDENT}) \+ (?P<offset>{NUMBER});\s*)?{dma_s}\(1, (?P<addr>(?&)?{IDENT})\);\s*osRecvMesg\({mail}, &{queue}, 1\);\s*{result} = {dma_s}\(0, (?P=addr)\);\s*osRecvMesg\({mail}, &{queue}, 1\);\s*{RESULT}\({channel}, &{data}\);)(?P<tests>\s*if \(!\({flags} & 1\) \|\| \({scratch} = 2, \(\({flags} & 2\) == 0\)\)\) {{\s*if \(\(\(u16\) {flags} & (?:0x1[fF][fF]|511)\) != (?:0x100|256)\) {{\s*return 1;\s*}}\s*{scratch} = 4;\s*if \(!\({flags} & 4\)\) {{\s*{scratch} = {result};\s*}}\s*return {scratch};\s*}}\s*return {scratch};\s*))\Z"
    ));
    let rest = super::pattern_repairs::slice_from(body, declarations[1].unwrap());
    let Some(protocol) = protocol_rx.match_at(rest, 0) else { return Ok(None) };
    let pg = |n: &str| group(rest, &protocol_rx, &protocol, n);
    let middle = begin + declarations[1].unwrap();
    let mut edits = vec![
        (begin + span_of("a").0, begin + span_of("a").1, cs(&format!("s32 {data}[2]"))),
        (begin + span_of("b").0, begin + span_of("b").1, cs(&format!("s32 {queue}[2]"))),
        (begin + span_of("unused").0, begin + span_of("unused").1, vec![]),
    ];
    let prefix_end = protocol[2 * protocol_rx.names["prefix"] + 1].unwrap();
    let mut prefix = replace(&replace(slice(&part.source, middle, middle + prefix_end), &format!("&{queue}"), &queue), &format!("&{data}"), &data);
    let target_start = proven.value_start;
    if let Some(relocation) = pg("base").filter(|b| !b.is_empty()) {
        let reloc = t(&relocation);
        let offset = integer(&pg("offset").unwrap()).ok_or(())?;
        let pair = re(&format!(r"lui (\$s[0-7]), %hi\({reloc} \+ ({NUMBER})\)\naddiu \1, \1, %lo\({reloc} \+ \2\)"));
        if pg("pointer") != pg("addr") {
            return Ok(None);
        }
        let prior = slice(text, 0, target_start);
        let mut found = false;
        for m in pair.find_all(prior) {
            if integer(&prior[m[4].unwrap()..m[5].unwrap()]).ok_or(())? == offset {
                found = true;
                break;
            }
        }
        if !found {
            return Ok(None);
        }
        let ptr = t(&pg("pointer").unwrap());
        prefix = replace(&prefix, &format!("{ptr} = &{reloc}"), &format!("{ptr} = (char *)&{reloc}"));
    }
    if let Some(before) = pg("timeout").filter(|b| !b.is_empty()) {
        let symbol = t(&before).splitn(2, " = ").next().unwrap().to_string();
        let tr = re(&format!(
            r"addiu (?P<reg>\$\w+), \$zero, (?P<val>{NUMBER})\n(?:[^\n]+\n){{0,8}}lui \$at, %hi\({symbol}\)\nsb (?P=reg), %lo\({symbol}\)\(\$at\)"
        ));
        let prior = slice(text, 0, target_start);
        let Some(tm) = tr.search(prior, 0) else { return Ok(None) };
        let val = group(prior, &tr, &tm, "val").unwrap();
        let value = pg("value").unwrap();
        if integer(&val).ok_or(())? != integer(&value).ok_or(())? {
            return Ok(None);
        }
        edits.insert(0, (begin, begin, cs("\n    s32 __repair_channel_timeout;")));
        let value = t(&value);
        prefix = replace(
            &prefix,
            &format!("{symbol} = {value};"),
            &format!("__repair_channel_timeout = {value};\n    {symbol} = __repair_channel_timeout;"),
        );
    }
    let byte = format!("((u8 *){data})[2]");
    let mut replacement = prefix;
    replacement.extend(cs(&format!(
        "\n    if (({byte} & 1) && ({byte} & 2)) return 2;\n    if ((*(u16 *)((u8 *){data} + 2) & 0x1FF) != 0x100) return 1;\n    if ({byte} & 4) return 4;\n    return {result};\n"
    )));
    edits.push((middle, close_at - 1, replacement));
    let _ = strip;
    Ok(Some(edit(source, &edits)))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    let lines = |x: &str| -> Vec<Text> { items(x).iter().map(|l| text(l)).collect() };
    match name {
        // `evidence` answers (slot, flags, start of the status block, dma callee, joined text) or none.
        "channel_status_drafts.evidence" => Some(match evidence(&lines(a[0])) {
            Ok(Some(e)) => tuple(&[s(&e.slot), s(&e.flags), e.value_start.to_string(), s(&e.dma), s(&e.text)]),
            Ok(None) => "none".into(),
            Err(()) => "ni".into(),
        }),
        "channel_status_drafts.rewrite" => Some(match rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &lines(a[3])) {
            Ok(Some(r)) => s(&r),
            Ok(None) => "none".into(),
            Err(()) => "ni".into(),
        }),
        _ => None,
    }
}
