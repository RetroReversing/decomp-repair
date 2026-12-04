//! split_dispatch_zero_case.py: flatten a three-call KMC dispatch and recover its explicit zero-return case.
//! Public: [`applies`]`(asm)` and [`rewrite`]`(source, name, asm, header)`. `None` (`ni`) only where the Python raises
//! (`abi_register_names` on a register number it cannot read), reads Unicode digits or hex beyond 128 bits, or indexes from the end.
use super::integer_repair_support::{edit, view, IDENT};
use super::large_stack_drafts::shape;
use super::measured_kmc_message_thread::collapse;
use super::measured_stack_drafts::lines_of;
use super::pattern_repairs::{contains, re, slice};
use super::{cs, escape, rx};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

fn e(t: &[char]) -> String {
    escape(t).iter().collect()
}
fn st(t: &[char]) -> String {
    t.iter().collect()
}

fn target_re() -> Regex {
    let (num, label) = (r"\d+", r"\.L\w+");
    re(&format!(
        r"addiu \$sp, \$sp, -(?P<frame>{num})\nsw \$s0, (?P<saved>{num})\(\$sp\)\nmove \$s0, \$a0\nsw \$ra, (?P<return>{num})\(\$sp\)\nlh \$v1, (?P<selector>{num})\(\$s0\)\naddiu \$v0, \$zero, (?P<first>{num})\nbeq \$v1, \$v0, (?P<call0>{label})\nslti \$v0, \$v1, (?P<second>{num})\nbnez \$v0, (?P<exit>{label})\nmove \$v0, \$zero\naddiu \$v0, \$zero, (?P=second)\nbeq \$v1, \$v0, (?P<call1>{label})\naddiu \$v0, \$zero, (?P<third>{num})\nbeq \$v1, \$v0, (?P<call2>{label})\nmove \$v0, \$zero\nj (?P=exit)\nnop\n(?P=call0):\nlui \$a0, %hi\((?P<queue>{IDENT})\)\njal (?P<probe>{IDENT})\naddiu \$a0, \$a0, %lo\((?P=queue)\)\nj (?P<finish>{label})\nnop\n(?P=call1):\nlbu \$a1, (?P<byte>{num})\(\$s0\)\nlw \$a2, (?P<word>{num})\(\$s0\)\nlhu \$a3, (?P<half>{num})\(\$s0\)\nlui \$a0, %hi\((?P=queue)\)\njal (?P<read>{IDENT})\naddiu \$a0, \$a0, %lo\((?P=queue)\)\nj (?P=finish)\nnop\n(?P=call2):\nlbu \$a1, (?P=byte)\(\$s0\)\nlw \$a2, (?P=word)\(\$s0\)\nlhu \$a3, (?P=half)\(\$s0\)\nlui \$a0, %hi\((?P=queue)\)\njal (?P<write>{IDENT})\naddiu \$a0, \$a0, %lo\((?P=queue)\)\n(?P=finish):\nlw \$a0, (?P<message>{num})\(\$s0\)\nmove \$a1, \$zero\naddiu \$a2, \$zero, 1\njal (?P<send>{IDENT})\nsw \$v0, (?P<result>{num})\(\$s0\)\naddiu \$v0, \$zero, 1\n(?P=exit):\nlw \$ra, (?P=return)\(\$sp\)\nlw \$s0, (?P=saved)\(\$sp\)\njr \$ra\naddiu \$sp, \$sp, (?P=frame)\Z"
    ))
}

/// `_decimal(text)`: `0x...` integers written in decimal. `None`: more than 128 bits.
fn decimal(t: &[char]) -> Option<Text> {
    let pat = re(r"(?<!\w)0x[0-9a-fA-F]+\b");
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in pat.find_all(t) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let digits = st(&t[a + 2..b]);
        let v = u128::from_str_radix(&digits, 16).ok()?;
        out.extend_from_slice(&t[at..a]);
        out.extend(v.to_string().chars());
        at = b;
    }
    out.extend_from_slice(&t[at..]);
    Some(out)
}

/// An all-digit value, saturating (anything that large fails the callers' range tests like Python's big int); `None`: non-ASCII digits.
fn num(t: &[char]) -> Option<i128> {
    if !t.iter().all(|c| c.is_ascii_digit()) {
        return None;
    }
    Some(st(t).parse().unwrap_or(i128::MAX))
}

struct Evidence {
    lines: Text,
    m: Vec<Option<usize>>,
    re: Regex,
}
impl Evidence {
    fn get(&self, k: &str) -> Text {
        let i = self.re.names[k];
        slice(&self.lines, self.m[2 * i].unwrap(), self.m[2 * i + 1].unwrap()).to_vec()
    }
}

/// `_evidence(asm)`: outer `None` is `ni`.
fn evidence(asm: &[char]) -> Option<Option<Evidence>> {
    if !contains(asm, "slti") || !contains(asm, "lhu") {
        return Some(None);
    }
    let mut joined: Vec<Text> = vec![];
    for l in lines_of(asm)? {
        if l.starts_with(&cs("glabel ")) || l.starts_with(&cs("endlabel ")) {
            continue;
        }
        joined.push(collapse(&l));
    }
    let lines: Text = joined.join(&'\n');
    let pat = rx(&[&cs(r"^addu (\$\w+), (\$\w+), \$zero$")], MULTILINE);
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in pat.find_all(&lines) {
        out.extend_from_slice(&lines[at..m[0].unwrap()]);
        out.extend(cs("move "));
        out.extend_from_slice(&lines[m[2].unwrap()..m[3].unwrap()]);
        out.extend(cs(", "));
        out.extend_from_slice(&lines[m[4].unwrap()..m[5].unwrap()]);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&lines[at..]);
    let lines = decimal(&out)?;
    let tre = target_re();
    let Some(m) = tre.match_at(&lines, 0) else { return Some(None) };
    let ev = Evidence { lines, m, re: tre };
    let (first, second, third) = (num(&ev.get("first"))?, num(&ev.get("second"))?, num(&ev.get("third"))?);
    let mut labels: Vec<Text> = vec![];
    for k in ["call0", "call1", "call2", "finish", "exit"] {
        let v = ev.get(k);
        if !labels.contains(&v) {
            labels.push(v);
        }
    }
    if !(0 < first && first < 32766) || (second, third) != (first + 1, first + 2) || labels.len() != 5 {
        return Some(None);
    }
    Some(Some(ev))
}

/// `applies(asm)`.
pub fn applies(asm: &[char]) -> Option<bool> {
    Some(evidence(asm)?.is_some())
}

/// `rewrite(source, name, asm, header='')`.
pub fn rewrite(source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Option<Text>> {
    if !contains(source, "switch") {
        return Some(None);
    }
    let Some(target) = evidence(asm)? else { return Some(None) };
    let Some(part) = view(source, name) else { return Some(None) };
    let sig_re = re(&format!(r"\bs32\s+{}\(void \*(?P<arg>{IDENT})\)\s*$", e(name)));
    let Some(sig) = sig_re.search(slice(&part.clean, 0, part.opening), 0) else { return Some(None) };
    let arg = st(slice(&part.clean, sig[2].unwrap(), sig[3].unwrap()));
    let t = |k: &str| st(&target.get(k));
    let (first, second, third) = (num(&target.get("first"))?, num(&target.get("second"))?, num(&target.get("third"))?);
    let (selector, byte, word, half, message, result) = (t("selector"), t("byte"), t("word"), t("half"), t("message"), t("result"));
    let queue = t("queue");
    let args = format!("&{queue}, M2C_FIELD({arg}, u8 *, {byte}), M2C_FIELD({arg}, s32 *, {word}), M2C_FIELD({arg}, u16 *, {half})");
    let (probe, read, write, send) = (t("probe"), t("read"), t("write"), t("send"));
    let delivery = format!("{send}(M2C_FIELD({arg}, s32 *, {message}), 0, 1);");
    let assign = format!("M2C_FIELD({arg}, s32 *, {result})");
    let draft = format!(
        "
        s16 @selector;
        s32 @zero;
        s32 @result;
        @selector = M2C_FIELD({arg}, s16 *, {selector});
        if (@selector != {first}) {{
            @zero = 0;
            if (@selector >= {second}) {{
                switch (@selector) {{
                case {second}:
                    @result = {read}({args});
                    goto @join;
                case {third}:
                    @result = {write}({args});
                    goto @join;
                default:
                    return 0;
                }}
            }} else {{
                return @zero;
            }}
        }} else {{
            @result = {probe}(&{queue});
        @join:
            {assign} = @result;
            {delivery}
            @zero = 1;
            return @zero;
        }}
    "
    );
    let sh = shape(&draft, &[]);
    let start = part.opening + 1;
    let hi = part.end.min(part.clean.len());
    let end = (start..hi).rev().find(|&i| part.clean[i] == '}')?;
    let body_text = collapse(&decimal(slice(&part.clean, start, end))?);
    let Some(m) = sh.match_at(&body_text, 0) else { return Some(None) };
    let g = |k: &str| slice(&body_text, m[2 * sh.names[k]].unwrap(), m[2 * sh.names[k] + 1].unwrap()).to_vec();
    let mut idx: Vec<usize> = sh.names.values().copied().collect();
    idx.sort();
    let groups: Vec<Text> = idx.iter().map(|&i| slice(&body_text, m[2 * i].unwrap(), m[2 * i + 1].unwrap()).to_vec()).collect();
    let unique = (0..groups.len()).all(|i| !groups[..i].contains(&groups[i]));
    if groups.len() != 4 || !unique || groups.contains(&cs(&arg)) {
        return Some(None);
    }
    let mut hay = source.to_vec();
    hay.push('\n');
    hay.extend_from_slice(header);
    let defined = rx(&[&cs(&format!(r"^\s*#\s*define\s+(?:{}|{})\b", e(&g("selector")), e(&g("result"))))], MULTILINE).search(&hay, 0).is_some();
    if defined {
        return Some(None);
    }
    let (value, kind) = (st(&g("result")), st(&g("selector")));
    let (f1, f, s, th) = (first - 1, first, second, third);
    let body = format!(
        "
    s16 {kind} = M2C_FIELD({arg}, s16 *, {selector});
    s32 {value};

    switch ({kind}) {{
    case 0x{f1:X}:
        return 0;
    case 0x{f:X}:
        {value} = {probe}(&{queue});
        break;
    case 0x{s:X}:
        {value} = {read}({args});
        break;
    case 0x{th:X}:
        {value} = {write}({args});
        break;
    default:
        return 0;
    }}
    {assign} = {value};
    {delivery}
    return 1;
"
    );
    Some(Some(edit(source, &[(start, end, cs(&body))])))
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "split_dispatch_zero_case.applies" => Some(applies(&text(a[0])).map_or("ni".into(), b)),
        "split_dispatch_zero_case.rewrite" => {
            let header = a.get(3).map_or(vec![], |c| text(c));
            Some(rewrite(&text(a[0]), &text(a[1]), &text(a[2]), &header).map_or("ni".into(), |r| opt(r, |t| s(&t))))
        }
        _ => None,
    }
}
