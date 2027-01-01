//! rules.py: declarative repair rules (a repair written as JSON). Ported: the matching engine (`apply`: gate, sites, `where`
//! guards, templates, the prepended prototype, the child list), `_asm_has`, `_fail_on_repeated_group` and `_expand`.
//! Added since: `{"never_read_after": group}`, a local (never a global) not read again before it is assigned (`never_read_after`),
//! or named nowhere but in the site, which stores it first (`only_in_site`), and
//! `{"never_written_through": group}`, a pointer the body only reads through (`never_written_through`).
//! Added since: `"row_table": {"table", "row", "element"?}` on a body site, one read of a flat table at `row * K`: the
//! table's `extern T NAME[];` becomes `NAME[][K]` when every mention of it is such a read (`row_declaration`).
//! Also: a site's `"declare": text` adds a local declaration (its `{group}`s filled) at the head of the body, after the
//! leading declarations, for a value the site's replacement names (a fresh local a rewrite introduces).
//! Also: a site's `"drop_unused": [group]` removes a folded local's declaration once nothing else names it,
//! `"children": {"require_all_sites": true}` makes no child unless every site edited, and `declared_type` kind
//! `"byte_array"` is an `extern u8 name[];` above the function.
//! Also: `@PARAM0@`..`@PARAM9@` in a pattern or a template is the name of the function's parameter of that number;
//! `"companion": true` is a site that only edits beside another (`void *arg0` retyped because the body steps it);
//! `"present": true` is a site that only has to be there and lend its groups (its replacement may be its own text);
//! `"must_vanish": [group]` makes no child when the function still uses the local afterwards; the guards
//! `{"declared_as": {"group", "type"}}` (a declaration written `f32 [3]`), `{"body_before": {"has" | "lacks": regex}}` and
//! `{"body_through": ...}`; and `{asm:name:f32}`, a captured word written as a float literal.
//! Also: a body site's `"nearest": regex` is the last match before the site in its own block or one around it, whose
//! named groups join the site's (`nearest_before`), and the guard `{"member_offset": {"record", "member", "from",
//! "offset"}}`: `offset` is `from` plus the member's place in the record type; `{"member_declared_as": {"base", "member",
//! "type"}}`: the record `base` points at declares `member` with that type, as `declared_as` asks of a variable. What a
//! `{"derives_from": {"group", "base"}}`: `group` names a C++ class whose first base reads as `base` does. What a
//! named group of one of these reads is `{type_of:name}` in `replace` and `declare`: a fresh local of a member's element type.
//! Also: a site's `"inline_reads": {"local": g, "value": g}` marks a site that is the statement assigning a local from a
//! read of memory: every later use of the local in its block becomes the read itself (`inlined_reads` says when it may).
//! Also: the guard `{"only_assigned": group}`, a local nothing reads, and `"symbol_at"` beside `asm_matches`, a `D_`
//! symbol that lies at the captured base symbol plus offset.
//! Also: the guard `{"float_product": {"group", "of": [a, b]}}`, an integer literal that is the f32 product of two float
//! literals, and `{same:name}` in `prepend_unless_declared`, the text the sites captured.
//! Also: the guard `{"offset_of_member": {"base", "member", "as"}}`: the record `base` is (or points at, or is an array
//! of) declares `member`, and the bytes it starts at are lent as the number `as` (`offset_of_member`), with what the
//! named groups of an optional `"type"` read; and `{=expression}` in an `asm_matches` pattern, worked out from the site's
//! groups and what its earlier guards lent, so a site can ask that the target names `D_{=hex(a) + k:08X}`.
//! Also: `offset_of_member` with `"element"` reaches into an array of records (`G.slots[0].start`), and `"stride_as"`
//! lends the size of one element.
//! Also: the guard `{"helper_parameter": {"group", "type"}}`: in a site of a helper, the group names a by-value parameter
//! of that type that the helper's body names nowhere else (`spare_parameter`), so the site may compute into it.
//! Also: the guard `{"size_of": {"group", "as"}}`: the bytes of the record (or scalar) the variable the group names is,
//! points at or is an array of, lent as the number `as`, so a site can ask that the target steps by one record.
//! Also: the `base` of `member_declared_as` may be a chain of members (`craft->hull`): the type of `craft->hull->motion`;
//! or a cast (`((Rec *) p)`, `(Rec *) p`): the record the cast names.
//! Also: a site's `"stage_before_nearest": text` puts a statement, filled as `declare` is, on a line of its own before
//! the line its `nearest` match starts: a value the site names computed above the test that guards the site.
//! Also: arithmetic on captured numbers (`int_expr`): the guard `{"number_holds": "k0 - j0 == s / 2"}`, `"holds"` beside
//! `"asm_matches"` (`"hex(symbol) == hex(base) + offset"`, which picks the match), and `{=expression}` / `{=expression:x}`
//! in a template.
//! Also: a site's `"spare_local": {"as": name, "type": regex}` lends the site a local the function already has and no
//! longer needs there (`spare_local`), the guard `{"inside_loop": true}` asks that the site is in a loop's body, and
//! `"children": {"cross": {"family", "max"}}` is one child for each choice of one edit of every site, for halves that
//! only pay off together and stand at one of many places.
//! Also: the guard `{"member_at": {"base", "offset", "as"}}`: the record `base` is (or points at, or is an array of) has
//! a member exactly `offset` bytes in, an `int_expr` over the site's groups and what its earlier `asm_matches` captured;
//! `{type_of:as}` writes that member's name, so a load of `SYM + 7` the target makes can be written `T[i].m7`. With
//! `"inner": true` an offset in a member that is itself a record is followed into it (`pos.x`, never an array's element).
//! Also: `{"never_read_after": {"group": g, "until": "return"}}` looks only as far as the `return` that ends the site's
//! block (`unread_until_return`): a local the other paths still read is dead on an early-return branch.
//! Also: a site's `"unset_local": {"as": name, "type": regex}` lends the site a local the function reads and nothing sets
//! (`unset_local`), so a rule can say which local that read was in the source.
//! Also: the guard `{"helper_like": {"group", "definition"}}`, the function a call names is a `static`/`inline` one of the
//! file with that parameter list and body, so a site can write the body out where it is called; and `"steady": true` in
//! `inline_reads`, a value read from a member that nothing between the statement and the last use can have changed.
//! Also: the guard `{"same_at_reads": {"local": g, "value": g}}`: the value written out at every later read of the local
//! reads what it read where the local was assigned: no name it reads is changed in between, no call or store to memory
//! runs in between when it reads memory, and an `f32` local's value computes in `float` (`same_at_reads`).
//! Also: a site's `"substitute": [{"group" | "region", "match", "replace"}]` rewrites every match of a pattern inside the
//! text a group captured, or in the rest of the body (`after`, `before`, `block`, `body`), as part of the site's edit: a
//! local renamed at each of its uses, however many; `"literals": true`, a site whose pattern reads string and character
//! literals as they are written; `"declare_above": text`, a line put before the function (an `extern` for a name the
//! site made); `{=expression:X}` and `{=expression:08X}`, bare hexadecimal digits as a symbol's name writes an address;
//! and `{"inside_loop": false}`, a site outside every loop.
//! The guard `{"not_volatile": group}` asks that nothing in the file declares the named variable `volatile` (a `declared_as` type
//! reads a `volatile` variable as `volatile u32`). A `nearest` match stops counting once a value it read, captured by it or
//! put into its pattern as `{group}`, is set again before the site; `{"nearest_keeps": group}` says the site means the value as
//! it was (an old copy compared with the new one). All the searches of one rule on one source share `APPLY_STEP_BUDGET`, and a
//! rule whose search gave up makes no child (`pyre::Meter`).
//! The guard `{"called_unprototyped": group}` asks that the member function pointer the group ends in is declared without a
//! parameter list, so a call through `void (*)()` passes the same arguments (`called_unprototyped`).
//! Also: the guard `{"set_before_next_read": group}`, `never_read_after` for a site in a loop: the local is assigned
//! before it is read after the site and on the way round every loop around it (`set_before_next_read`).
//! Also: the guard `{"body_around": {"has" | "lacks": regex}}`, `body_before` on all of the body but the site itself.
//! Also: `address(name)` in arithmetic, where the symbol a group names lies, read from the words of the target's listing
//! (`symbol_address`): `D_{=address(sym):08X}` is the address name of a symbol the draft knows by another.
//! And `"children": {"nested": {"family", "passes"}}`: the `all` child with the rule run on it again, for sites that stand
//! inside one another's text (`Rule::apply` in `rule_files.rs`); in such a rule a match that is not taken does not hide
//! the matches that start inside it.
//! Also: a site's `"sort_statements": {"group", "statement", "by", "writes", "write"}` (`sorted_run`): the group starts a run
//! of statements of one shape that do not depend on each other, and the site writes the run in another order (each
//! record's members together, the records as they were first written or as they are declared).
//! Also: the guard `{"every_assignment": {"group", "reads"}}`: the locals the group names get their value only from plain
//! assignments whose value reads as the pattern (`every_assignment`), so a rule can retype a local by what it can hold.
//! Also: the guard `{"only_holds": {"group", "values": [0, 1]}}`: the local the group names can hold nothing but those
//! integers (`only_holds`), a call giving it one counted only when the file's `static inline` callee is proven to return
//! only them, so a rule can write code under a test that never holds.
//! Also: `{=expression}` in the `match` of a `substitute` entry, worked out from the site's groups and what its guards lent, so
//! an entry can name the elements a slot covers (`{a}\[{=(hex(o) - hex(b)) / 4 + 1}\]`), not every one; and a site's
//! `"declare_above"` may be a whole one-line `static inline` function, for a helper that names what the site captured.
//! And `"spare_local": {"as": name, "like": group}`: a local declared as the one the group names is, whatever its type.
//! Loading and validating rule files (`problems`, `compile_rule`, `files`, `signature`, `_load`, `repairs`) is in
//! `crate::rule_files` (with the JSON reader `crate::json`); the dispatch arms for them are at the end of this file.
//! `apply` takes the rule already compiled: Rust cannot hold Python's `Rule`, so `RuleSpec` carries the same fields as strings
//! (`pattern` is the *unexpanded* `match`, `@IDENT@`/`@INTEGER@` are expanded here as `_expand` does). The Python generator's
//! WRAPPERS build the real `Rule` from the same fields. A pattern pyre cannot compile hands the call back (`None`).
use super::csource::{blank, find, hidden, Hidden};
use super::integer_repair_support::{edit, view, View, IDENT};
use super::pattern_repairs::{close, close_paren, finditer, re, re_m, slice, Edit};
use super::wave3_m_util::strip;
use super::{cs, escape};
use crate::pyre::{Regex, MULTILINE};

type Text = Vec<char>;

/// Backtracks all the searches of one rule on one source may take together before the rule gives up there (`pyre::Meter`).
pub const APPLY_STEP_BUDGET: u64 = 400_000_000;
pub const MAX_BODY: usize = 400_000;
/// The 64-bit integer types `declared_type` kind `int64` accepts.
pub const INT64: &str = r"(?:s64|u64|(?:(?:unsigned|signed)\s+)?long\s+long(?:\s+int)?)";
pub const INTEGER: &str = r"(?:s8|u8|s16|u16|s32|u32|int|short|char|unsigned\s+(?:int|short|char)|signed\s+(?:int|short|char))";

/// The deepest nesting `@PARENS@` and `@BLOCK@` follow.
const BALANCE_DEPTH: usize = 10;

/// A balanced `open ... close` group, as a pattern that cannot backtrack over itself: every repetition starts at an
/// `open`, which the plain run before it cannot hold. `barred` are the characters it never holds.
fn balanced(open: &str, close: &str, barred: &str) -> String {
    let plain = format!("[^{open}{close}{barred}]*");
    let mut group = format!("{open}{plain}{close}");
    for _ in 1..BALANCE_DEPTH {
        group = format!("{open}{plain}(?:{group}{plain})*{close}");
    }
    group
}

/// `_expand`. Added since: `@PARENS@`, one balanced parenthesised group without `;{}`, and `@BODY@`, what stands
/// between the braces of a block, with its own blocks (`\{(?P<body>@BODY@)\}`).
pub fn expand(pattern: &str) -> String {
    let mut out = pattern.replace("@IDENT@", IDENT).replace("@INTEGER@", INTEGER);
    if out.contains("@PARENS@") {
        out = out.replace("@PARENS@", &balanced(r"\(", r"\)", ";{}"));
    }
    if out.contains("@BODY@") {
        let block = balanced(r"\{", r"\}", "");
        out = out.replace("@BODY@", &format!(r"[^{{}}]*(?:{block}[^{{}}]*)*"));
    }
    out
}

/// `@PARAM0@`: the name of the function's first parameter.
pub const PARAMETER: &str = r"@PARAM(\d)@";

/// `text` with each `@PARAMn@` replaced by that parameter's name; `None` when the function has no such
/// parameter, or has it with no name.
fn name_parameters(text: &[char], parameters: &[Text]) -> Option<Text> {
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in finditer(&re(PARAMETER), text, 0, text.len()) {
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        out.extend_from_slice(parameters.get(text[m[2].unwrap()].to_digit(10)? as usize).filter(|p| !p.is_empty())?);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    Some(out)
}

/// The parameters' names in a parameter list, an empty one where a parameter has none.
fn parameter_names(list: &[char]) -> Vec<Text> {
    let (mut parts, mut depth) = (vec![vec![]], 0i32);
    for &c in list {
        match c {
            ',' if depth == 0 => {
                parts.push(vec![]);
                continue;
            }
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ => {}
        }
        parts.last_mut().unwrap().push(c);
    }
    let pointer = re(r"\(\s*\*\s*(\w+)");
    let plain = re(r"[\w*]\s*(?<!\w)([A-Za-z_]\w*)\s*(?:\[[^\]]*\]\s*)*\Z");
    parts
        .iter()
        .map(|p| pointer.search(p, 0).or_else(|| plain.search(p, 0)).map_or(vec![], |m| p[m[2].unwrap()..m[3].unwrap()].to_vec()))
        .collect()
}

/// `_fail_on_repeated_group`.
pub fn fail_on_repeated_group(pattern: &[char]) -> bool {
    let counted = re(r"[+*]|\{\d+(,\d*)?\}");
    let (mut opens, mut repeats): (Vec<usize>, Vec<bool>) = (vec![], vec![]);
    let (mut escaped, mut in_class) = (false, false);
    let mut index = 0;
    while index < pattern.len() {
        let c = pattern[index];
        if escaped {
            escaped = false;
        } else if c == '\\' {
            escaped = true;
        } else if in_class {
            in_class = c != ']';
        } else if c == '[' {
            in_class = true;
        } else if c == '(' {
            opens.push(index);
            repeats.push(false);
        } else if c == ')' && !opens.is_empty() {
            opens.pop();
            let inner = repeats.pop().unwrap();
            let repeated = counted.match_at(slice(pattern, index + 1, pattern.len()), 0).is_some();
            if inner && repeated {
                return true;
            }
            if !repeats.is_empty() && (inner || repeated) {
                *repeats.last_mut().unwrap() = true;
            }
        } else if c == '+' || c == '*' || (c == '{' && counted.match_at(slice(pattern, index, pattern.len()), 0).is_some()) {
            if let Some(last) = repeats.last_mut() {
                *last = true;
            }
        }
        index += 1;
    }
    false
}

/// One `asm_has` entry: `op` alternatives, an optional operand count, and the operand texts `arg0..arg3` that must match.
#[derive(Clone, Debug)]
pub struct AsmItem {
    pub ops: Vec<Text>,
    pub argc: Option<usize>,
    pub args: [Option<Text>; 4],
}

/// `_asm_has(asm, wanted)`.
pub fn asm_has(asm: &[char], wanted: &[AsmItem]) -> bool {
    // read once for a listing: every gated rule of a pass asks about the same one, and matching each of its lines again for
    // each rule was a seventh of the time all the rules took
    let lines = crate::index::cached(asm, "rules.asm_instructions", || std::rc::Rc::new(asm_instructions(asm)));
    lines.iter().any(|(op, args)| {
        wanted.iter().any(|item| {
            item.ops.iter().any(|o| o == op)
                && item.argc.map_or(true, |n| n == args.len())
                && item.args.iter().enumerate().all(|(k, want)| match want {
                    None => true,
                    Some(w) => k < args.len() && args[k] == w.as_slice(),
                })
        })
    })
}

/// Whether the target's conditional branches and the conditions `body` (blanked of comments and strings) states differ in
/// number. A rule that drops a condition declines where they are as many: each condition has its branch, and one of them
/// would be left without. Fewer branches say a condition is not tested; more say the C is not yet the whole structure, so
/// the count proves nothing. A trap's own branch (a `break` within two instructions, as after a division) is no
/// condition's. Without instructions there is nothing to say either way.
fn not_one_branch_per_condition(asm: &[char], body: &[char]) -> bool {
    let lines = crate::index::cached(asm, "rules.asm_instructions", || std::rc::Rc::new(asm_instructions(asm)));
    let text = |op: &[char]| op.iter().collect::<String>();
    let conditional = |op: &str| {
        let op = op.strip_suffix('l').unwrap_or(op);
        matches!(op, "beq" | "bne" | "beqz" | "bnez" | "blez" | "bgtz" | "bltz" | "bgez" | "bc1t" | "bc1f")
    };
    let branches = (0..lines.len())
        .filter(|&i| {
            let (op, args) = &lines[i];
            let always = text(op).starts_with("beq") && args.len() > 2 && text(&args[0]) == "$zero" && text(&args[1]) == "$zero";
            conditional(&text(op)) && !always && !lines[i + 1..].iter().take(2).any(|l| text(&l.0) == "break")
        })
        .count();
    !lines.is_empty() && branches != conditions(body)
}

/// The conditions a body states: each `if`, `while`, `for` with a test, `case`, `?`, and `&` `&` or `||`.
fn conditions(body: &[char]) -> usize {
    let text: String = body.iter().collect();
    let count = |pattern: &str| re(pattern).find_all(body).len();
    let stated = count(r"\bif\s*\(") + count(r"\bfor\s*\([^;()]*(?:\([^;]*\))?[^;()]*;(?!\s*;)") + count(r"\bcase\b") + text.matches('?').count();
    let loops = count(r"\bwhile\s*\(").saturating_sub(count(r"\bwhile\s*\(\s*0\s*\)"));
    stated + loops + text.matches("&&").count() + text.matches("||").count()
}

/// Each instruction of a listing, as `asm_has` compares it: the mnemonic and the operands.
fn asm_instructions(asm: &[char]) -> Vec<(Text, Vec<Text>)> {
    // A listing line is splat's `/* offset address word */ op args` or, as the app's `get_assembly` gives it, `op args`
    // with no prefix: a line with no comment counts when it starts with a mnemonic (a letter first, so a directive such
    // as `.set noreorder`, a `.L` label and a blank line never do, and not the symbol directives `glabel` and kin).
    let line_re = re(r"\*/\s*(?P<op>[a-z][a-z0-9.]*)\s+(?P<args>[^\n]*)$");
    let bare_re = re(r"^\s*(?P<op>[a-z][a-z0-9.]*)\s+(?P<args>[^\n]*)$");
    const SYMBOL_DIRECTIVES: [&str; 7] = ["glabel", "dlabel", "jlabel", "alabel", "endlabel", "enddlabel", "nonmatching"];
    let mut found = vec![];
    for line in super::csource::splitlines(asm) {
        let has_comment = line.windows(2).any(|w| w[0] == '*' && w[1] == '/');
        let Some(m) = (if has_comment { line_re.search(line, 0) } else { bare_re.search(line, 0) }) else { continue };
        if !has_comment && SYMBOL_DIRECTIVES.contains(&line[m[2].unwrap()..m[3].unwrap()].iter().collect::<String>().as_str()) {
            continue;
        }
        let op = line[m[2].unwrap()..m[3].unwrap()].to_vec();
        let args = line[m[4].unwrap()..m[5].unwrap()].split(|&c| c == ',').map(|arg| strip(arg).to_vec()).collect();
        found.push((op, args));
    }
    found
}

/// `members_in_a_row`: `members` are members of the record `base` is or points at, declared one right after another with
/// one scalar type, which is lent as `{type_of:name}`: the reads of them in order are the elements a cursor steps over.
#[derive(Clone, Debug, Default)]
pub struct MembersInARow {
    pub base: String,
    pub members: Vec<String>,
    pub name: Option<String>,
}

/// A `where` guard: `group_equals_any` (`others` = the groups compared with), `group_differs` (`others` = the groups it
/// must differ from, every one), `declared_type`, or `asm_matches` (`asm` = the pattern, `group` and `others` empty).
#[derive(Clone, Debug, Default)]
pub struct Guard {
    /// Require complete explicit header/flags facts and no macro use in the source.
    pub macro_free_context: bool,
    pub equals_any: bool,
    pub differs: bool,
    pub group: String,
    pub others: Vec<String>,
    pub asm: Option<String>,
    /// `unnamed_in_body`, beside `asm_matches`: the first match whose group of this name the body never names.
    pub unnamed: Option<String>,
    /// `holds`, beside `asm_matches`: the first match whose groups, with the site's, make this condition true.
    pub holds: Option<String>,
    /// `number_holds`: a condition over the site's groups and what its earlier `asm_matches` captured (`int_expr`).
    pub number: Option<String>,
    /// `never_written_through`: `group` names a pointer whose pointee the body cannot change.
    pub kept: bool,
    /// `never_read_after`: the local `group` names is not read after the site before it is assigned again.
    pub unread: bool,
    /// `never_read_after` with `"until": "return"`: reads past the `return` that ends the site's block do not count.
    pub until_return: bool,
    /// `group_compares`: the integer literal `group` captured is above (`true`) or at least (`false`) the one `others`
    /// names. A rewrite can be equivalent only for some constants: a `while (j != K)` leaving at `j >= N` is a `for`
    /// skipping `K` only when `K >= N`.
    pub compare: Option<bool>,
    /// `group_compares` with `"op": "=="`: `group` is the literal `others` names plus this (`"plus"`, else 0), as the
    /// subscripts of three stores one after another are.
    pub apart: Option<u64>,
    /// `group_lacks`: the text `group` captured never says this word (a loop body with no `continue`), or, written `{other}`,
    /// the text another group captured.
    pub lacks: Option<String>,
    /// `nearest_keeps`: what the `nearest` match says of `group`'s value holds after the value is set again: an old copy
    /// that the site compares with the new value. Asks nothing of the site.
    pub keeps: bool,
    /// `not_volatile`: nothing declares `group`'s variable `volatile`.
    pub not_volatile: bool,
    /// `declared_as`: how `group`'s declaration reads with the name taken out (`f32 [3]`, `u8 *`), as a pattern for all of it.
    pub declared: Option<String>,
    /// `body_before` and `body_through`.
    pub near: Option<BodyGuard>,
    /// `member_declared_as`: the groups naming a record (or a pointer to one) and its member, and the type wanted.
    pub member_declared: Option<(String, String, String)>,
    /// `derives_from`: the group naming a C++ class or struct, and how its first base's name reads.
    pub derives: Option<String>,
    /// `helper_like`: `group` names a function of the file whose parameter list and body read like this pattern.
    pub helper: Option<String>,
    /// `member_offset`: the groups naming a record type, its member, and the literals that must differ by its offset.
    pub member: Option<MemberOffset>,
    /// `member_at`: the group naming a record variable, the offset worked out, and the name the member is lent under.
    pub member_at: Option<MemberAt>,
    /// `inside_loop`: the site stands in the braces of a `for`, `while` or `do`.
    pub looped: bool,
    /// `float_product`: the integer literal `group` captured is the single-precision product of the two float literals
    /// `others` name: a store of `0x400` that was `0.5f * 2048.0f` before the compiler folded it.
    pub product: bool,
    /// `inside_loop` written `false`: the site stands in no loop's braces.
    pub unlooped: bool,
    /// `called_unprototyped`: the member function pointer `group` ends in is declared with no parameter list wherever the
    /// file or its header declares it (`called_unprototyped`).
    pub unprototyped: bool,
    /// `members_in_a_row`: the groups naming a record variable and members that follow each other in its record.
    pub row: Option<MembersInARow>,
    /// `only_assigned`: the local `group` names is never read: every mention is its declaration or a plain assignment.
    pub assigned_only: bool,
    /// `every_assignment`: how the value of each assignment of the locals `group` names must read (`every_assignment`).
    pub assigned_like: Option<String>,
    /// `only_holds`: the integers the local `group` names is proven never to hold anything but (`only_holds`).
    pub holds_only: Option<Vec<String>>,
    /// `set_before_next_read`: `never_read_after`, and round every loop the site stands in (`set_before_next_read`).
    pub unread_round: bool,
    /// Not a guard a rule writes: every site of a rule with `children.nested` carries it. It always holds, and a match of
    /// such a site that is not taken (a guard refused it, or other text was in the way) does not hide the matches that
    /// start inside it: an outer loop the rule leaves alone still lets it take the loops in it.
    pub gives_way: bool,
    /// `symbol_at`, beside `asm_matches`: (the site group naming a `D_XXXXXXXX` symbol, the asm group naming the base
    /// symbol, the asm group holding the offset). Only a match whose base plus offset is the symbol's address counts.
    pub symbol_at: Option<(String, String, String)>,
    /// `per_call`, beside `asm_matches`: the group naming the function a call of the body calls. The body's Nth call of
    /// it is the listing's Nth `bl` to it, and the match taken is the one that ends there, else the last before it. So
    /// two calls of one thunk each read their own load.
    pub per_call: Option<String>,
    /// `every_call`, beside `per_call`: each `bl` to that function must end a match of its own, so a function that is
    /// also called plainly is left alone.
    pub every_call: bool,
    /// `offset_of_member`: the groups naming a record variable and its member, and the name the offset is lent under.
    pub offset_of: Option<OffsetOf>,
    /// `size_of`: the group naming a variable, and the name the size of its record (or scalar) is lent under.
    pub size_of: Option<(String, String)>,
    /// `helper_parameter`: `group` names a by-value parameter of this type of the helper the site stands in, which the
    /// helper's body names nowhere outside the site, so the site may take it over.
    pub spare_parameter: Option<String>,
    /// `same_at_reads`: the value group `others` names would give at every later read of the local `group` names what it
    /// gave where the local is assigned (`same_at_reads`).
    pub same_at_reads: bool,
}

/// `body_before` (the function's body up to the site), `body_through` (up to the site's end) or `body_around` (all of it
/// but the site, as when another statement must set the local the site takes for itself): whether a pattern,
/// with `{group}` for the site's text as in `asm_matches`, is found there.
#[derive(Clone, Debug)]
pub struct BodyGuard {
    pub pattern: String,
    pub through: bool,
    /// `body_around`: all of the body, the site's own text left out.
    pub around: bool,
    /// `lacks`: the pattern must not be found, and what earlier sites of the rule took is not looked at.
    pub lacks: bool,
}

/// `member_at`: the record that the variable `base` names is, points at or is an array of has a member that starts
/// exactly `offset` bytes in. `offset` is arithmetic (`int_expr`) over the site's groups and what an earlier `asm_matches`
/// of the site captured: `hex(sym) - hex(table)` for a load of `%lo(D_8006BD9F)` beside `extern Row D_8006BD98[];`. The
/// member's name is lent as `{type_of:<name>}`.
#[derive(Clone, Debug)]
pub struct MemberAt {
    pub base: String,
    pub offset: String,
    pub name: String,
    /// How the member's own type must read (`u8`, `s32 \*`), as a pattern for all of it.
    pub kind: Option<String>,
    /// `"inner": true`: an offset that lands in a member that is itself a record (not an array of them) is followed into
    /// it, and the name lent is the path (`pos.x`); `kind` then reads the innermost member.
    pub inner: bool,
}

/// `member_offset`: the literal `offset` captured is the one `from` captured plus the place of member `member` in the
/// record type `record`, as when `*(f32 *)(o + 0xF0)` reads the `x` of the record at `o + 0xC0`.
#[derive(Clone, Debug)]
pub struct MemberOffset {
    pub record: String,
    pub member: String,
    pub from: String,
    pub offset: String,
    /// The group with the type the read is made at, which must be the member's own.
    pub kind: Option<String>,
}

/// `offset_of_member`: the record that the variable `base` names is, points at or is an array of declares `member`
/// at a place that can be worked out. The bytes it starts at are lent as the number `name`, for `{=...}` in the site's
/// templates and its later `number_holds` and `asm_matches`: `D_80151C00[0].fixed` is the byte at `D_{=hex(a) + k:08X}`.
#[derive(Clone, Debug)]
pub struct OffsetOf {
    pub base: String,
    pub member: String,
    pub name: String,
    /// How the member's declaration must read with its name taken out (`s8`, `u8 \[4\]`), as `member_declared_as` reads
    /// it; its named groups are lent as `{type_of:name}`.
    pub kind: Option<String>,
    /// `element`: `member` is an array of records, and the group naming a member of one of them. The number lent is then
    /// where that member of element 0 starts (`G.slots[0].start`), and `kind` reads its declaration.
    pub element: Option<String>,
    /// `stride_as`, beside `element`: the name one element's size is lent under.
    pub stride: Option<String>,
}

/// `per_call`: the match of `pattern` in the listing `code` for the body's call of `callee` at `site` (a site outside
/// the body, a prototype, reads the first call's). Where the body and the listing do not have as many calls (the
/// compiler merged two tails) they cannot be paired, and the first match anywhere is taken, as without `per_call`.
fn call_match(
    pattern: &Regex,
    code: &[char],
    part: &View,
    callee: &[char],
    site: usize,
    every: bool,
    fits: &dyn Fn(&Vec<Option<usize>>) -> bool,
) -> Option<Vec<Option<usize>>> {
    if callee.is_empty() {
        return None;
    }
    let name: String = escape(callee).iter().collect();
    let calls = |text: &[char], from: usize, to: usize, what: String| finditer(&Regex::new(&cs(&what), MULTILINE).unwrap(), text, from, to);
    let listed: Vec<usize> = calls(code, 0, code.len(), format!(r"^bl {name}$")).iter().filter_map(|m| m[1]).collect();
    let written = calls(&part.clean, part.opening, part.end, format!(r"(?<![\w.>]){name}\s*\("));
    // the last match that fits in the listing up to each `bl`, and still holds in the whole listing: a lookahead past the
    // `bl` sees nothing in the cut one
    let whole = |m: &Vec<Option<usize>>| m[0].and_then(|at| pattern.search(code, at)).is_some_and(|w| w[..2] == m[..2]);
    let upto = |end: usize| pattern.find_all(&code[..end]).into_iter().rfind(|m| fits(m) && whole(m));
    if every && !listed.iter().all(|&end| upto(end).is_some_and(|m| m[1] == Some(end))) {
        return None;
    }
    if written.len() != listed.len() {
        return pattern.find_all(code).into_iter().find(fits);
    }
    let nth = written.iter().filter(|m| m[0].is_some_and(|at| at < site)).count();
    upto(*listed.get(nth)?)
}

/// What an expression's `name` stands for: an `asm_matches` capture, else the site's group.
fn group_or_capture(
    code_text: &[char],
    hit: &[Option<usize>],
    names: &std::collections::HashMap<String, usize>,
    captured: &[(String, Text)],
    name: &str,
) -> Option<String> {
    let value = match captured.iter().find(|(n, _)| n == name) {
        Some((_, value)) => &value[..],
        None => group_text(code_text, hit, names, name)?,
    };
    Some(value.iter().collect())
}

/// `{asm:name}` in a template or a prepended line: a named group of the site's `asm_matches` pattern.
/// `{asm:name:f32}` writes the word it captured (`0x41800000`) as the float literal it is (`16.0f`).
pub const ASM_CAPTURE: &str = r"\{asm:([A-Za-z_]\w*)(:f32)?\}";

/// The C literal of a single-precision word, in the fewest digits that read back as it; none for an infinity or a NaN.
fn float_literal(word: &[char]) -> Option<Text> {
    let value = f32::from_bits(u32::try_from(literal(strip(word))?).ok()?);
    value.is_finite().then(|| cs(&format!("{value:?}f")))
}

/// The value of a single-precision literal (`2048.0f`, `.5F`); `None` for a double, an integer or a name.
fn float_value(text: &[char]) -> Option<f32> {
    let (&last, digits) = text.split_last()?;
    let plain = digits.iter().all(|&c| c.is_ascii_digit() || matches!(c, '.' | 'e' | 'E' | '+' | '-'));
    let float = digits.iter().any(|&c| matches!(c, '.' | 'e' | 'E'));
    (matches!(last, 'f' | 'F') && plain && float).then(|| digits.iter().collect::<String>().parse().ok()).flatten()
}

/// Whether every `{asm:name:f32}` of `text` has a word that is a float.
fn floats_hold(text: &[char], captured: &[(String, Text)]) -> bool {
    finditer(&re(ASM_CAPTURE), text, 0, text.len()).iter().filter(|m| m[4].is_some()).all(|m| {
        let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
        captured.iter().any(|(n, value)| *n == name && float_literal(value).is_some())
    })
}

/// `text` with each `{asm:name}` written out; a name nothing captured stays as it is.
fn fill_captures(text: &[char], captured: &[(String, Text)]) -> Text {
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in finditer(&re(ASM_CAPTURE), text, 0, text.len()) {
        let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let Some((_, value)) = captured.iter().find(|(n, _)| *n == name) else { continue };
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        match m[4].and_then(|_| float_literal(value)) {
            Some(float) => out.extend(float),
            None => out.extend_from_slice(value),
        }
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    out
}

/// `@SAME:name@` in `match`: the text an earlier site's edit captured in its group `name`, taken literally.
pub const SAME_MATCH: &str = r"@SAME:([A-Za-z_]\w*)@";
/// `{same:name}` in `replace`: that text.
pub const SAME_TEXT: &str = r"\{same:([A-Za-z_]\w*)\}";

/// `text` with each `slot` (one of the two above) written out from what earlier sites captured, escaped for a pattern
/// when `literal` is off; `None` when no earlier edit captured the name, so the site has nothing to agree with.
fn fill_same(text: &[char], slot: &str, bound: &[(String, Text)], pattern: bool) -> Option<Text> {
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    // `hex({same:name})` inside `{=...}` is left for the arithmetic to read (written out, `hex(3C)` is no name); elsewhere
    // the text is written out, as `0x{same:v}` asks
    let computed: Vec<(usize, usize)> = if pattern { vec![] } else { finditer(&re(COMPUTED), text, 0, text.len()).iter().filter_map(|m| m[0].zip(m[1])).collect() };
    for m in finditer(&re(slot), text, 0, text.len()) {
        let argument = strip(&text[..m[0].unwrap()]).ends_with(&['h', 'e', 'x', '(']);
        if argument && computed.iter().any(|&(a, b)| a <= m[0].unwrap() && m[1].unwrap() <= b) {
            continue;
        }
        let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let value = &bound.iter().find(|(n, _)| *n == name)?.1;
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        if pattern {
            out.extend(escape(value));
        } else {
            out.extend_from_slice(value);
        }
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    Some(out)
}

/// `text` with every written-out `{same:name}` as `1`, for checking a computed template before anything is bound.
pub fn same_as_ones(text: &[char]) -> Text {
    let names = finditer(&re(SAME_TEXT), text, 0, text.len());
    let bound: Vec<(String, Text)> = names.iter().map(|m| (text[m[2].unwrap()..m[3].unwrap()].iter().collect(), vec!['1'])).collect();
    fill_same(text, SAME_TEXT, &bound, false).unwrap_or_else(|| text.to_vec())
}

/// `pattern` with each `{=expression}` as `1`, for checking it before anything is captured.
pub fn numbers_as_ones(pattern: &[char]) -> Text {
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in finditer(&re(COMPUTED), pattern, 0, pattern.len()) {
        out.extend_from_slice(&pattern[at..m[0].unwrap()]);
        out.push('1');
        at = m[1].unwrap();
    }
    out.extend_from_slice(&pattern[at..]);
    out
}

/// The text an earlier site bound to a name arithmetic asks for as `{same:name}` (`same:name` to the lookup).
fn same_value(name: &str, bound: &[(String, Text)]) -> Option<Option<String>> {
    let asked = name.strip_prefix("same:")?;
    Some(bound.iter().find(|(n, _)| n == asked).map(|(_, v)| v.iter().collect()))
}

/// `address(name)` in arithmetic (`int_expr` asks for `address:name`): where the symbol lies that `text(name)` names.
/// Any other name is `text`'s own.
fn or_address(asm: &[char], n: &str, text: impl Fn(&str) -> Option<String>) -> Option<String> {
    match n.strip_prefix("address:") {
        Some(group) => symbol_address(asm, text(group)?.trim()).map(|at| at.to_string()),
        None => text(n),
    }
}

/// Where `symbol` lies, as the target says it. A `D_XXXXXXXX` name is its own address. Any other name is read from the
/// words in splat's `/* offset address word */` prefix: the `lui` of its `%hi(symbol)` and an instruction with its
/// `%lo(symbol)` hold the two halves, the low one signed. A pair written with an addend, `%hi(symbol + 0x12C)` and
/// `%lo(symbol + 0x12C)`, is the address that many bytes on, so the symbol lies the addend below it: the only pairs a
/// function has when it reads data inside a symbol and never the symbol itself. None when the listing has no such pair
/// with words (a symbol reached through `$gp`, a listing without the prefix, a low half whose addend no high half
/// has), or when two pairs disagree.
pub fn symbol_address(asm: &[char], symbol: &str) -> Option<i64> {
    if symbol.is_empty() || !symbol.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return None;
    }
    if let Some(digits) = symbol.strip_prefix("D_").filter(|d| d.len() == 8) {
        if let Ok(at) = i64::from_str_radix(digits, 16) {
            return Some(at);
        }
    }
    let text: String = asm.iter().collect();
    // (addend, high half, low half)
    let mut pairs: Vec<(i64, Option<i64>, Option<i64>)> = vec![];
    for line in text.lines() {
        let Some((prefix, code)) = line.rsplit_once("*/") else { continue };
        let half = [("%hi(", true), ("%lo(", false)].into_iter().find_map(|(mark, upper)| {
            let rest = code.split(mark).nth(1)?.strip_prefix(symbol)?;
            Some((upper, addend(rest.split_once(')')?.0)?))
        });
        let Some((upper, addend)) = half else { continue };
        let word = prefix.split_whitespace().last().filter(|w| w.len() == 8).and_then(|w| i64::from_str_radix(w, 16).ok())?;
        let value = word & 0xFFFF;
        // (the low half is signed: `addiu`, a load's or a store's offset)
        let value = if upper { value << 16 } else { value - ((value & 0x8000) << 1) };
        let at = pairs.iter().position(|p| p.0 == addend).unwrap_or_else(|| {
            pairs.push((addend, None, None));
            pairs.len() - 1
        });
        let slot = if upper { &mut pairs[at].1 } else { &mut pairs[at].2 };
        if slot.is_some_and(|seen| seen != value) {
            return None;
        }
        *slot = Some(value);
    }
    let mut found = pairs.iter().filter_map(|&(addend, high, low)| Some(high? + low? - addend));
    let at = found.next()?;
    found.all(|other| other == at).then_some(at)
}

/// What follows a symbol's name inside `%hi(..)` or `%lo(..)`: nothing (0), or ` + 0x12C`, `+300`, ` - 0x4`. None for
/// anything else, as the rest of a longer name is.
fn addend(rest: &str) -> Option<i64> {
    let rest = rest.trim();
    if rest.is_empty() {
        return Some(0);
    }
    let (sign, digits) = match rest.split_at(1) {
        ("+", digits) => (1, digits.trim()),
        ("-", digits) => (-1, digits.trim()),
        _ => return None,
    };
    let value = match digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        Some(hex) => i64::from_str_radix(hex, 16).ok()?,
        None => digits.parse().ok()?,
    };
    (0..=0x7FFF_FFFF).contains(&value).then_some(sign * value)
}

/// `{type_of:name}` in `replace` or `declare`: what the named group of a `declared_as` or `member_declared_as` type read.
pub const TYPE_CAPTURE: &str = r"\{type_of:([A-Za-z_]\w*)\}";

/// `text` with each `{type_of:name}` written out; `None` when its group took no part in the match (an optional one).
fn fill_types(text: &[char], types: &[(String, Text)]) -> Option<Text> {
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in finditer(&re(TYPE_CAPTURE), text, 0, text.len()) {
        let name: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        out.extend_from_slice(&types.iter().find(|(n, _)| *n == name)?.1);
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    Some(out)
}

/// `{=expression}` in a template: the value it works out to (`int_expr`), `{=expression:x}` as `0x` hexadecimal,
/// `{=expression:X}` as bare upper-case hexadecimal digits and `{=expression:08X}` as those padded with zeros to that
/// width (`D_{=hex(a) + k:08X}`, the symbol at an address worked out from another symbol's).
pub const COMPUTED: &str = r"\{=((?:[^{}:]|\{same:\w+\})+)(?::(x|X|0\d{1,2}X))?\}";

/// `text` with each `{=expression}` worked out; none when one has no value, so the site makes no edit.
fn fill_computed(text: &[char], lookup: &crate::int_expr::Lookup) -> Option<Text> {
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in finditer(&re(COMPUTED), text, 0, text.len()) {
        let expression: String = text[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let value = crate::int_expr::value(&expression, lookup)?;
        out.extend_from_slice(&text[at..m[0].unwrap()]);
        let form: String = m[4].zip(m[5]).map(|(a, b)| text[a..b].iter().collect()).unwrap_or_default();
        out.extend(cs(&match form.as_str() {
            "" => value.to_string(),
            "x" if value < 0 => format!("-0x{:X}", value.unsigned_abs()),
            "x" => format!("0x{value:X}"),
            // digits of a name: a negative address is no name
            _ if value < 0 => return None,
            "X" => format!("{value:X}"),
            padded => format!("{value:0width$X}", width = padded[..padded.len() - 1].parse().ok()?),
        }));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&text[at..]);
    Some(out)
}

/// The `{group}` slots of an `asm_matches` pattern. A name starts with a letter, so a count (`a{2}`) is never one.
const ASM_SLOT: &str = r"\{([A-Za-z_]\w*)\}";

/// The names an `asm_matches` pattern takes from its site.
pub fn asm_slots(pattern: &[char]) -> Vec<String> {
    finditer(&re(ASM_SLOT), pattern, 0, pattern.len()).iter().map(|m| pattern[m[2].unwrap()..m[3].unwrap()].iter().collect()).collect()
}

/// An `asm_matches` pattern with each `{group}` replaced by `value(group)`, taken literally.
pub fn fill_asm_slots(pattern: &[char], value: impl Fn(&str) -> Text) -> Text {
    let (mut out, mut at): (Text, usize) = (vec![], 0);
    for m in finditer(&re(ASM_SLOT), pattern, 0, pattern.len()) {
        out.extend_from_slice(&pattern[at..m[0].unwrap()]);
        let name: String = pattern[m[2].unwrap()..m[3].unwrap()].iter().collect();
        out.extend(escape(&value(&name)));
        at = m[1].unwrap();
    }
    out.extend_from_slice(&pattern[at..]);
    out
}

/// The target's assembly as `asm_matches` reads it: one instruction or label a line, without splat's `/* offset address
/// word */` prefix and with single spaces, so a pattern need not know how the listing was laid out.
pub fn asm_code(asm: &[char]) -> Text {
    let text: String = asm.iter().collect();
    let lines: Vec<String> = text
        .lines()
        .map(|l| l.rsplit("*/").next().unwrap_or("").split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect();
    cs(&lines.join("\n"))
}

/// Where a site reads (`"in"`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Place {
    /// The function's body, the default.
    Body,
    /// The parameter list, between its parentheses.
    Signature,
    /// Everything before the definition's line: the externs and prototypes a change to the body also has to change.
    Declarations,
    /// The definition from the start of its line up to its name: the return type.
    ReturnType,
    /// The bodies of the `static` or `inline` functions of the same file that the function calls.
    Helpers,
    /// The replacement text of the function-like macros of the same file that the function uses.
    Macros,
}

impl Place {
    pub fn named(name: &str) -> Option<Place> {
        match name {
            "body" => Some(Place::Body),
            "signature" => Some(Place::Signature),
            "declarations" => Some(Place::Declarations),
            "return_type" => Some(Place::ReturnType),
            "helpers" => Some(Place::Helpers),
            "macros" => Some(Place::Macros),
            _ => None,
        }
    }
}

#[derive(Clone, Debug)]
pub struct SiteSpec {
    pub pattern: String,
    /// `"in"`: the part of the source the pattern reads.
    pub place: Place,
    pub guards: Vec<Guard>,
    pub template: Text,
    /// `"row_table"`: the site is one read of a flat table at `row * K`, and the table's `extern` gains the dimension.
    pub row_table: Option<RowTable>,
    /// `"drop_unused"`: groups naming locals this site folds away; a declaration nothing else names afterwards goes.
    pub drop_unused: Vec<String>,
    /// `"required"`: the other sites only make sense beside this one, so no child unless it made an edit.
    pub required: bool,
    /// `"declare"`: a local declaration, `{group}`s filled from the site's match, put at the head of the function's body
    /// after its leading declarations (once, however many matches name the same text).
    pub declare: Option<Text>,
    /// `"companion"`: this site's edits only make sense beside another site's, so they alone make no child.
    pub companion: bool,
    /// `"present"`: this site only has to be there (with `required`) and lend its groups to later `@SAME:`s; its
    /// replacement may be the text itself, and alone it makes no child.
    pub present: bool,
    /// `"nearest"`: a pattern, `{group}` standing for the site's text, whose last match before the site lends it its
    /// named groups (`nearest_before`).
    pub nearest: Option<String>,
    /// `"spare_local"`: (the group it is lent as, how its declaration reads), a local of the function that holds nothing
    /// anybody reads at the site (`spare_local`).
    pub spare_local: Option<(String, Spare)>,
    /// `"unset_local"`: (the group it is lent as, how its declaration reads), a local of the function that is read and
    /// that nothing ever sets (`unset_local`).
    pub unset_local: Option<(String, String)>,
    /// `"must_vanish"`: groups naming locals the rule takes apart; no child while the function still uses one.
    pub must_vanish: Vec<String>,
    /// `"inline_reads"`: (local group, value group). The site is the statement assigning the local; every later read of
    /// it in that block is replaced by the value, which reads memory again, as the target does.
    pub inline_reads: Option<(String, String)>,
    /// `"steady": true` in `inline_reads`: the member the value reads cannot change before the last use.
    pub steady: bool,
    /// `"substitute"`: patterns rewritten at every match inside a group's text or in the body around the site.
    pub substitute: Vec<Substitute>,
    /// `"literals"`: the pattern reads string and character literals as written (comments stay blanked).
    pub literals: bool,
    /// `"declare_above"`: a line, filled as `declare` is, put before the function's definition (once for each text, and
    /// not when the file or its header already has it): the `extern` of a name the replacement made.
    pub declare_above: Option<Text>,
    /// `"stage_before_nearest"`: a statement, filled as `declare` is, put on a line of its own before the line the
    /// site's `nearest` match starts (once for each text there, the sites' lines in the order of their edits): what the
    /// site reads computed before the statement that every path to it has passed.
    pub stage: Option<Text>,
    /// `"sort_statements"`: the run of independent statements a group starts, written in another order (`sorted_run`).
    pub sort: Option<SortStatements>,
}

/// How one key of `sort_statements` orders the statements.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortOrder {
    /// As the run first has each text: the statements of one destination come together where its first one stood.
    FirstSeen,
    /// By the text itself (`x`, `y`, `z`).
    Text,
    /// As the function first names each text, which for a local is where it is declared.
    Declared,
    /// A member's name, as its record declares its members (`"of"`: the group naming the record's object).
    Member,
}

impl SortOrder {
    pub fn named(name: &str) -> Option<SortOrder> {
        match name {
            "first_seen" => Some(SortOrder::FirstSeen),
            "text" => Some(SortOrder::Text),
            "declared" => Some(SortOrder::Declared),
            "member" => Some(SortOrder::Member),
            _ => None,
        }
    }
}

/// `"sort_statements"`: `group` (the last thing the site's pattern matches) starts a run of statements that each read as
/// `statement`, with only blanks between them; the site takes the whole run and writes it sorted by the groups of `by`,
/// the first one first, statements that agree staying in their order. `writes` is the group of `statement` naming what a
/// statement writes, and `write` (optional) how each is written again, from the groups of `statement`. A rule's site
/// rewrote one shape of fixed length: a scheduler's order of any number of member updates put back record by record
/// needed a module.
#[derive(Clone, Debug)]
pub struct SortStatements {
    pub group: String,
    pub statement: String,
    /// (the group, its order, `"of"` for a member's)
    pub by: Vec<(String, SortOrder, Option<String>)>,
    pub writes: String,
    pub template: Option<Text>,
}

/// Where `member` stands in the declaration of the record that `base` is or points at; `None` when the record's
/// definition is in neither the file nor its header.
fn member_rank(clean: &[char], header: &[char], (top, end): (usize, usize), base: &[char], member: &[char]) -> Option<usize> {
    let owner = declared_type_text(slice(clean, top, end), base).or_else(|| declared_type_text(slice(clean, 0, top), base))?;
    let owner = re(r"^(?:(?:struct|union) )?([A-Za-z_]\w*)(?: \*)?\Z").search(&cs(&owner), 0).map(|m| cs(&owner)[m[2].unwrap()..m[3].unwrap()].to_vec())?;
    let word = format!(r"(?<![\w.>]){}(?!\w)", escape(member).iter().collect::<String>());
    [clean.to_vec(), blank(header)].iter().find_map(|text| super::rx(&[&cs(&word)], 0).search(&record_body(text, &owner)?, 0).and_then(|m| m[0]))
}

/// `sort_statements`: the run that starts at `from` (where it ends, and its text in the new order). None when fewer
/// than two statements stand there, the run ends before `least` (what the site's own pattern took), the order would
/// change what the program does, a member's record is in neither the file nor its header, or a `write` template would
/// drop a literal.
///
/// The order is free only when no statement reads what another writes, which is asked of the names, not of memory: a
/// statement that calls or steps (`++`, `--`) anything is refused, and so is one that names another's `writes` text
/// anywhere but as its own destination. Two destinations that are pointers to one object are not seen: the library only
/// proposes, and the judge compares the bytes.
#[allow(clippy::too_many_arguments)]
fn sorted_run(spec: &SortStatements, statement: &Regex, source: &[char], clean: &[char], header: &[char], marks: &[Hidden], from: usize, least: usize, (top, end): (usize, usize)) -> Option<(usize, Text)> {
    let mut found: Vec<Vec<Option<usize>>> = vec![];
    let mut at = from;
    loop {
        let next = at + clean[at..end].iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
        let Some(m) = statement.match_at(clean, next) else { break };
        let stop = m[1]?;
        if stop <= next || stop > end {
            break;
        }
        found.push(m);
        at = stop;
    }
    if found.len() < 2 || at < least {
        return None;
    }
    let group = |m: &Vec<Option<usize>>, name: &str| statement.names.get(name).and_then(|&k| Some((m[2 * k]?, m[2 * k + 1]?)));
    let text = |m: &Vec<Option<usize>>, name: &str| group(m, name).map(|(a, b)| strip(&clean[a..b]).to_vec());
    // independent: nothing called or stepped, and no statement names another's destination
    let acts = re(r"(?<!\w)(?!(?:while|sizeof)\b)[A-Za-z_]\w*\s*\(|\+\+|--");
    let written: Vec<Text> = found.iter().map(|m| text(m, &spec.writes)).collect::<Option<_>>()?;
    for m in &found {
        let (a, b) = (m[0]?, m[1]?);
        if acts.search(&clean[a..b], 0).is_some() {
            return None;
        }
        let own = group(m, &spec.writes)?;
        for name in &written {
            if name.is_empty() {
                return None;
            }
            let word = format!(r"(?<![\w.>]){}(?!\w)", escape(name).iter().collect::<String>());
            if finditer(&super::rx(&[&cs(&word)], 0), clean, a, b).iter().any(|w| w[0].is_some_and(|w| w < own.0 || w >= own.1)) {
                return None;
            }
        }
    }
    // each statement's place under each key
    let mut ranks: Vec<Vec<usize>> = vec![vec![]; found.len()];
    for (name, order, of) in &spec.by {
        let texts: Vec<Text> = found.iter().map(|m| text(m, name)).collect::<Option<_>>()?;
        for (k, value) in texts.iter().enumerate() {
            ranks[k].push(match order {
                SortOrder::Member => member_rank(clean, header, (top, end), &text(&found[k], of.as_deref()?)?, value)?,
                SortOrder::FirstSeen => texts.iter().position(|t| t == value)?,
                SortOrder::Text => texts.iter().filter(|t| *t < value).count(),
                SortOrder::Declared => {
                    let word = format!(r"(?<![\w.>]){}(?!\w)", escape(value).iter().collect::<String>());
                    finditer(&super::rx(&[&cs(&word)], 0), clean, top, end).first().and_then(|w| w[0]).unwrap_or(usize::MAX)
                }
            });
        }
    }
    let mut order: Vec<usize> = (0..found.len()).collect();
    order.sort_by(|&a, &b| ranks[a].cmp(&ranks[b]));
    let template_re = re(r"\{(\w+)(?::(strip))?\}");
    let mut out: Text = vec![];
    for (slot, &k) in order.iter().enumerate() {
        let m = &found[k];
        let (a, b) = (m[0]?, m[1]?);
        match &spec.template {
            None => out.extend(carried(source, clean, marks, a, b)),
            Some(template) => {
                if marks.iter().any(|h| !h.comment && h.start < b && a < h.end) {
                    return None;
                }
                let mut done = 0;
                for t in finditer(&template_re, template, 0, template.len()) {
                    out.extend_from_slice(&template[done..t[0]?]);
                    let name: String = template[t[2]?..t[3]?].iter().collect();
                    let (ga, gb) = group(m, &name)?;
                    let piece = carried(source, clean, marks, ga, gb);
                    out.extend_from_slice(if t[4].is_some() { strip(&piece) } else { &piece });
                    done = t[1]?;
                }
                out.extend_from_slice(&template[done..]);
            }
        }
        // the blanks (and whole comments) between the statements stay where they were
        if slot + 1 < found.len() {
            out.extend(carried(source, clean, marks, found[slot][1]?, found[slot + 1][0]?));
        }
    }
    Some((at, out))
}

/// Where a `substitute` entry looks.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Reach {
    /// The text a group of the site captured, as the replacement writes it.
    Group(String),
    /// The body from the site's end.
    After,
    /// The body up to the site.
    Before,
    /// From the site's end to the end of the block the site stands in.
    Block,
    /// The whole body but the site.
    Body,
}

impl Reach {
    pub fn region(name: &str) -> Option<Reach> {
        match name {
            "after" => Some(Reach::After),
            "before" => Some(Reach::Before),
            "block" => Some(Reach::Block),
            "body" => Some(Reach::Body),
            _ => None,
        }
    }
}

/// One `substitute` entry: every match of `pattern` (`{group}` is the site's text, taken literally) in `reach` becomes
/// `template`, whose `{name}` is a group of the entry's own pattern or else of the site. A rule's site could rewrite
/// one shape at one place; a local that takes another name or an expression at each of its uses, any number of them in
/// nested blocks, needed a module (a global copied to a local for one loop, a follower cursor written as its leader).
#[derive(Clone, Debug)]
pub struct Substitute {
    pub reach: Reach,
    pub pattern: String,
    pub template: Text,
    /// `"optional": true`: the site still edits when nothing matched; otherwise an entry with no match leaves it alone.
    pub optional: bool,
}

/// The groups of a `row_table` site: the table's name, the stride `K` and, optionally, the type of a cast the read is
/// written through (it must be the element's).
#[derive(Clone, Debug)]
pub struct RowTable {
    pub table: String,
    pub row: String,
    pub element: Option<String>,
}

/// One accepted `row_table` read: where its edit and its table name start, and what it captured.
struct RowRead {
    start: usize,
    named_at: usize,
    table: Text,
    stride: Text,
    element: Text,
}

/// `nearest`: the last match of `pattern` in `clean[opening..site]` that every path to the site has passed: no block it
/// stands in closes before the site, no case label lies between, and no label a `goto` can reach without passing the match.
/// None when something it captured, or a name in `held` (what the site's own groups put into the pattern), is assigned in
/// between (or before a later `goto` back to such a label).
pub fn nearest_before(clean: &[char], opening: usize, site: usize, pattern: &Regex) -> Option<Vec<Option<usize>>> {
    nearest_before_holding(clean, opening, site, pattern, &[])
}

fn nearest_before_holding(clean: &[char], opening: usize, site: usize, pattern: &Regex, held: &[Text]) -> Option<Vec<Option<usize>>> {
    let hit = finditer(pattern, clean, opening, site).pop()?;
    let (start, end) = (hit[0]?, hit[1]?);
    let between = slice(clean, end, site);
    let mut depth = 0i64;
    for &c in between {
        depth += i64::from(c == '{') - i64::from(c == '}');
        if depth < 0 {
            return None;
        }
    }
    if re(r"\b(?:case|default)\b").search(between, 0).is_some() {
        return None;
    }
    // A label is passed when every `goto` to it comes after the capture, in the capture's own block: each path to the
    // label has then been through the capture too (the label a call moved into both arms leaves above a loop's steps).
    let mut reach = site;
    let close_of = close(clean, opening, '{', '}').filter(|&e| e != 0).unwrap_or(clean.len());
    for label in finditer(&re_m(r"^[ \t]*([A-Za-z_]\w*)[ \t]*:(?!:)"), between, 0, between.len()) {
        let name: String = between[label[2]?..label[3]?].iter().collect();
        let jumps = finditer(&re(&format!(r"\bgoto\s+{name}\s*;")), clean, opening, close_of);
        if jumps.is_empty() {
            return None;
        }
        for jump in jumps {
            let at = jump[0]?;
            if at < end {
                return None;
            }
            let mut depth = 0i64;
            for &c in &clean[end..at] {
                depth += i64::from(c == '{') - i64::from(c == '}');
                if depth < 0 {
                    return None;
                }
            }
            reach = reach.max(at);
        }
    }
    let word = re(r"(?<![\w.>])[A-Za-z_]\w*");
    let captured = (1..hit.len() / 2).filter_map(|k| Some((hit[2 * k]?, hit[2 * k + 1]?)));
    let mut names: Vec<&[char]> = vec![];
    for (a, b) in captured {
        for m in finditer(&word, clean, a.max(start), b) {
            let name = &clean[m[0]?..m[1]?];
            if !names.contains(&name) {
                names.push(name);
            }
        }
    }
    for text in held {
        for m in finditer(&word, text, 0, text.len()) {
            let name = &text[m[0]?..m[1]?];
            if !names.contains(&name) && read_in(&clean[start..end], name) {
                names.push(name);
            }
        }
    }
    let assigned = |name: &[char]| {
        let n: String = escape(name).iter().collect();
        let write = format!(r"(?<![\w.>]){n}\s*(?:(?:<<|>>|[-+*/%&|^])?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{n}(?!\w)");
        super::rx(&[&cs(&write)], 0).search(slice(clean, end, reach), 0).is_some()
    };
    (!names.into_iter().any(assigned)).then_some(hit)
}

/// Whether `text`, a `nearest` match, reads `name`'s value somewhere: not only declares it (`T *name`) or gives it one
/// (`name = e`, `name += e`, `name++`). What the match says of a value it read no longer holds once that is set again; a cursor
/// stepped after the statement that set it, or a local looked up by its declaration, is what such a rule is about.
fn read_in(text: &[char], name: &[char]) -> bool {
    let n: String = escape(name).iter().collect();
    let declared = re(r"(?:\A|[;{}])\s*(?:(?!(?:return|goto|else|case|sizeof)\b)[A-Za-z_]\w*\s+)*(?!(?:return|goto|else|case|sizeof)\b)[A-Za-z_]\w*(?:\s+|\s*\*+\s*)\Z");
    let written = re(r"\A\s*(?:(?:(?:<<|>>|[-+*/%&|^])?=(?!=))|\+\+|--)");
    finditer(&super::rx(&[&cs(&format!(r"(?<![\w.>]){n}(?!\w)"))], 0), text, 0, text.len())
        .into_iter()
        .filter_map(|m| Some((m[0]?, m[1]?)))
        .any(|(a, b)| written.match_at(&text[b..], 0).is_none() && declared.search(&text[..a], 0).is_none())
}

/// `must_vanish`: whether the function names `local` anywhere but in its declaration.
fn still_used(source: &[char], function: &[char], local: &[char]) -> bool {
    let Some(part) = view(source, function) else { return true };
    let body = slice(&part.clean, part.opening, part.end);
    let n: String = escape(local).iter().collect();
    let named = |pattern: &str, flags| finditer(&super::rx(&[&cs(pattern)], flags), body, 0, body.len()).len();
    let declared = named(
        &format!(r"(?:^|(?<=;))[ \t]*(?!(?:return|goto|else|case)\b)(?:\w+[ \t]+)*?[A-Za-z_]\w*[ \t*]+(?:\w+[ \t]*,[ \t*]*)*{n}[ \t]*(?:,[^;=()\n]*)?;"),
        MULTILINE,
    );
    !local.is_empty() && named(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"), 0) > declared
}

/// `source` without the function's declaration of each of `names` that nothing else in the function mentions. Only a
/// line of its own with one plain declarator goes; a `volatile` one stays, since its slot is the point of it.
fn without_unused(source: Text, function: &[char], names: &[Text]) -> Text {
    let mut source = source;
    for name in names {
        let Some(part) = view(&source, function) else { break };
        let n: String = escape(name).iter().collect();
        let body = slice(&part.clean, part.opening, part.end);
        let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
        if finditer(&word, body, 0, body.len()).len() != 1 {
            continue;
        }
        let line = format!(r"^[ \t]*(?:(?:register|const|unsigned|signed|struct)\s+)*(?!return\b)[A-Za-z_]\w*[ \t*]+{n}[ \t]*;[ \t]*\n");
        if let Some(found) = super::rx(&[&cs(&line)], MULTILINE).search(body, 0) {
            let (from, to) = (part.opening + found[0].unwrap(), part.opening + found[1].unwrap());
            source.drain(from..to);
        }
    }
    source
}

fn literal(text: &[char]) -> Option<u64> {
    let text: String = text.iter().collect();
    match text.strip_prefix("0x").or_else(|| text.strip_prefix("0X")) {
        Some(hex) => u64::from_str_radix(hex, 16).ok(),
        None => text.parse().ok(),
    }
}

fn element_type(text: &[char]) -> String {
    let words = text.iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    match words.as_str() {
        "unsigned char" => "u8".into(),
        "signed char" => "s8".into(),
        _ => words,
    }
}

/// Where `[K]` goes into the table's declaration, and `K` as the first read writes it. `None` unless the file declares
/// it once as `extern T NAME[];` (an integer, float or named record type: a float table of 12-byte rows) before the function, the header never names it, and every other mention of the
/// name in the file is one of `reads`, all with one literal stride above 1 and no cast of another type: any other use
/// (`&NAME`, `sizeof`, another stride, the address passed on) would mean something else with rows.
fn row_declaration(clean: &[char], header: &[char], top: usize, name: &[char], reads: &[&RowRead]) -> Option<(usize, Text)> {
    let stride = literal(&reads[0].stride).filter(|&k| k > 1)?;
    let n: String = escape(name).iter().collect();
    let declaration = format!(r"^[ \t]*extern\s+(?:(?:const|volatile)\s+)*(?P<type>{INTEGER}|f32|f64|float|double|[A-Z]\w*)\s+{n}\s*(?P<open>\[)\s*\]\s*;");
    let declaration = super::rx(&[&cs(&declaration)], MULTILINE);
    let found = declaration.search(slice(clean, 0, top), 0)?;
    let group = |g: &str| declaration.names.get(g).and_then(|&k| Some((found[2 * k]?, found[2 * k + 1]?)));
    let (from, to) = group("type")?;
    let declared = element_type(&clean[from..to]);
    if reads.iter().any(|r| literal(&r.stride) != Some(stride) || !r.element.is_empty() && element_type(&r.element) != declared) {
        return None;
    }
    let close = group("open")?.0 + clean[group("open")?.0..top].iter().position(|&c| c == ']')?;
    let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    let other = finditer(&word, clean, 0, clean.len())
        .iter()
        .filter_map(|m| m[0])
        .filter(|&at| !reads.iter().any(|r| r.named_at == at))
        .count();
    if other != 1 || word.search(&blank(header), 0).is_some() {
        return None;
    }
    Some((close + 1, reads[0].stride.clone()))
}

/// The fields of a compiled `Rule` that `apply` reads.
#[derive(Clone, Debug)]
pub struct RuleSpec {
    pub gate: Vec<Vec<AsmItem>>,
    /// The gate `not_one_branch_per_condition`: the target does not branch exactly once for each condition of the body.
    pub condition_without_branch: bool,
    pub sites: Vec<SiteSpec>,
    pub prepend: Option<(Text, Text)>,
    pub all_family: Text,
    /// (family, when_sites_over, max), `{}` in Python when there is no `each`.
    pub each: Option<(Text, usize, usize)>,
    /// `children.require_all_sites`: no child unless every site made an edit.
    pub require_all: bool,
    /// `children.cross`: (family, max), one child for each choice of one edit of every site.
    pub cross: Option<(Text, usize)>,
}

/// The parameter list of the function `part` holds: the text between the parentheses just before its opening brace, as
/// `(start, end)` into `part.clean`. A function-pointer parameter's own parentheses nest inside it.
pub fn signature_span(part: &View) -> Option<(usize, usize)> {
    let head = &part.clean[..part.opening];
    let close = head.iter().rposition(|&c| c == ')')?;
    let mut depth = 0usize;
    for at in (0..=close).rev() {
        match head[at] {
            ')' => depth += 1,
            '(' => {
                depth -= 1;
                if depth == 0 {
                    return Some((at + 1, close));
                }
            }
            _ => {}
        }
    }
    None
}

/// The definition's line up to the function's name, as `(start, end)` into `part.clean`.
fn return_type_span(part: &View, name: &[char], top: usize) -> Option<(usize, usize)> {
    let pattern = format!(r"\b{}\s*\(", escape(name).iter().collect::<String>());
    let hit = super::rx(&[&cs(&pattern)], 0).search(slice(&part.clean, top, part.opening), 0)?;
    Some((top, top + hit[0].unwrap()))
}

/// The bodies of the `static` or `inline` functions defined in `source` that the function calls.
fn helper_spans(part: &View, name: &[char]) -> Vec<(usize, usize)> {
    let body = slice(&part.clean, part.opening, part.end);
    let mut seen: Vec<Text> = vec![name.to_vec()];
    let mut out = vec![];
    for hit in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), body, 0, body.len()) {
        let callee = body[hit[2].unwrap()..hit[3].unwrap()].to_vec();
        if seen.contains(&callee) || out.len() == 8 {
            continue;
        }
        seen.push(callee.clone());
        let Some(helper) = view(&part.source, &callee) else { continue };
        let line = part.clean[..helper.opening].iter().rposition(|&c| matches!(c, ';' | '}')).map_or(0, |p| p + 1);
        if re(r"\b(?:static|inline|__inline__)\b").search(slice(&part.clean, line, helper.opening), 0).is_some() {
            out.push((helper.opening, helper.end));
        }
    }
    out
}

/// The replacement text of each function-like macro of the file that the function body names, continuation lines
/// included: at most 8 of them.
fn macro_spans(part: &View) -> Vec<(usize, usize)> {
    let body = slice(&part.clean, part.opening, part.end);
    let define = re_m(r"^[ \t]*#[ \t]*define[ \t]+([A-Za-z_]\w*)\([^()\n]*\)");
    let mut out = vec![];
    for hit in finditer(&define, &part.clean, 0, part.clean.len()) {
        let name: String = part.clean[hit[2].unwrap()..hit[3].unwrap()].iter().collect();
        if out.len() == 8 || re(&format!(r"\b{name}\s*\(")).search(body, 0).is_none() {
            continue;
        }
        let from = hit[1].unwrap();
        let mut to = from;
        while to < part.clean.len() {
            if part.clean[to] == '\n' && !part.clean[from..to].iter().rev().find(|&&c| c != '\r').is_some_and(|&c| c == '\\') {
                break;
            }
            to += 1;
        }
        out.push((from, to));
    }
    out
}

/// How many blocks a test or a loop decides stand open at the end of `body`. A bare block (`{ T *p = ..; k = ..; }`) always
/// runs, so it is not one: a draft's loop often keeps its first statements in one for the locals.
fn conditional_depth(body: &[char]) -> usize {
    let mut open: Vec<bool> = vec![];
    for (at, c) in body.iter().enumerate() {
        match c {
            '{' => open.push(!matches!(strip(&body[..at]).last(), None | Some(';' | '{' | '}'))),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    open.iter().filter(|decided| **decided).count()
}

/// Whether every loop around `from` sets `name` before it can read it again: the first mention in the innermost
/// loop's body is a plain store at the body's own depth, every loop outside it mentions the name first at that same
/// store, and no loop header names it.
fn set_first_in_every_loop(clean: &[char], opening: usize, from: usize, name: &[char]) -> bool {
    let n: String = escape(name).iter().collect();
    let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    let mut open: Vec<usize> = vec![];
    for at in opening..from {
        match clean[at] {
            '{' => open.push(at),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    let mut store: Option<usize> = None;
    for &brace in open.iter().rev() {
        let head: String = clean[opening..brace].iter().rev().take_while(|&&c| c != '{' && c != '}').collect::<Vec<_>>().into_iter().rev().collect();
        let head = cs(head.trim_end());
        let Some(looped) = re(r"(?:\bdo\s*|\b(?:for|while)\s*\(.*\)\s*)$").search(&head, 0) else { continue };
        if word.search(&head[looped[0].unwrap()..], 0).is_some() {
            return false;
        }
        let body = &clean[brace + 1..from];
        let Some(first) = word.search(body, 0) else { return false };
        let (a, b) = (first[0].unwrap(), first[1].unwrap());
        if let Some(at) = store {
            if brace + 1 + a != at {
                return false;
            }
            continue;
        }
        let depth = conditional_depth(&body[..a]);
        let after = strip(&body[b..body.len().min(b + 8)]);
        let value = body[b..].split(|&c| c == ';').next().unwrap_or(&[]);
        if depth != 0
            || after.first() != Some(&'=')
            || after.get(1) == Some(&'=')
            || !matches!(strip(&body[..a]).last(), None | Some(';' | '{' | '}'))
            || word.search(value, 0).is_some()
        {
            return false;
        }
        store = Some(brace + 1 + a);
    }
    true
}

/// `inside_loop`: whether a block open at `at` is the body of a `for`, `while` or `do`.
fn inside_loop(clean: &[char], opening: usize, at: usize) -> bool {
    let mut blocks: Vec<bool> = vec![];
    for at in opening..at {
        match clean[at] {
            '{' => {
                let head: String = clean[opening..at].iter().rev().take_while(|&&c| c != '{' && c != '}').collect::<Vec<_>>().into_iter().rev().collect();
                blocks.push(re(r"(?:\bdo\s*|\b(?:for|while)\s*\(.*\)\s*)$").search(&cs(head.trim_end()), 0).is_some());
            }
            '}' => {
                blocks.pop();
            }
            _ => {}
        }
    }
    blocks.contains(&true)
}

/// `substitute` with `"region": "block"`: where the block open at `from` closes, `end` when it is the function's own.
fn block_end(clean: &[char], from: usize, end: usize) -> usize {
    let mut depth = 0i64;
    for at in from..end {
        depth += i64::from(clean[at] == '{') - i64::from(clean[at] == '}');
        if depth < 0 {
            return at;
        }
    }
    end
}

/// The declaration a `spare_local` must have: one that reads as a pattern, or as that of the local a group names.
#[derive(Clone, Debug)]
pub enum Spare {
    Type(String),
    Like(String),
}

/// `spare_local`: where the name stands of a local declared at the head of the body, whose declaration reads as `wanted`
/// (`declared_as`'s spelling), that can carry a value at the site `from..to` without a program change: the site does not
/// mention it, nothing reads it afterwards before it is set again, and its address is never taken. A local the function
/// already uses comes first: a value the original staged in one it had shares that local's stack home, where a new
/// local would add one.
fn spare_local(clean: &[char], opening: usize, end: usize, (from, to): (usize, usize), wanted: &str) -> Option<(usize, usize)> {
    let head = (opening + 1, body_head(clean, opening, end));
    let declarations = slice(clean, head.0, head.1);
    let body = slice(clean, opening, end);
    let mut seen: Vec<&[char]> = vec![];
    let mut unused = None;
    // What a name's declaration reads as, and whether its address is taken, do not depend on the site: each is asked once
    // of a source (a site with many matches asked every local again for each, 160 million backtracks on a large function).
    let index = crate::index::of(clean);
    // A `register` local is lent only when no other one is: its value is as dead as any, but the keyword was asked for.
    let mut kept_in_register = None;
    for m in finditer(&re(r"(?<![\w.>])[A-Za-z_]\w*"), clean, head.0, head.1) {
        let (a, b) = (m[0]?, m[1]?);
        let name = &clean[a..b];
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        let spelt: String = name.iter().collect();
        let declared = || declared_type_text(declarations, name);
        let reads = match &index {
            Some(index) => index.cached(&format!("rules.declared\0{opening}\0{end}\0{spelt}"), declared),
            None => declared(),
        };
        if reads.and_then(|reads| reads_as(wanted, &reads)).is_none() {
            continue;
        }
        let statement = &declarations[declarations[..a - head.0].iter().rposition(|&c| c == ';').map_or(0, |i| i + 1)..a - head.0];
        if re(r"\b(?:volatile|static|extern|const)\b").search(statement, 0).is_some() {
            continue;
        }
        let n: String = escape(name).iter().collect();
        let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
        let address = || {
            body.contains(&'&') && super::rx(&[&cs(&format!(r"(?:[^&\w)\]\s]|\breturn)\s*&\s*\(?\s*{n}(?!\w)"))], 0).search(body, 0).is_some()
        };
        let taken = || match &index {
            Some(index) => index.cached(&format!("rules.address_taken\0{opening}\0{end}\0{spelt}"), address),
            None => address(),
        };
        if word.search(slice(clean, from, to), 0).is_some() || taken() || !(never_read_after(clean, opening, end, to, name) || unnamed_before_in_loops(clean, opening, from, &word) && set_before_read(clean, opening, end, to, name)) {
            continue;
        }
        if re(r"\bregister\b").search(statement, 0).is_some() {
            kept_in_register = kept_in_register.or(Some((a, b)));
            continue;
        }
        if finditer(&word, body, 0, body.len()).len() > 1 {
            return Some((a, b));
        }
        unused = unused.or(Some((a, b)));
    }
    unused.or(kept_in_register)
}

/// `unset_local`: where the name stands of the first local declared at the head of the body, whose declaration reads as
/// `wanted` (`declared_as`'s spelling), that the body reads and nothing in it ever sets: no assignment, no step, no
/// address taken. Such a read is a draft's name for a word it could not follow, often a local that only another path
/// sets. Paths are not looked at: a local set anywhere is not lent.
fn unset_local(clean: &[char], opening: usize, end: usize, wanted: &str) -> Option<(usize, usize)> {
    let head = (opening + 1, body_head(clean, opening, end));
    let declarations = slice(clean, head.0, head.1);
    let body = slice(clean, opening, end);
    let mut seen: Vec<&[char]> = vec![];
    for m in finditer(&re(r"(?<![\w.>])[A-Za-z_]\w*"), clean, head.0, head.1) {
        let (a, b) = (m[0]?, m[1]?);
        let name = &clean[a..b];
        if seen.contains(&name) {
            continue;
        }
        seen.push(name);
        if declared_type_text(declarations, name).and_then(|reads| reads_as(wanted, &reads)).is_none() {
            continue;
        }
        let statement = &declarations[declarations[..a - head.0].iter().rposition(|&c| c == ';').map_or(0, |i| i + 1)..a - head.0];
        if re(r"\b(?:static|extern)\b").search(statement, 0).is_some() {
            continue;
        }
        let n: String = escape(name).iter().collect();
        let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
        let set = super::rx(&[&cs(&format!(
            r"(?<![\w.])(?<!->){n}\s*(?:(?:[-+*/%&|^]|<<|>>)?=(?!=)|\+\+|--)|(?:\+\+|--)\s*{n}(?!\w)|(?:[^&\w)\]\s]|\breturn)\s*&\s*\(?\s*{n}(?!\w)"
        ))], 0);
        if set.search(body, 0).is_none() && finditer(&word, body, 0, body.len()).len() > 1 {
            return Some((a, b));
        }
    }
    None
}

/// `never_read_after`: whether the local `name` is never read after `from` before it is assigned again, so that the
/// assignment before `from` can go. An assignment counts in its own block and the blocks inside it, until the next
/// `case` label, and past the end of a block that is a statement of its own (`{ s32 *p = &y; t = a; *p = t; } g(t);`, no
/// arm's or loop's body); a site in a loop, or a later `goto` or label, refuses (another path could reach a read).
pub fn never_read_after(clean: &[char], opening: usize, end: usize, from: usize, name: &[char]) -> bool {
    let end = end.min(clean.len());
    if name.is_empty() || from > end || opening > from {
        return false;
    }
    // Inside a loop the next pass starts over at the body: it too must set the local before it reads it.
    if inside_loop(clean, opening, from) && !set_first_in_every_loop(clean, opening, from, name) {
        return false;
    }
    set_before_read(clean, opening, end, from, name)
}

/// A local or parameter that the function names only in the site `start..stop` (and in its own declaration), and that
/// the site stores before anything else: no other code can read what the site leaves in it, wherever a `goto`, a label
/// or a loop goes. A local whose address is taken, a `static`, `extern` or `volatile` one, one first stored under a
/// condition of the site's own, and a site that a label or `case` leads into are all left to `never_read_after`.
fn only_in_site(clean: &[char], (top, opening, end): (usize, usize, usize), (start, stop): (usize, usize), name: &[char]) -> bool {
    let end = end.min(clean.len());
    let from = start.max(opening);
    if name.is_empty() || !name.iter().all(|&c| c.is_alphanumeric() || c == '_') || start < top || stop > end || from > stop {
        return false;
    }
    if re_m(&format!(r"\b(?:case|default)\b|{LABEL}")).search(&clean[start..stop], 0).is_some() {
        return false;
    }
    let n: String = escape(name).iter().collect();
    let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    let address = super::rx(&[&cs(&format!(r"(?:[^&\w)\]\s]|\breturn)\s*&\s*\(?\s*{n}(?!\w)"))], 0);
    let body = &clean[opening..end];
    if address.search(body, 0).is_some() {
        return false;
    }
    // `s32 j;` and nothing more: an initializer or a list of names counts as another use
    let typed = re(r"[;{}]\s*(?!(?:return|goto|case|else|do|sizeof)\b)[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*[\s*]+$");
    let (mut declared, mut stored) = (false, false);
    for m in finditer(&word, body, 0, body.len()) {
        let (a, b) = (opening + m[0].unwrap(), opening + m[1].unwrap());
        let before = &clean[opening..a];
        if a >= from && a < stop {
            if !stored {
                let after = strip(&clean[b..stop]);
                let store = after.first() == Some(&'=') && after.get(1) != Some(&'=');
                let statement = matches!(strip(before).last(), Some(';' | '{' | '}' | ':'));
                let own_block = clean[from..a].iter().fold(0i64, |d, &c| d + i64::from(c == '{') - i64::from(c == '}')) == 0;
                let value = after.split(|&c| c == ';').next().unwrap_or(&[]);
                if !(store && statement && own_block) || word.search(value, 0).is_some() {
                    return false;
                }
                stored = true;
            }
        } else if typed.search(before, 0).is_some() && strip(&clean[b..end]).first() == Some(&';') {
            let statement = &before[before.iter().rposition(|&c| matches!(c, ';' | '{' | '}')).unwrap_or(0)..];
            if re(r"\b(?:static|extern|volatile)\b").search(statement, 0).is_some() {
                return false;
            }
            declared = true;
        } else {
            return false;
        }
    }
    stored && (declared || word.search(&clean[top..opening], 0).is_some())
}

/// `never_read_after` with `"until": "return"`: whether the block that `from` stands in ends this path by a `return`
/// statement of its own, and nothing from `from` through that `return` reads the local `name` before setting it. What
/// follows the block is another path's, so a function's index that is dead on an early-return branch can count that
/// branch's loop. The `return` must be a statement of the block itself (after `;`, `{` or `}`, not under an `if` or `else`
/// without braces, and not in a block inside); a `goto` or a label on the way refuses, as it does without `until`. A
/// loop around the site does not matter: the `return` leaves it.
pub fn unread_until_return(clean: &[char], opening: usize, end: usize, from: usize, name: &[char]) -> bool {
    let end = end.min(clean.len());
    if name.is_empty() || from > end || opening > from {
        return false;
    }
    let mut depth = 0i64;
    for m in finditer(&re(r"[{}]|\breturn\b"), clean, from, end) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        match clean[a] {
            '{' => depth += 1,
            '}' => depth -= 1,
            _ if depth == 0 && matches!(strip(&clean[opening..a]).last(), Some(';' | '{' | '}')) => {
                let Some(stop) = clean[b..end].iter().position(|&c| c == ';') else { return false };
                return set_before_read(clean, opening, b + stop + 1, from, name);
            }
            _ => {}
        }
        if depth < 0 {
            return false;
        }
    }
    false
}

/// `spare_local` in a loop that has not set the local yet: whether no loop around `from` mentions `word` before it, in
/// its header or its body. The next pass then reaches the site without having read the local, so what the site leaves in
/// it is never seen there; the reads after the site are `set_before_read`'s.
fn unnamed_before_in_loops(clean: &[char], opening: usize, from: usize, word: &Regex) -> bool {
    let mut open: Vec<usize> = vec![];
    for at in opening..from {
        match clean[at] {
            '{' => open.push(at),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    let looped = re(r"(?:\bdo\s*|\b(?:for|while)\s*\(.*\)\s*)$");
    // the outermost loop's text up to the site holds the inner loops' too
    for &brace in &open {
        let start = clean[opening..brace].iter().rposition(|&c| c == '{' || c == '}').map_or(opening, |i| opening + i + 1);
        let head = cs(clean[start..brace].iter().collect::<String>().trim_end());
        if let Some(found) = looped.search(&head, 0) {
            return word.search(&head[found[0].unwrap()..], 0).is_none() && word.search(&clean[brace..from], 0).is_none();
        }
    }
    false
}

/// The straight-line half of `never_read_after`: what follows `from` sets `name` before it reads it.
fn set_before_read(clean: &[char], opening: usize, end: usize, from: usize, name: &[char]) -> bool {
    set_before_read_on(clean, opening, end, from, name, false)
}

/// A label: where a `goto` lands.
const LABEL: &str = r"^[ \t]*(?!default\b)[A-Za-z_]\w*[ \t]*:(?!:)";

/// `set_before_read`, and with `wide` what `set_before_next_read` adds: a declaration of the name in a block is another
/// variable from there on, so it counts as a store, and a `goto` or a label does not refuse, since that guard follows
/// every label itself.
fn set_before_read_on(clean: &[char], opening: usize, end: usize, from: usize, name: &[char], wide: bool) -> bool {
    let end = end.min(clean.len());
    let rest = &clean[from..end];
    // (a label needs a colon: most sources have neither word nor colon, and the pattern walked them for every local asked)
    let may_jump = !wide && (rest.contains(&':') || rest.windows(4).any(|w| w == ['g', 'o', 't', 'o']));
    // (one site asks this of every local it could borrow, from the same place each time)
    let jumps = || re_m(&format!(r"\bgoto\b|{LABEL}")).search(rest, 0).is_some();
    if may_jump && crate::index::cached(clean, &format!("rules.jumps\0{from}\0{end}"), jumps) {
        return false;
    }
    let n: String = escape(name).iter().collect();
    let token = super::rx(&[&cs(&format!(r"[{{}}]|\b(?:case|default)\b|(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    let (mut depth, mut assigned): (i64, Option<i64>) = (0, None);
    // the blocks opened since `from` that are statements of their own (`{ x = ..; }` after `;`, `{`, `}` or a `case`'s
    // colon, not the body of an `if`, `else`, loop or `switch`): what such a block sets, the lines after it see too
    let mut plain: Vec<bool> = vec![];
    // whether `assigned` is a block's own declaration of the name: another variable, gone at the block's end
    let mut shadow = false;
    for m in finditer(&token, rest, 0, rest.len()) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        match rest[a] {
            '{' => {
                depth += 1;
                plain.push(matches!(strip(&clean[opening..from + a]).last(), Some(';' | '{' | '}' | ':')));
            }
            '}' => {
                depth -= 1;
                if assigned.is_some_and(|d| d > depth) {
                    assigned = if plain.last() == Some(&true) && assigned == Some(depth + 1) && !shadow { Some(depth) } else { None };
                }
                plain.pop();
            }
            _ if rest[a..b] != *name => {
                if assigned == Some(depth) {
                    assigned = None;
                }
            }
            _ => {
                let after = strip(&rest[b..rest.len().min(b + 8)]);
                let store = after.first() == Some(&'=') && after.get(1) != Some(&'=');
                // from the body's start, not the site's: the assignment may be the very next statement. A `for`'s first
                // clause runs whatever its test says, when the loop itself starts a statement.
                let before = strip(&clean[opening..from + a]);
                let starts = matches!(before.last(), Some(';' | '{' | '}')) || re(r"[;{}]\s*for\s*\($").search(&before[before.len().saturating_sub(40)..], 0).is_some();
                // a statement right after a label starts one too
                let starts = starts || wide && (before.last() == Some(&':') || re(r":\s*for\s*\($").search(&before[before.len().saturating_sub(40)..], 0).is_some());
                // `s32 j;` at the head of a block: what is read from here to the block's end is that local
                let declared = wide
                    && matches!(after.first(), Some(';' | '=' | ','))
                    && after.get(1) != Some(&'=')
                    && re(r"[;{}]\s*(?!(?:return|goto|case|else|do|sizeof)\b)[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)*[\s*]+$").search(&clean[(from + a).saturating_sub(80).max(opening)..from + a], 0).is_some();
                if declared {
                    shadow = assigned.is_none() || shadow;
                    assigned = assigned.or(Some(depth));
                } else if store && starts {
                    let value = rest[b..].split(|&c| c == ';').next().unwrap_or(&[]);
                    if assigned.is_none() {
                        if super::rx(&[&cs(&format!(r"(?<![\w.]){n}(?!\w)"))], 0).search(value, 0).is_some() {
                            return false;
                        }
                        shadow = false;
                        assigned = Some(depth);
                    }
                } else if assigned.is_none() {
                    return false;
                }
            }
        }
    }
    true
}

/// `set_before_next_read`: whether, wherever control goes once the site `start..from` has run, the local `name` is
/// assigned before it is read: in what follows the site, as `never_read_after` asks, and on the way round every loop the
/// site stands in, from that loop's opening brace up to the site. A loop around the site whose header names the local
/// refuses (its test or step would read what the site left). A `goto` lands on a label, so the same is asked from every
/// label of the function on, and a label inside the site refuses. A declaration of the name in a block counts as a
/// store: from there to the block's end it is another variable. So a
/// site that is itself a loop starting by setting its counter can be given a counter of its own inside other loops, as
/// long as every other loop on the same counter starts by setting it too.
pub fn set_before_next_read(clean: &[char], opening: usize, end: usize, (start, from): (usize, usize), name: &[char]) -> bool {
    let end = end.min(clean.len());
    if name.is_empty() || from > end || start > from || opening > start {
        return false;
    }
    let n: String = escape(name).iter().collect();
    let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    let looped = re(r"(?:\bdo\s*|\b(?:for|while)\s*\(.*\)\s*)$");
    let mut open: Vec<usize> = vec![];
    for at in opening..start {
        match clean[at] {
            '{' => open.push(at),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    for &brace in &open {
        let first = clean[opening..brace].iter().rposition(|&c| c == '{' || c == '}').map_or(opening, |i| opening + i + 1);
        let head = cs(clean[first..brace].iter().collect::<String>().trim_end());
        let Some(found) = looped.search(&head, 0) else { continue };
        if word.search(&head[found[0].unwrap()..], 0).is_some() || !set_before_read_on(clean, opening, start, brace + 1, name, true) {
            return false;
        }
    }
    // a `goto` goes to a label: from each one on, the same question, up to the site when the label stands before it (what
    // follows the site is asked below, whether or not the way passes through it)
    for label in finditer(&re_m(LABEL), clean, opening, end) {
        let at = label[1].unwrap();
        if start <= at && at < from || !set_before_read_on(clean, opening, if at < start { start } else { end }, at, name, true) {
            return false;
        }
    }
    set_before_read_on(clean, opening, end, from, name, true)
}

/// `called_unprototyped`: whether calling `callee` (`p->vt[K].f`) through a `void (*)()` passes its arguments as before.
/// A prototype converts and promotes them another way (a `float` parameter is passed as a `double` without one), so every
/// `(*f)(..)` the file or its header declares must say `()` or `(void)`, and return nothing wider than a scalar or a
/// pointer (a record returned by value takes a hidden first argument). With no such declaration nothing is known.
fn called_unprototyped(clean: &[char], header: &[char], callee: &[char]) -> bool {
    let callee: String = callee.iter().collect();
    let member = callee.rsplit(['.', '>']).next().unwrap_or("").trim();
    if member.is_empty() || !member.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
        return false;
    }
    let declared = re(&format!(r"\(\s*\*+\s*{member}\b[^()]*\)\s*\("));
    let plain = re(r"^\s*(?:void\s*)?\)");
    let scalar = re(r"(?:\*|\b(?:void|s8|u8|s16|u16|s32|u32|s64|u64|f32|f64|int|char|short|long|float|double|unsigned|signed))\s*\Z");
    let mut found = false;
    for text in [clean.to_vec(), blank(header)] {
        for m in finditer(&declared, &text, 0, text.len()) {
            let (from, to) = (m[0].unwrap(), m[1].unwrap());
            let returns = text[..from].iter().rposition(|c| matches!(c, ';' | '{' | '}')).map_or(0, |at| at + 1);
            if plain.search(&text[to..], 0).is_none() || scalar.search(&text[returns..from], 0).is_none() {
                return false;
            }
            found = true;
        }
    }
    found
}

/// `never_written_through`: what a `const` on the pointer parameter `name` needs, read from the blanked body. The name is
/// never part of what is assigned, stepped or address-taken (stepping the pointer itself is fine), and its value never
/// leaves through another name, a call or a `return`: only its pointee is read (`*p`, `p[i]`, `p->m`, `M2C_FIELD(p`) or
/// the pointer compared. A write the body makes through a copy would otherwise compile with a mere warning, a child
/// that is another program.
pub fn never_written_through(body: &[char], name: &[char]) -> bool {
    if name.is_empty() {
        return false;
    }
    let n: String = escape(name).iter().collect();
    let found = |p: String| super::rx(&[&cs(&p)], 0).search(body, 0).is_some();
    let word = format!(r"(?<![\w.>]){n}(?![\w])");
    // `&p`, `(*p)++`, `p[i]++`, `p->m--`, `++*p`, `++p[i]`
    if found(format!(r"(?<![&\w\]])(?<![&\w\]] )&\s*\(?\s*{word}"))
        || found(format!(r"\(\s*\*[^;()]*{word}[^;()]*\)\s*(?:\+\+|--)"))
        || found(format!(r"{word}\s*(?:\[[^\];]*\]|->\s*\w+)(?:\.\w+|\[[^\];]*\])*\s*(?:\+\+|--)"))
        || found(format!(r"(?:\+\+|--)\s*(?:\*[^;=]*{word}|{word}\s*(?:\[|->))"))
    {
        return false;
    }
    let value = super::rx(&[&cs(&format!(r"{word}"))], 0);
    let assign = re(r"(?<![=!<>])(?:<<|>>|[-+*/%|&^])?=(?!=)");
    let call = re(r"(?<![\w.])(?!(?:if|while|for|switch|return|sizeof|M2C_FIELD)\b)[A-Za-z_]\w*\s*\(");
    // does `text` hand the pointer's own value on: a mention that neither reads through it nor compares it
    let leaks = |text: &[char]| {
        finditer(&value, text, 0, text.len()).iter().any(|m| {
            let before: String = text[..m[0].unwrap()].iter().filter(|c| !c.is_whitespace()).collect();
            let after: String = text[m[1].unwrap()..].iter().filter(|c| !c.is_whitespace()).collect();
            let reads = before.ends_with('*') && !before.ends_with("**")
                || before.ends_with("*(") || before.ends_with("*++") || before.ends_with("*--")
                || before.ends_with("M2C_FIELD(")
                || after.starts_with('[') || after.starts_with("->") || after.starts_with("++[") || after.starts_with("--[");
            !reads
        })
    };
    for statement in body.split(|&c| matches!(c, ';' | '{' | '}')) {
        if value.search(statement, 0).is_none() {
            continue;
        }
        if let Some(m) = assign.search(statement, 0) {
            let target = &statement[..m[0].unwrap()];
            // the target of `T *d = p;` and `x = *p;` may not name the pointer, save as the pointer itself
            let bare = strip(target).len() == name.len() && strip(target) == name;
            if !bare && value.search(target, 0).is_some() {
                return false;
            }
            if leaks(&statement[m[1].unwrap()..]) && !bare {
                return false;
            }
        }
        for m in finditer(&call, statement, 0, statement.len()) {
            if leaks(&statement[m[1].unwrap()..]) {
                return false;
            }
        }
        if re(r"^\s*return\b").search(statement, 0).is_some() && leaks(statement) {
            return false;
        }
    }
    true
}

/// `declared_type` kind `byte_array`: the file declares `name` as `extern u8 name[];` (or `s8`, `char`) before the
/// function, so `name[K]` is the byte `K` past it.
fn file_byte_array(declarations: &[char], name: &[char]) -> bool {
    let types = r"(?:s8|u8|char|signed\s+char|unsigned\s+char)";
    let pattern = format!(r"^[ \t]*extern\s+(?:(?:const|volatile)\s+)*{types}\s+{}\s*\[\s*\]\s*;", escape(name).iter().collect::<String>());
    super::rx(&[&cs(&pattern)], MULTILINE).search(declarations, 0).is_some()
}

/// `declared_as`: whether the function (its parameters too), else the file before it, declares `name` with a type that
/// reads as `wanted` once the name is taken out: the base type, its stars and its dimensions, `u8 *`, `f32 [3]`, `s32`.
/// With what the named groups of `wanted` read, as for `member_declared_like`; `None` when it reads otherwise.
fn declared_like(clean: &[char], (top, end): (usize, usize), wanted: &str, name: &[char]) -> Option<Vec<(String, Text)>> {
    let (reads, volatile) = declaration_of(slice(clean, top, end), name).or_else(|| declaration_of(slice(clean, 0, top), name))?;
    // (a `volatile` variable reads as one: a pattern for a plain type does not take it, and `{type_of:...}` keeps the word)
    reads_as(wanted, &if volatile { format!("volatile {reads}") } else { reads })
}

/// `not_volatile`: no declaration in the file that names `name` says `volatile` (of it or of what it points at).
fn not_volatile(clean: &[char], name: &[char]) -> bool {
    let n: String = escape(name).iter().collect();
    !name.is_empty() && super::rx(&[&cs(&format!(r"\bvolatile\b[^;{{}}()=]*?(?<![\w.>]){n}(?!\w)"))], 0).search(clean, 0).is_none()
}

/// `helper_like`: the parameter list and body of the `static` or `inline` function `name` of the file, as one line with
/// single spaces and without comments (`(u16 **slot) { u16 *e = *slot; return e; }`), read as `wanted`, all of it.
fn helper_like(part: &View, wanted: &str, name: &[char]) -> Option<Vec<(String, Text)>> {
    let helper = view(&part.source, name)?;
    let (from, to) = signature_span(&helper)?;
    let line = helper.clean[..from].iter().rposition(|&c| matches!(c, ';' | '}')).map_or(0, |p| p + 1);
    re(r"\b(?:static|inline|__inline__)\b").search(slice(&helper.clean, line, from), 0)?;
    // a literal is blank in `clean`: a body with one would read as another body
    if hidden(&part.source).iter().any(|h| !h.comment && from <= h.start && h.start < helper.end) {
        return None;
    }
    let text = |a: usize, b: usize| slice(&helper.clean, a, b).iter().collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ");
    reads_as(wanted, &format!("({}) {}", text(from, to), text(helper.opening, helper.end)))
}

fn reads_as(wanted: &str, reads: &str) -> Option<Vec<(String, Text)>> {
    let (wanted, reads) = (Regex::new(&cs(&format!(r"(?:{wanted})\Z")), 0).ok()?, cs(reads));
    let m = wanted.match_at(&reads, 0)?;
    let named = wanted.names.keys().filter_map(|name| Some((name.clone(), strip(group_text(&reads, &m, &wanted.names, name)?).to_vec())));
    Some(named.filter(|(_, read)| !read.is_empty()).collect())
}

/// Whether `name` is a global: the function neither declares it nor takes it, and the file declares it above (or it is
/// named by its address). A store to one is seen after the function, so "nothing reads it again" cannot be said of it.
fn a_global(clean: &[char], (top, end): (usize, usize), name: &[char]) -> bool {
    declared_type_text(slice(clean, top, end), name).is_none() && (name.starts_with(&['D', '_']) || declared_type_text(slice(clean, 0, top), name).is_some())
}

/// The first declaration of `name` in `text` with the name taken out: the base type, its stars and its dimensions.
pub fn declared_type_text(text: &[char], name: &[char]) -> Option<String> {
    declaration_of(text, name).map(|(reads, _)| reads)
}

/// `declared_type_text`, and whether `volatile` stands before the type it read (`volatile u32 a, r;`).
fn declaration_of(text: &[char], name: &[char]) -> Option<(String, bool)> {
    let n: String = escape(name).iter().collect();
    let earlier = r"(?:\**\s*\w+(?:\s*\[[^\];]*\])*(?:\s*=\s*[^;,(){}]*)?\s*,\s*)*";
    let declaration = format!(
        r"(?<![\w.>])(?!(?:return|else|goto|case|extern|static|register|const|volatile)\b)((?:(?:unsigned|signed|struct|union|enum|long)\s+)*[A-Za-z_]\w*)(?:\s+|(?=\*)){earlier}(\**)\s*(?<!\w){n}\s*((?:\[[^\];]*\]\s*)*)[;,=)]"
    );
    let m = super::rx(&[&cs(&declaration)], 0).search(text, 0)?;
    let part = |k: usize| text[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect::<String>();
    let (base, stars, sizes) = (part(1), part(2), part(3));
    let mut reads = base.split_whitespace().collect::<Vec<_>>().join(" ");
    for more in [stars, sizes.split_whitespace().collect::<String>()] {
        if !more.is_empty() {
            reads = format!("{reads} {more}");
        }
    }
    let before = &text[..m[0].unwrap()];
    let volatile = re(r"\bvolatile\s+(?:(?:const|register|static|extern)\s+)*\Z").search(&before[before.len().saturating_sub(64)..], 0).is_some();
    Some((reads, volatile))
}

/// `member_declared_as`: whether the record that `base` points at (or is) declares `member` with a type that reads as
/// `wanted`. `None` when the record's definition is in neither the file nor its header, or declares no such member itself.
/// `base` is a variable, or a variable followed by members (`craft->hull`, `o.body`): the record the last of them is or
/// points at, each one looked up in the record before it.
fn member_declared_like(clean: &[char], header: &[char], (top, end): (usize, usize), base: &[char], member: &[char], wanted: &str) -> Option<Vec<(String, Text)>> {
    if base.is_empty() || member.is_empty() {
        return None;
    }
    // `((R *)v)` or `(R *)v`: the record is the one the cast names, whatever `v` is declared
    let cast = re(r"^\s*(\(\s*)?\(\s*(?:(?:struct|union)\s+)?([A-Za-z_]\w*)\s*\*\s*\)\s*[A-Za-z_]\w*(?(1)\s*\))\s*\Z").search(base, 0);
    // `v->a->b` or `v.a`: a chain of members, each a record or a pointer to one, is the record its last member is
    let spaceless: Text = base.iter().copied().filter(|c| !c.is_whitespace()).collect();
    let chain = re(r"^([A-Za-z_]\w*)((?:(?:->|\.)[A-Za-z_]\w*)*)\Z").search(&spaceless, 0);
    // `R *` or `struct R`: one record, not an array of them or a pointer to a pointer
    let record = |reads: &str| re(r"^(?:(?:struct|union) )?([A-Za-z_]\w*)(?: \*)?\Z").search(&cs(reads), 0).map(|m| cs(reads)[m[2].unwrap()..m[3].unwrap()].to_vec());
    let texts = [clean.to_vec(), blank(header)];
    let (mut owner, links): (Text, &[char]) = match (cast, &chain) {
        (Some(m), _) => (base[m[4]?..m[5]?].to_vec(), &[]),
        (None, Some(chain)) => {
            let (base, links) = (&spaceless[chain[2]?..chain[3]?], &spaceless[chain[4]?..chain[5]?]);
            let owner = declared_type_text(slice(clean, top, end), base).or_else(|| declared_type_text(slice(clean, 0, top), base))?;
            (record(&owner)?, links)
        }
        _ => return None,
    };
    for link in re(r"[A-Za-z_]\w*").find_all(links) {
        owner = record(&texts.iter().find_map(|text| record_member(text, &owner, &links[link[0]?..link[1]?]))?)?;
    }
    reads_as(wanted, &texts.iter().find_map(|text| record_member(text, &owner, member).or_else(|| bit_field(text, &owner, member)))?)
}

/// How `member_declared_as` reads a bit-field: `u8 : 1 at 0x28 bit 5 mask 0x20`, its unit's type, its width, and (when the record's
/// members before it can be placed) the byte that holds it, its lowest bit there and all the bits it takes. The first field of a unit has the low
/// bits, as on every little-endian target: the mask is not a big-endian one's. A field in two bytes has no place, and neither
/// has one where compilers differ: past the end of its unit, or beside a field of another unit.
fn bit_field(text: &[char], record: &[char], member: &[char]) -> Option<String> {
    let member: String = member.iter().collect();
    let body = record_body(text, record)?;
    let declared = re(r"^((?:(?:unsigned|signed)\s+)?[A-Za-z_]\w*)\s+([A-Za-z_]\w*)\s*:\s*(\w+)\Z");
    let more = re(r"^([A-Za-z_]\w*)\s*:\s*(\w+)\Z");
    let part = |t: &[char], m: &[Option<usize>], k: usize| -> String { t[m[2 * k].unwrap()..m[2 * k + 1].unwrap()].iter().collect() };
    let mut bits = Some(0u64); // where the next member may start; none once a member of unknown size was passed
    let mut unit = None; // the size in bits of the unit the previous bit-field stands in
    for statement in body.split(|c| *c == ';') {
        let statement = strip(statement);
        if statement.is_empty() {
            continue;
        }
        if !statement.contains(&':') {
            unit = None;
            bits = bits.and_then(|at| plain_members(text, statement, at));
            continue;
        }
        let mut ty = String::new();
        for (k, one) in statement.split(|c| *c == ',').enumerate() {
            let one = strip(one);
            let (name, width) = if k == 0 {
                let m = declared.search(one, 0)?;
                ty = part(one, &m, 1).split_whitespace().collect::<Vec<_>>().join(" ");
                (part(one, &m, 2), part(one, &m, 3))
            } else {
                let m = more.search(one, 0)?;
                (part(one, &m, 1), part(one, &m, 2))
            };
            let width = literal(&cs(&width)).filter(|w| *w > 0)?;
            let size = super::member_run_pointer_view::scalar_size(&ty, "").map(|bytes| bytes as u64 * 8);
            let at = bits.zip(size).and_then(|(at, size)| {
                (unit.is_none_or(|before| before == size) && at % size + width <= size).then_some(at)
            });
            if name == member {
                let place = at.filter(|at| at % 8 + width <= 8).map(|at| format!(" at 0x{:X} bit {} mask 0x{:X}", at / 8, at % 8, ((1u64 << width) - 1) << (at % 8)));
                return Some(format!("{ty} : {width}{}", place.unwrap_or_default()));
            }
            unit = size;
            bits = at.map(|at| at + width);
        }
    }
    None
}

/// The bit after the plain members `statement` declares (`u8 a[4], *b`), the first of them starting at bit `at` or later.
/// `None` when the size of one is not known. A record inside another is placed only when a word aligns it anyway: some
/// compilers align every record to a word.
fn plain_members(text: &[char], statement: &[char], at: u64) -> Option<u64> {
    let first = re(r"^((?:(?:const|volatile|unsigned|signed|struct|long)\s+)*[A-Za-z_]\w*)(?=[\s*])").search(statement, 0)?;
    let ty: String = statement[first[2]?..first[3]?].iter().collect::<String>().split_whitespace().filter(|w| !matches!(*w, "const" | "volatile")).collect::<Vec<_>>().join(" ");
    let declarator = re(r"^(\**)\s*(?:(?:const|volatile)\s+)?[A-Za-z_]\w*\s*((?:\[\s*\w+\s*\]\s*)*)\Z");
    let mut bytes = at.div_ceil(8);
    for one in statement[first[3]?..].split(|c| *c == ',') {
        let one = strip(one);
        let m = declarator.search(one, 0)?;
        let stars: String = one[m[2]?..m[3]?].iter().collect();
        let (size, align) = match super::member_run_pointer_view::scalar_size(&ty, &stars) {
            Some(size) => (size as u64, size as u64),
            None => (record_size(text, &cs(ty.strip_prefix("struct ").unwrap_or(&ty)))?, 4),
        };
        let mut count = 1u64;
        for n in re(r"\w+").find_all(&one[m[4]?..m[5]?]) {
            count = count.checked_mul(literal(&one[m[4]? + n[0]?..m[4]? + n[1]?])?)?;
        }
        bytes = bytes.div_ceil(align) * align + size.checked_mul(count)?;
    }
    bytes.checked_mul(8)
}

/// The size of a record that holds plain members only, one of them a word; `None` for any other.
fn record_size(text: &[char], record: &[char]) -> Option<u64> {
    let body = record_body(text, record)?;
    let word = re(r"\*|\b(?:s32|u32|int|f32|float|long)\b");
    // a record that holds itself does not compile; a pointer to one has a size of its own
    let inner = super::rx(&[&cs(&format!(r"\b{}\b\s*(?!\s*\*)", escape(record).iter().collect::<String>()))], 0);
    if body.contains(&':') || word.search(&body, 0).is_none() || inner.search(&body, 0).is_some() {
        return None;
    }
    let end = body.split(|c| *c == ';').map(strip).filter(|s| !s.is_empty()).try_fold(0, |at, s| plain_members(text, s, at))?;
    Some((end / 8).div_ceil(4) * 4)
}

/// What the struct whose tag or typedef name is `record` declares between its braces; `None` for a union, which has no order,
/// and for a record with another written inside it.
fn record_body(text: &[char], record: &[char]) -> Option<Text> {
    let (opening, named) = (re(r"\bstruct\s*([A-Za-z_]\w*)?\s*\{"), re(r"\s*(__attribute__\s*\(\(\s*\w+\s*\)\)\s*)?([A-Za-z_]\w*)"));
    opening.find_all(text).iter().find_map(|m| {
        let open = m[1]? - 1;
        let close = super::update_chain_block_local::matching(text, open)?;
        let tag = m[2].map(|a| &text[a..m[3].unwrap()]);
        let after = named.match_at(text, close + 1);
        let marked = after.as_ref().is_some_and(|n| n[2].is_some());
        let after = after.map(|n| &text[n[4].unwrap()..n[5].unwrap()]);
        let body = &text[open + 1..close];
        // a packed (or otherwise marked) record is laid out like any other only while it is all bit-fields
        if marked && body.split(|c| *c == ';').any(|s| !strip(s).is_empty() && !s.contains(&':')) {
            return None;
        }
        ((tag == Some(record) || after == Some(record)) && !body.contains(&'{')).then(|| body.to_vec())
    })
}

/// Where the function that `at` stands in starts: after the last declaration or definition before it that has ended.
fn helper_start(clean: &[char], at: usize) -> usize {
    let (mut depth, mut from) = (0i64, 0);
    for (k, c) in clean[..at].iter().enumerate() {
        depth += i64::from(*c == '{') - i64::from(*c == '}');
        if depth == 0 && matches!(c, ';' | '}') {
            from = k + 1;
        }
    }
    from
}

/// `helper_parameter`: whether `name` is a parameter of the function around the site, declared as `kind` reads (the name
/// taken out), that its body names nowhere but in the site. A global of the same name, or a later read, says no: the
/// caller would see the change, or the read would.
fn spare_parameter(clean: &[char], (start, end): (usize, usize), name: &[char], kind: &str) -> bool {
    if name.is_empty() {
        return false;
    }
    let from = helper_start(clean, start);
    let Some(opening) = clean[from..start].iter().position(|&c| c == '{').map(|k| from + k) else { return false };
    let mut depth = 0i64;
    let Some(close) = clean[opening..].iter().position(|&c| {
        depth += i64::from(c == '{') - i64::from(c == '}');
        depth == 0
    }) else {
        return false;
    };
    let close = opening + close;
    let head: String = clean[from..opening].iter().collect();
    let Some(list) = head.rfind(')').and_then(|r| head[..r].rfind('(').map(|l| &head[l + 1..r])) else { return false };
    let word = escape(name).iter().collect::<String>();
    let named = list.split(',').any(|parameter| {
        let text = cs(&parameter.split_whitespace().collect::<Vec<_>>().join(" "));
        re(&format!(r"^(.*?[\s*]){word}\Z")).search(&text, 0).is_some_and(|m| {
            reads_as(kind, strip(&text[m[2].unwrap()..m[3].unwrap()]).iter().collect::<String>().as_str()).is_some()
        })
    });
    let mention = re(&format!(r"(?<![\w.>]){word}(?!\w)"));
    named && close >= end && mention.search(&clean[opening..start], 0).is_none() && mention.search(&clean[end..close], 0).is_none()
}

/// The first base of the C++ class or struct `record`: `B` of `struct D : public B {`.
fn base_of(text: &[char], record: &[char]) -> Option<String> {
    let head = re(&format!(r"\b(?:struct|class)\s+{}\s*:\s*(?:(?:public|protected|private|virtual)\s+)*([A-Za-z_]\w*)\s*[,{{]", escape(record).iter().collect::<String>()));
    head.search(text, 0).map(|m| slice(text, m[2].unwrap(), m[3].unwrap()).iter().collect())
}

/// The type of `member` in the struct or union whose tag or typedef name is `record`, its nested records left out.
fn record_member(text: &[char], record: &[char], member: &[char]) -> Option<String> {
    let (opening, named) = (re(r"\b(?:struct|union)\s*([A-Za-z_]\w*)?\s*\{"), re(r"\s*([A-Za-z_]\w*)"));
    opening.find_all(text).iter().find_map(|m| {
        let open = m[1]? - 1;
        let close = super::update_chain_block_local::matching(text, open)?;
        let tag = m[2].map(|a| &text[a..m[3].unwrap()]);
        let after = named.match_at(text, close + 1).map(|n| &text[n[2].unwrap()..n[3].unwrap()]);
        if tag != Some(record) && after != Some(record) {
            return None;
        }
        let mut depth = 0i64;
        let own: Text = text[open + 1..close]
            .iter()
            .map(|&c| {
                depth += i64::from(c == '{');
                let kept = depth == 0;
                depth -= i64::from(c == '}');
                if kept { c } else { ' ' }
            })
            .collect();
        declared_type_text(&own, member)
    })
}

/// A record's members as (name, type, stars, offset, element size), then its size and alignment, for records `layout`
/// cannot read: members that are records themselves, and array lengths written as arithmetic (`u8 pad[0x50 - 0x10]`).
/// None for a union, a bit-field, a function pointer or a type of unknown size.
type Members = Vec<(String, String, String, i64, i64)>;
fn member_layout(text: &[char], record: &str, depth: usize) -> Option<(Members, i64, i64)> {
    let body = record_body(text, &cs(record))?;
    if depth > 3 || body.contains(&':') || body.contains(&'(') {
        return None;
    }
    let first = re(r"^((?:(?:const|volatile|unsigned|signed|struct|long)\s+)*[A-Za-z_]\w*)(?=[\s*])");
    let declarator = re(r"^(\**)\s*(?:(?:const|volatile)\s+)?([A-Za-z_]\w*)\s*((?:\[[^\[\]]+\]\s*)*)\Z");
    let dimension = re(r"\[([^\[\]]+)\]");
    let (mut out, mut at, mut widest): (Members, i64, i64) = (vec![], 0, 1);
    for statement in body.split(|c| *c == ';').map(strip).filter(|s| !s.is_empty()) {
        let head = first.search(statement, 0)?;
        let ty: String = statement[head[2]?..head[3]?].iter().collect::<String>().split_whitespace().filter(|w| !matches!(*w, "const" | "volatile")).collect::<Vec<_>>().join(" ");
        for one in statement[head[3]?..].split(|c| *c == ',') {
            let one = strip(one);
            let m = declarator.search(one, 0)?;
            let stars: String = one[m[2]?..m[3]?].iter().collect();
            let name: String = one[m[4]?..m[5]?].iter().collect();
            let (size, align) = match super::member_run_pointer_view::scalar_size(&ty, &stars) {
                Some(size) => (size, size),
                None => {
                    let (_, size, align) = member_layout(text, ty.strip_prefix("struct ").unwrap_or(&ty), depth + 1)?;
                    (size, align)
                }
            };
            let dims = &one[m[6]?..m[7]?];
            let mut count = 1i64;
            for d in dimension.find_all(dims) {
                let expression: String = dims[d[2]?..d[3]?].iter().collect();
                count = count.checked_mul(crate::int_expr::value(&expression, &|_: &str| None).filter(|&n| n > 0)?)?;
            }
            at = (at + align - 1) / align * align;
            widest = widest.max(align);
            out.push((name, ty.clone(), stars, at, size));
            at = at.checked_add(size.checked_mul(count)?)?;
        }
    }
    Some((out, (at + widest - 1) / widest * widest, widest))
}

/// The members of the record type `record` as `layout` reads them, else as `member_layout` does.
fn record_members(text: &[char], record: &str) -> Option<Members> {
    super::member_run_pointer_view::layout(&text.iter().collect::<String>(), record).or_else(|| member_layout(text, record, 0).map(|r| r.0))
}

/// `members_in_a_row`: the scalar type `members` share when each starts where the one before ends, in the record the
/// variable `base` is, points at or is an array of. None for another order, a gap, another type, a pointer or an array.
fn members_in_a_row(clean: &[char], header: &[char], (top, end): (usize, usize), base: &[char], members: &[&[char]]) -> Option<String> {
    if base.is_empty() || members.is_empty() {
        return None;
    }
    let owner = cs(&declared_type_text(slice(clean, top, end), base).or_else(|| declared_type_text(slice(clean, 0, top), base))?);
    let record: String = re(r"^(?:struct )?([A-Za-z_]\w*)(?: \*| \[[^\]]*\])?\Z").search(&owner, 0).map(|m| owner[m[2].unwrap()..m[3].unwrap()].iter().collect())?;
    [clean.to_vec(), blank(header)].iter().find_map(|text| {
        let fields = record_members(text, &record)?;
        let first: String = members[0].iter().collect();
        let at = fields.iter().position(|f| f.0 == first)?;
        let run = fields.get(at..at + members.len())?;
        let (_, ty, _, start, size) = run[0].clone();
        let in_order = run.iter().zip(members).enumerate().all(|(k, (field, member))| {
            field.0 == member.iter().collect::<String>() && field.1 == ty && field.2.is_empty() && field.3 == start + size * k as i64 && field.4 == size
        });
        // (an array reads as its element in the layout: the declaration says which it is)
        let plain = members.iter().all(|member| record_member(text, &cs(&record), member).is_none_or(|reads| !reads.contains('[')));
        (in_order && plain).then_some(ty)
    })
}

/// `offset_of_member` with `element`: where member `element` of element 0 of the record array `member` starts in the
/// record the variable `base` is, points at or is an array of, the size of one element, and what `kind` reads.
fn element_member(clean: &[char], header: &[char], (top, end): (usize, usize), base: &[char], member: &[char], element: &[char], kind: Option<&str>) -> Option<(u64, u64, Vec<(String, Text)>)> {
    if base.is_empty() || member.is_empty() || element.is_empty() {
        return None;
    }
    let owner = cs(&declared_type_text(slice(clean, top, end), base).or_else(|| declared_type_text(slice(clean, 0, top), base))?);
    let record: String = re(r"^(?:struct )?([A-Za-z_]\w*)(?: \*| \[[^\]]*\])?\Z").search(&owner, 0).map(|m| owner[m[2].unwrap()..m[3].unwrap()].iter().collect())?;
    let (member, element): (String, String) = (member.iter().collect(), element.iter().collect());
    [clean.to_vec(), blank(header)].iter().find_map(|text| {
        let (_, inner, stars, offset, stride) = record_members(text, &record)?.into_iter().find(|f| f.0 == member)?;
        if !stars.is_empty() {
            return None;
        }
        let (_, ty, stars, within, _) = record_members(text, inner.strip_prefix("struct ").unwrap_or(&inner))?.into_iter().find(|f| f.0 == element)?;
        let lent = match kind {
            Some(wanted) => {
                let owner = cs(inner.strip_prefix("struct ").unwrap_or(&inner));
                let reads = record_member(text, &owner, &cs(&element)).unwrap_or_else(|| if stars.is_empty() { ty.clone() } else { format!("{ty} {stars}") });
                reads_as(wanted, &reads)?
            }
            None => vec![],
        };
        Some((u64::try_from(offset + within).ok()?, u64::try_from(stride).ok()?, lent))
    })
}

/// `offset_of_member`: where `member` starts in the record the variable `base` is, points at or is an array of (`R v`,
/// `R *v`, `R v[]`), a `typedef struct` of the file or its header with members of known size, and what the named groups
/// of `kind` read in the member's declaration (`reads_as`, as for `member_declared_as`). None when the record or the
/// member is not found, a member before it has no known size, or `kind` is given and the declaration reads otherwise.
fn offset_of_member(clean: &[char], header: &[char], (top, end): (usize, usize), base: &[char], member: &[char], kind: Option<&str>) -> Option<(u64, Vec<(String, Text)>)> {
    if base.is_empty() || member.is_empty() {
        return None;
    }
    let owner = cs(&declared_type_text(slice(clean, top, end), base).or_else(|| declared_type_text(slice(clean, 0, top), base))?);
    let record = re(r"^(?:struct )?([A-Za-z_]\w*)(?: \*| \[[^\]]*\])?\Z").search(&owner, 0).map(|m| owner[m[2].unwrap()..m[3].unwrap()].to_vec())?;
    let place = member_place(clean, header, &record, member, None)?;
    let lent = match kind {
        Some(wanted) => reads_as(wanted, &[clean.to_vec(), blank(header)].iter().find_map(|text| record_member(text, &record, member))?)?,
        None => vec![],
    };
    Some((place, lent))
}

/// `size_of`: the bytes one value of what the variable `base` is, points at or is an array of takes: a scalar, or a
/// record of the file or its header that `record_size` can size (plain members, one of them a word). None for anything
/// else, so a record nothing can size makes no edit.
fn size_of(clean: &[char], header: &[char], (top, end): (usize, usize), base: &[char]) -> Option<u64> {
    if base.is_empty() {
        return None;
    }
    let owner = cs(&declared_type_text(slice(clean, top, end), base).or_else(|| declared_type_text(slice(clean, 0, top), base))?);
    let name: String = re(r"^(?:struct )?([A-Za-z_]\w*)(?: \*| \[[^\]]*\])?\Z").search(&owner, 0).map(|m| owner[m[2].unwrap()..m[3].unwrap()].iter().collect())?;
    if let Some(size) = super::member_run_pointer_view::scalar_size(&name, "") {
        return Some(size as u64);
    }
    [clean.to_vec(), blank(header)].iter().find_map(|text| record_size(text, &cs(&name)))
}

/// The offset of `member` in the record type `record`, a `typedef struct` of the file or its header with members of known
/// size; none when `kind` is given and is not the member's type.
fn member_place(clean: &[char], header: &[char], record: &[char], member: &[char], kind: Option<&[char]>) -> Option<u64> {
    if record.is_empty() || member.is_empty() {
        return None;
    }
    let (record, member): (String, String) = (record.iter().collect(), member.iter().collect());
    [clean.to_vec(), blank(header)].iter().find_map(|text| {
        let fields = record_members(text, &record)?;
        let spelled = |text: &str| text.split_whitespace().collect::<String>();
        let (_, base, stars, offset, _) = fields.iter().find(|field| field.0 == member)?;
        let same = kind.is_none_or(|kind| spelled(&kind.iter().collect::<String>()) == spelled(&format!("{base}{stars}")));
        same.then_some(*offset as u64)
    })
}

/// `member_at`: the name of the member that starts `offset` bytes into the record the variable `base` is, points at or is
/// an array of (`R v`, `R *v`, `R v[]`), a `typedef struct` of the file or its header with members of known size. None
/// when the offset falls inside a member or past the record, or when `kind` is given and the member's type reads otherwise.
fn member_at(clean: &[char], header: &[char], (top, end): (usize, usize), base: &[char], offset: i64, kind: Option<&str>, inner: bool) -> Option<Text> {
    if base.is_empty() || offset < 0 {
        return None;
    }
    let owner = declared_type_text(slice(clean, top, end), base).or_else(|| declared_type_text(slice(clean, 0, top), base))?;
    let owner = cs(&owner);
    let record: String = re(r"^(?:struct )?([A-Za-z_]\w*)(?: \*| \[[^\]]*\])?\Z").search(&owner, 0).map(|m| owner[m[2].unwrap()..m[3].unwrap()].iter().collect())?;
    [clean.to_vec(), blank(header)].iter().find_map(|text| {
        let (mut record, mut offset, mut path) = (record.clone(), offset, String::new());
        // `inner`: a member that is a record of known layout, and not an array of them, is entered (four deep at most)
        for _ in 0..4 {
            let fields = record_members(text, &record)?;
            let (name, ty, stars, at, size) = fields.iter().find(|field| if inner { field.3 <= offset && offset < field.3 + field.4 } else { field.3 == offset })?;
            path.push_str(name);
            let tag = ty.strip_prefix("struct ").unwrap_or(ty);
            let single = || record_member(text, &cs(&record), &cs(name)).is_some_and(|reads| !reads.contains('['));
            if inner && stars.is_empty() && *size > 0 && record_members(text, tag).is_some() && single() {
                (offset, record) = (offset - at, tag.to_string());
                path.push('.');
                continue;
            }
            let reads = if stars.is_empty() { ty.clone() } else { format!("{ty} {stars}") };
            return (*at == offset && kind.is_none_or(|wanted| reads_as(wanted, &reads).is_some())).then(|| cs(&path));
        }
        None
    })
}

fn declared_as(part: &View, types: &str, name: &[char], top: usize) -> bool {
    // earlier declarators of the same statement may stand before the name (`u32 t0, d;`); a pointer one keeps its `*`
    let earlier = r"(?:\**\s*\w+(?:\s*\[[^\];]*\])?(?:\s*=\s*[^;,(){}]*)?\s*,\s*)*";
    let pattern = format!(r"\b{types}\s+{earlier}{}\s*[;,=)\[]", escape(name).iter().collect::<String>());
    super::rx(&[&cs(&pattern)], 0).search(slice(&part.clean, top, part.end), 0).is_some()
}

/// `symbol_at`: `symbol` is a `D_XXXXXXXX` name the target never names, and it lies `offset` bytes past `base`.
fn symbol_at(code: &[char], symbol: &[char], base: &[char], offset: &[char]) -> bool {
    let address = |t: &[char]| {
        let t: String = t.iter().collect();
        t.strip_prefix("D_").filter(|h| h.len() == 8).and_then(|h| i64::from_str_radix(h, 16).ok())
    };
    let text: String = offset.iter().collect();
    let (negative, digits) = text.strip_prefix('-').map_or((false, text.as_str()), |d| (true, d));
    let value = match digits.strip_prefix("0x") {
        Some(hex) => i64::from_str_radix(hex, 16).ok(),
        None => digits.parse().ok(),
    };
    let (Some(at), Some(from), Some(value)) = (address(symbol), address(base), value) else { return false };
    let word = super::rx(&[&cs(&format!(r"\b{}\b", escape(symbol).iter().collect::<String>()))], 0);
    at == from + if negative { -value } else { value } && word.search(code, 0).is_none()
}

/// `every_assignment`: each local of `names` (one name, or a declaration's `a, b`) gets its value in the body only from
/// plain assignments whose value reads, all of it, as `wanted`, and from at least one. A local that is stepped, assigned
/// with an operator, or has its address taken can hold something else, and so can one assigned inside an expression,
/// whose value is read up to the statement's end and then does not read as `wanted`. So a rule can retype a local by
/// what it can hold: a halfword local that only ever takes halfword members is the same number as a word.
fn every_assignment(part: &View, names: &[char], wanted: &str) -> bool {
    let body = slice(&part.clean, part.opening, part.end);
    let Ok(wanted) = Regex::new(&cs(&expand(&format!(r"(?:{wanted})\Z"))), 0) else { return false };
    let mut seen = 0;
    for name in names.split(|&c| c == ',').map(strip) {
        if name.is_empty() || !name.iter().all(|c| c.is_alphanumeric() || *c == '_') {
            return false;
        }
        seen += 1;
        let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){}(?!\w)", escape(name).iter().collect::<String>()))], 0);
        let mut assigned = 0;
        for m in finditer(&word, body, 0, body.len()) {
            let (before, after) = (strip(&body[..m[0].unwrap()]), strip(&body[m[1].unwrap()..]));
            let starts = |text: &str| after.starts_with(&cs(text)[..]);
            let ends = |text: &str| before.ends_with(&cs(text)[..]);
            // `&v`, but not `a & v` or `a && v` (after a `)` it may be a cast's operand: taken for an address)
            let address = ends("&") && !ends("&&") && !before[..before.len() - 1].iter().rev().find(|c| !crate::scan::py_isspace(**c)).is_some_and(|c| c.is_alphanumeric() || matches!(c, '_' | ']'));
            if address || starts("++") || starts("--") || ends("++") || ends("--") {
                return false;
            }
            if ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="].iter().any(|op| starts(op)) {
                return false;
            }
            if starts("=") && !starts("==") {
                let value = strip(after[1..].split(|&c| c == ';').next().unwrap_or(&[]));
                if wanted.match_at(value, 0).is_none() {
                    return false;
                }
                assigned += 1;
            }
        }
        if assigned == 0 {
            return false;
        }
    }
    seen > 0
}

/// The `#define`s of `text` (comments already blanked): each macro's name and the whole of its line, continuations joined.
fn macros_of(text: &[char]) -> Vec<(Text, Text)> {
    let joined: String = text.iter().collect::<String>().replace("\\\r\n", " ").replace("\\\n", " ");
    let define = re_m(r"^[ \t]*#[ \t]*define[ \t]+([A-Za-z_]\w*)([^\n]*)");
    let joined = cs(&joined);
    finditer(&define, &joined, 0, joined.len())
        .iter()
        .map(|m| (joined[m[2].unwrap()..m[3].unwrap()].to_vec(), joined[m[4].unwrap()..m[5].unwrap()].to_vec()))
        .collect()
}

/// Every whole-word mention of `name` in `text[from..to]` that is not a member's name.
fn mentions(text: &[char], (from, to): (usize, usize), name: &[char]) -> Vec<(usize, usize)> {
    let n: String = escape(name).iter().collect();
    let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    finditer(&word, text, from, to).iter().map(|m| (m[0].unwrap(), m[1].unwrap())).collect()
}

fn is_name(text: &[char]) -> bool {
    text.first().is_some_and(|c| c.is_alphabetic() || *c == '_') && text.iter().all(|c| c.is_alphanumeric() || *c == '_')
}

/// The braces still open at `at`, outermost first.
fn open_braces(text: &[char], from: usize, at: usize) -> Vec<usize> {
    let mut open = vec![];
    for (i, &c) in text.iter().enumerate().take(at).skip(from) {
        match c {
            '{' => open.push(i),
            '}' => {
                open.pop();
            }
            _ => {}
        }
    }
    open
}

/// `only_holds`: the local `name` of the function can never hold anything but one of `values`, shown from the file alone.
/// It is declared once in the body with an integer type and every mention stays inside that block; it gets a value in its
/// declaration, or from an unconditional statement before anything else mentions it; every assignment is one of the values
/// written out, or a call of a helper proven to return only them (`returns_only`); and every other mention is one that
/// cannot write it (a comparison, `!`, `&&`, `||`, a whole `if`/`while` test or `return`). So `&name`, `name++`, `+=` and
/// the name handed to a call or a macro (a C++ reference parameter would write it) are all refused. A rule may then add
/// code under a test that no such value passes.
fn only_holds(part: &View, header: &[char], name: &[char], values: &[String]) -> bool {
    local_holds(&part.clean, &blank(header), part.opening, name, values, true)
}

fn local_holds(clean: &[char], header: &[char], opening: usize, name: &[char], values: &[String], calls: bool) -> bool {
    if !is_name(name) {
        return false;
    }
    let Some(end) = close(clean, opening, '{', '}') else { return false };
    let body = (opening + 1, end - 1);
    let inner = slice(clean, body.0, body.1);
    // a jump can pass the value by, and assembly can write anything
    if inner.contains(&'#') || re(r"\b(?:goto|asm|__asm|__asm__)\b").search(inner, 0).is_some() {
        return false;
    }
    let macros: Vec<(Text, Text)> = macros_of(clean).into_iter().chain(macros_of(header)).collect();
    // the name is no macro, and no macro the body uses writes it unseen
    if macros.iter().any(|(macro_name, line)| {
        macro_name[..] == *name || (!mentions(line, (0, line.len()), name).is_empty() && !mentions(clean, body, macro_name).is_empty())
    }) {
        return false;
    }
    let found = mentions(clean, body, name);
    let Some(&(first, first_end)) = found.first() else { return false };
    let declaration = re(r"(?:\A|[;{}])\s*(?:(?:register|const|unsigned|signed|long|short)\s+)*(?:s8|u8|s16|u16|s32|u32|int|short|long|char|bool|unsigned|signed)\s+\Z");
    let after_first = strip(slice(clean, first_end, body.1));
    let initialised = after_first.first() == Some(&'=') && after_first.get(1) != Some(&'=');
    if declaration.search(slice(clean, body.0, first), 0).is_none() || !(initialised || after_first.first() == Some(&';')) {
        return false;
    }
    let blocks = open_braces(clean, body.0, first);
    // a `case` label can jump past a declaration inside a switch
    if !blocks.is_empty() && re(r"\bswitch\b").search(inner, 0).is_some() {
        return false;
    }
    let scope_end = blocks.last().and_then(|&b| close(clean, b, '{', '}')).unwrap_or(body.1);
    for (index, &(at, stop)) in found.iter().enumerate() {
        if at >= scope_end {
            return false; // outside the declaration's block the name is something else
        }
        let (before, after) = (strip(slice(clean, body.0, at)), strip(slice(clean, stop, body.1)));
        let starts = |text: &str| after.starts_with(&cs(text)[..]);
        let ends = |text: &str| before.ends_with(&cs(text)[..]);
        if (ends("&") && !ends("&&")) || starts("++") || starts("--") || ends("++") || ends("--") {
            return false;
        }
        if ["+=", "-=", "*=", "/=", "%=", "&=", "|=", "^=", "<<=", ">>="].iter().any(|op| starts(op)) {
            return false;
        }
        let assigned = starts("=") && !starts("==");
        // declared without a value: the next mention gives it one, whatever path the function takes
        if index == 1 && !initialised && !(assigned && (ends(";") || ends("{") || ends("}")) && open_braces(clean, body.0, at) == blocks) {
            return false;
        }
        if index == 0 {
            if initialised && !proven(clean, header, body, strip(after[1..].split(|&c| c == ';').next().unwrap_or(&[])), values, calls) {
                return false;
            }
            continue;
        }
        if assigned {
            if !proven(clean, header, body, strip(after[1..].split(|&c| c == ';').next().unwrap_or(&[])), values, calls) {
                return false;
            }
            continue;
        }
        let compared = ["==", "!=", "<=", ">=", "&&", "||"].iter().any(|op| starts(op))
            || (starts("<") && !starts("<<"))
            || (starts(">") && !starts(">>"))
            || ["==", "!=", "<=", ">=", "&&", "||", "!"].iter().any(|op| ends(op));
        let tested = starts(")") && re(r"\b(?:if|while)\s*\(\s*\Z").search(before, 0).is_some();
        let returned = starts(";") && re(r"\breturn\Z").search(before, 0).is_some();
        if !(compared || tested || returned) {
            return false;
        }
    }
    initialised || found.len() > 1
}

/// Whether the assigned `value` is one of `values`: written out, or (with `calls`) a whole call of a proven helper.
fn proven(clean: &[char], header: &[char], body: (usize, usize), value: &[char], values: &[String], calls: bool) -> bool {
    let text: String = value.iter().collect();
    if values.contains(&text) {
        return true;
    }
    let Some(open) = value.iter().position(|&c| c == '(') else { return false };
    let callee = strip(&value[..open]);
    calls && is_name(callee) && close_paren(value, open) == Some(value.len()) && returns_only(clean, header, body, callee, values)
}

/// Whether the function `name`, called in the body `caller`, returns one of `values` every way it returns: the file
/// defines it once, `static` or `inline`, at its top level, and declares it nowhere else; it is no macro, the header does
/// not name it, its body uses no macro, every `return` gives a value written out or one local that only ever holds them
/// (`local_holds`), and its last statement is a `return`, so it cannot fall off the end.
fn returns_only(clean: &[char], header: &[char], caller: (usize, usize), name: &[char], values: &[String]) -> bool {
    let macros: Vec<(Text, Text)> = macros_of(clean).into_iter().chain(macros_of(header)).collect();
    if macros.iter().any(|(macro_name, _)| macro_name[..] == *name) || !mentions(header, (0, header.len()), name).is_empty() {
        return false;
    }
    // in the caller it is only ever called: not a local, a member or a pointer of that name
    for (at, stop) in mentions(clean, caller, name) {
        if strip(slice(clean, stop, caller.1)).first() != Some(&'(') || strip(slice(clean, caller.0, at)).ends_with(&['.']) {
            return false;
        }
    }
    let mut definition = None;
    let mut defined = 0;
    for (at, stop) in mentions(clean, (0, clean.len()), name) {
        let Some(open) = (stop..clean.len()).find(|&i| !clean[i].is_whitespace()).filter(|&i| clean[i] == '(') else { continue };
        let Some(parameters_end) = close_paren(clean, open) else { return false };
        let brace = (parameters_end..clean.len()).find(|&i| !clean[i].is_whitespace()).filter(|&i| clean[i] == '{');
        if let Some(brace) = brace {
            definition = Some((at, brace));
            defined += 1;
            continue;
        }
        // a prototype (another overload of a C++ name) has a type before the name; a call has none
        let before = strip(slice(clean, 0, at));
        let typed = before.last().is_some_and(|&c| c.is_alphanumeric() || matches!(c, '_' | '*' | '&'));
        if typed && !before.ends_with(&['&', '&']) && re(r"\b(?:return|else|case|do)\Z").search(before, 0).is_none() {
            return false;
        }
    }
    let Some((at, brace)) = definition.filter(|_| defined == 1) else { return false };
    // at the file's top level, `extern "C" {` (its string blanked) aside: not a method of a record
    if open_braces(clean, 0, at).iter().any(|&b| re(r"\bextern\Z").search(strip(slice(clean, 0, b)), 0).is_none()) {
        return false;
    }
    let head = clean[..at].iter().rposition(|&c| matches!(c, ';' | '{' | '}')).map_or(0, |p| p + 1);
    let head: String = slice(clean, head, at).iter().collect::<String>().lines().filter(|l| !l.trim_start().starts_with('#')).collect::<Vec<_>>().join(" ");
    if re(r"\b(?:static|inline|__inline__)\b").search(&cs(&head), 0).is_none() {
        return false;
    }
    let Some(end) = close(clean, brace, '{', '}') else { return false };
    let body = (brace + 1, end - 1);
    let inner = slice(clean, body.0, body.1);
    if inner.contains(&'#')
        || re(r"\b(?:goto|asm|__asm|__asm__)\b").search(inner, 0).is_some()
        || macros.iter().any(|(macro_name, _)| !mentions(clean, body, macro_name).is_empty())
    {
        return false;
    }
    let mut local: Option<Text> = None;
    let returns = mentions(clean, body, &cs("return"));
    for &(_, stop) in &returns {
        let value = strip(slice(clean, stop, body.1).split(|&c| c == ';').next().unwrap_or(&[]));
        if values.contains(&value.iter().collect()) {
            continue;
        }
        if !is_name(value) || local.as_ref().is_some_and(|l| l[..] != *value) {
            return false;
        }
        local = Some(value.to_vec());
    }
    if local.is_some_and(|l| !local_holds(clean, header, brace, &l, values, false)) {
        return false;
    }
    // the last statement is a `return` of its own, not an `if`'s or a loop's
    let Some(&(last, stop)) = returns.last() else { return false };
    let before = strip(slice(clean, body.0, last));
    let after = slice(clean, stop, body.1);
    let ends_there = after.iter().position(|&c| c == ';').is_some_and(|i| strip(&after[i + 1..]).is_empty());
    ends_there && before.last().is_none_or(|&c| matches!(c, ';' | '{' | '}'))
}

/// `only_assigned`: the body declares the local `name` (not `volatile`, `static` or `extern`) and every other mention
/// is the target of a plain assignment statement, so the value is never read.
fn only_assigned(part: &View, name: &[char]) -> bool {
    if name.is_empty() || !name.iter().all(|c| c.is_alphanumeric() || *c == '_') {
        return false;
    }
    let body = slice(&part.clean, part.opening, part.end);
    let n: String = escape(name).iter().collect();
    let declaration = super::rx(&[&cs(&format!(r"^[ \t]*(?!(?:return|volatile|static|extern)\b)(?:(?:register|const|unsigned|signed|struct)\s+)*[A-Za-z_]\w*[ \t*]+{n}[ \t]*;"))], MULTILINE);
    if declaration.search(body, 0).is_none() {
        return false;
    }
    let declared = finditer(&declaration, body, 0, body.len()).len();
    let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    let assigned = finditer(&word, body, 0, body.len())
        .iter()
        .filter(|m| {
            let (a, b) = (m[0].unwrap(), m[1].unwrap());
            let after = strip(&body[b..]);
            let starts = matches!(strip(&body[..a]).last(), Some(';' | '{' | '}' | ':'));
            let value = body[b..].split(|&c| c == ';').next().unwrap_or(&[]);
            starts && after.first() == Some(&'=') && after.get(1) != Some(&'=') && word.search(value, 0).is_none()
        })
        .count();
    declared == 1 && finditer(&word, body, 0, body.len()).len() == assigned + 1
}

/// Whether the member `value` ends in (`p->flags`) holds what it held at `from` whenever `body[from..to]` runs: no call but
/// to a macro of the file that itself calls and stores nothing, and no store through a pointer, an index or a member of
/// that name. A store to another member of the record leaves it alone.
fn member_is_steady(part: &View, value: &[char], body: &[char], (from, to): (usize, usize)) -> bool {
    let Some(member) = re(r"^[A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)*(?:->|\.)([A-Za-z_]\w*)\Z").match_at(value, 0) else { return false };
    let member = &value[member[2].unwrap()..member[3].unwrap()];
    let call = re(r"\b(?!(?:if|while|for|switch|return|sizeof)\b)([A-Za-z_]\w*)\s*\(");
    let write = re(r"\+\+|--|(?<![=!<>])(?:<<|>>|[-+*/%|&^])?=(?!=)");
    let harmless = |callee: &[char]| {
        let name: String = escape(callee).iter().collect();
        let defined = super::rx(&[&cs(&format!(r"^[ \t]*#[ \t]*define[ \t]+{name}\([^)\n]*\)(?P<body>[^\n\\]*)$"))], MULTILINE);
        let found = defined.find_all(&part.source);
        found.len() == 1 && {
            let text = &part.source[found[0][2].unwrap()..found[0][3].unwrap()];
            call.search(text, 0).is_none() && write.search(text, 0).is_none()
        }
    };
    let between = slice(body, from, to);
    if finditer(&call, between, 0, between.len()).iter().any(|m| !harmless(&between[m[2].unwrap()..m[3].unwrap()])) {
        return false;
    }
    // a call through a pointer
    if re(r"\)\s*\(\s*\)|\(\s*\*\s*[\w.>-]+\s*\)\s*\(").search(between, 0).is_some() {
        return false;
    }
    // what a store writes: a plain name (no `*` before it), or a member of another name
    let named = re(r"(?:(?:->|\.)\s*(?P<m>[A-Za-z_]\w*)|(?:^|[;{}(,:=]|\belse|\bdo|\w\s)\s*(?P<v>(?!(?:else|do|return)\b)[A-Za-z_]\w*))\s*\Z");
    finditer(&write, between, 0, between.len()).iter().all(|m| {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let step = matches!(between[a..b], ['+', '+'] | ['-', '-']);
        let before = &between[..a];
        match named.search(before, 0) {
            Some(hit) => hit[2].is_none_or(|k| before[k..hit[3].unwrap()] != *member),
            // `++n`, `--p->count`: the name after it
            None => {
                step && re(r"^\s*[A-Za-z_]\w*(?:(?:->|\.)[A-Za-z_]\w*)*(?!\w|\s*(?:->|\.|\[))").match_at(&between[b..], 0).is_some_and(|t| {
                    let target: String = between[b..][..t[1].unwrap()].iter().collect();
                    target.rsplit(['>', '.']).next().is_some_and(|last| cs(last.trim()) != *member)
                })
            }
        }
    })
}

/// How far what runs before the last of `reads` can lie, for a value written where `from` is and read in `body[from..close]`:
/// the last read, or the end of a loop (a `for`, `while`, `do`, or a `goto` back) that holds a read and starts after `from`.
/// A loop that reads nothing and ends before the last read is in that stretch already.
fn repeated_to(body: &[char], from: usize, close: usize, reads: &[usize]) -> usize {
    let last = reads.last().copied().unwrap_or(from);
    // the end of the statement at `at`: the brace that closes its first block, or its `;`
    let ends = |at: usize| {
        let (mut braces, mut parens) = (0i64, 0i64);
        for (i, &c) in body.iter().enumerate().skip(at) {
            match c {
                '(' => parens += 1,
                ')' => parens -= 1,
                '{' => braces += 1,
                '}' => {
                    braces -= 1;
                    if braces <= 0 {
                        return i + 1;
                    }
                }
                ';' if braces == 0 && parens == 0 => return i + 1,
                _ => {}
            }
        }
        body.len()
    };
    let mut until = last;
    for m in finditer(&re(r"\b(for|while|do)\b"), body, from, last) {
        let (at, word) = (m[0].unwrap(), m[1].unwrap());
        let mut end = ends(at);
        if body[at..word] == ['d', 'o'] {
            end = ends(end);
        }
        if reads.iter().any(|&read| (at..end).contains(&read)) {
            until = until.max(end.min(close));
        }
    }
    // a `goto` back to a label that stands before a read
    let labels = re(r"(?:^|[;{})\s])([A-Za-z_]\w*)\s*:(?!:)");
    loop {
        let grown = finditer(&re(r"\bgoto\s+([A-Za-z_]\w*)"), body, until, close).iter().find_map(|jump| {
            let name = &body[jump[2].unwrap()..jump[3].unwrap()];
            let back = finditer(&labels, body, from, last).iter().any(|label| &body[label[2].unwrap()..label[3].unwrap()] == name);
            back.then(|| jump[1].unwrap()).filter(|&end| end > until)
        });
        match grown {
            Some(end) => until = end,
            None => return until,
        }
    }
}

/// The names a value reads: not a member's name, a type in a cast, `sizeof` or `M2C_FIELD`.
fn names_read(value: &[char]) -> Vec<String> {
    // `(Rec *)`, `(s32)`, and the type operand of `M2C_FIELD`
    let casts = re(r"\(\s*(?:(?:unsigned|signed|struct|volatile|const)\s+)*(?:[su](?:8|16|32|64)|f32|f64|int|char|short|long|float|double|void|unsigned|signed)\s*\**\s*\)|\(\s*(?:(?:struct|volatile|const)\s+)*[A-Za-z_]\w*\s*\*+\s*\)|,\s*(?:(?:struct|volatile|const)\s+)*[A-Za-z_]\w*\s*\*+\s*(?=,)");
    let mut left = value.to_vec();
    for m in casts.find_all(value) {
        for c in &mut left[m[0].unwrap()..m[1].unwrap()] {
            *c = ' ';
        }
    }
    re(r"(?<![\w.])(?<!->)[A-Za-z_]\w*")
        .find_all(&left)
        .iter()
        .map(|m| left[m[0].unwrap()..m[1].unwrap()].iter().collect::<String>())
        .filter(|name| name != "M2C_FIELD" && name != "sizeof")
        .collect()
}

/// How the function declares its own `name`, a parameter or a local, as `f32`, `u8 *` or `f32 [3]`. Unlike
/// `declared_type_text` it only reads a parameter of the signature or a statement that starts with a type: `arg1 * D_800;`
/// in a body is a product, and here the difference between a local and a global decides.
fn own_type(clean: &[char], (top, opening, end): (usize, usize, usize), name: &[char]) -> Option<String> {
    let n: String = escape(name).iter().collect();
    let kind = r"(?:(?:register|const|volatile|unsigned|signed|struct|union|enum|long)\s+)*(?!(?:return|else|goto|case|extern|static)\b)[A-Za-z_]\w*";
    let sizes = r"(?P<d>(?:\s*\[[^\];]*\])*)";
    let parameter = format!(r"[(,]\s*(?P<t>{kind})(?:\s+|\s*(?P<s>\*[\s*]*)){n}{sizes}\s*[,)]");
    let local = format!(r"(?:^|[;{{}}])\s*(?P<t>{kind})(?:\s+|(?=\*))(?:\**\s*\w+(?:\s*\[[^\];]*\])*(?:\s*=\s*[^;,(){{}}]*)?\s*,\s*)*(?P<s>\**)\s*(?<!\w){n}{sizes}\s*[;,=]");
    [(slice(clean, top, opening), parameter, 0), (slice(clean, opening, end), local, MULTILINE)].into_iter().find_map(|(text, pattern, flags)| {
        let p = super::rx(&[&cs(&pattern)], flags);
        let m = p.search(text, 0)?;
        let group = |g: &str| p.names.get(g).and_then(|&k| Some(text[m[2 * k]?..m[2 * k + 1]?].iter().collect::<String>())).unwrap_or_default();
        let mut reads = group("t").split_whitespace().collect::<Vec<_>>().join(" ");
        for more in ["s", "d"] {
            let more: String = group(more).split_whitespace().collect();
            if !more.is_empty() {
                reads = format!("{reads} {more}");
            }
        }
        Some(reads)
    })
}

/// Whether `value` computes in `float`: nothing in it is a `double`, and it casts to `f32` or has a `float` operand. A local
/// of type `f32` set from anything else converts, which the value written out where the local was read would not.
fn float_typed(clean: &[char], at: (usize, usize, usize), value: &[char]) -> bool {
    // a cast of the whole value
    if re(r"^\(\s*(?:f32|float)\s*\)\s*(?:[A-Za-z_]\w*|\((?:[^()]|\((?:[^()]|\((?:[^()]|\([^()]*\))*\))*\))*\))\Z").match_at(value, 0).is_some() {
        return true;
    }
    if re(r"\b(?:f64|double)\b|(?<![\w.])(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?(?![\w.])").search(value, 0).is_some() {
        return false;
    }
    let mut float = re(r"\(\s*(?:f32|float)\s*\**\s*\)|(?<![\w.])(?:\d+\.\d*|\.\d+)(?:[eE][-+]?\d+)?[fF](?!\w)|\b(?:f32|float)\s*\*").search(value, 0).is_some();
    for name in &names_read(value) {
        let name = cs(name);
        match own_type(clean, at, &name).or_else(|| declared_type_text(slice(clean, 0, at.0), &name)) {
            Some(kind) if kind == "f64" || kind == "double" => return false,
            Some(kind) if kind.starts_with("f32") || kind.starts_with("float") => float = true,
            _ => {}
        }
    }
    // a member of a record the file declares: `float` when every declaration of that name is one
    float || re(r"(?:->|\.)\s*([A-Za-z_]\w*)").find_all(value).iter().any(|m| {
        let member: String = value[m[2].unwrap()..m[3].unwrap()].iter().collect();
        let declared = super::rx(&[&cs(&format!(r"(?:^|[;{{])\s*((?:[A-Za-z_]\w*\s+)*[A-Za-z_]\w*\s*\**)\s*\b{member}\s*(?:\[[^\]]*\]\s*)?;"))], MULTILINE);
        let found = declared.find_all(clean);
        !found.is_empty() && found.iter().all(|d| {
            let kind: String = clean[d[2].unwrap()..d[3].unwrap()].iter().collect();
            matches!(kind.trim(), "f32" | "float")
        })
    })
}

/// `{"same_at_reads": {"local": g, "value": g}}`: whether `value`, written out at every later read of `local`, reads what
/// it read where `local` is assigned from it (`site`), and computes in the local's type. Refused when:
/// - a read is before the site, outside its block, or behind a label something else jumps to;
/// - a name the value reads is assigned, stepped or has its address taken where it can run between the two;
/// - the value reads memory (a global, `*p`, a member, an element) and a call or a store to memory can run between.
/// A `float` local the value reads, assigned once from a value that passes the same test, is followed into that value,
/// since a rule that writes this one out writes that one out too. One that fails the test stays a local.
fn same_at_reads(clean: &[char], (top, opening, end): (usize, usize, usize), site: (usize, usize), local: &[char], value: &[char]) -> bool {
    same_at_reads_below(clean, (top, opening, end), site, local, value, 4)
}

fn same_at_reads_below(clean: &[char], (top, opening, end): (usize, usize, usize), site: (usize, usize), local: &[char], value: &[char], depth_left: u8) -> bool {
    let end = end.min(clean.len());
    let body = &clean[opening..end];
    if local.is_empty() || value.is_empty() || site.0 < opening || site.1 > end {
        return false;
    }
    let (from, to) = (site.0 - opening, site.1 - opening);
    let writes = re(r"\+\+|--|(?<![=!<>])(?:<<|>>|[-+*/%|&^])?=(?!=)");
    let call = re(r"\b(?!(?:if|while|for|switch|return|sizeof|M2C_FIELD|M2C_BITWISE)\b)[A-Za-z_]\w*\s*\(|\)\s*\(\s*\)|\(\s*\*\s*[\w.>-]+\s*\)\s*\(");
    let reads_memory = re(r"->|\[|\bM2C_FIELD\b|(?:^|[(+\-*/%&|^<>=!~?:,)])\s*\*|[A-Za-z_\])]\s*\.\s*[A-Za-z_]");
    let n: String = escape(local).iter().collect();
    let declared = own_type(clean, (top, opening, end), local);
    let float = declared.as_deref().is_some_and(|t| t == "f32" || t == "float");
    if writes.search(value, 0).is_some() || call.search(value, 0).is_some() || float && !float_typed(clean, (top, opening, end), value) {
        return false;
    }
    let mut depth = 0i64;
    let mut close = body.len();
    for (at, &c) in body.iter().enumerate().skip(to) {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => {
                close = at;
                break;
            }
            '}' => depth -= 1,
            _ => {}
        }
    }
    let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    let declaration = super::rx(&[&cs(&format!(r"^[ \t]*(?:(?:register|volatile|const|unsigned|signed|struct)\s+)*[A-Za-z_]\w*[ \t]*\**[ \t]*{n}[ \t]*;"))], MULTILINE);
    let skip = declaration.search(body, 0).map(|m| m[0].unwrap()..m[1].unwrap());
    // the reads of this assignment: up to the next one in the same block, and not those an earlier one set
    let mut reads = vec![];
    let mut earlier = false;
    for m in finditer(&word, body, 0, body.len()) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        if (from..to).contains(&a) || skip.as_ref().is_some_and(|r| r.contains(&a)) {
            continue;
        }
        let assigns = re(r"^\s*=(?!=)").match_at(&body[b..body.len().min(b + 8)], 0).is_some();
        if a < to {
            earlier |= assigns;
            if assigns || earlier {
                continue;
            }
            return false;
        }
        if assigns {
            let nested = body[to..a].iter().fold(0i64, |d, &c| d + i64::from(c == '{') - i64::from(c == '}'));
            if a < close && nested > 0 {
                return false;
            }
            break;
        }
        if a >= close {
            return false;
        }
        reads.push(b);
    }
    let Some(&last) = reads.last() else { return true };
    // a frame word the target lays at or above one whose address is taken is written through that address; a word
    // below every taken address is in no such object (an object runs upwards from its address)
    let offset = |name: &[char]| (name.len() > 2 && name[0] == 's' && name[1] == 'p').then(|| u32::from_str_radix(&name[2..].iter().collect::<String>(), 16).ok()).flatten();
    let taken_address = re(r"(?<!&)&\s*\(*\s*sp[0-9A-F]+\b(?!\s*->)");
    let lowest = finditer(&taken_address, body, 0, body.len()).into_iter().filter_map(|m| {
        let found = &body[m[0].unwrap()..m[1].unwrap()];
        found.iter().position(|&c| c == 's').and_then(|at| offset(&found[at..]))
    }).min();
    let framed = |name: &[char]| offset(name).is_some_and(|own| lowest.is_some_and(|at| at <= own));
    if framed(local) {
        return false;
    }
    if !entered_from_the_top(body, to, last) {
        return false;
    }
    // a loop that starts after the site and reads the local runs what follows the read before it reads again
    let until = repeated_to(body, to, close, &reads);
    let repeats = until > last;
    let between = &body[to..until];

    // the names, and those of the float locals the value is computed from
    let mut names = names_read(value);
    let mut memory = reads_memory.search(value, 0).is_some();
    let mut at = 0;
    while at < names.len() {
        let name = cs(&names[at]);
        let escaped: String = escape(&name).iter().collect();
        at += 1;
        let kind = own_type(clean, (top, opening, end), &name);
        let taken = super::rx(&[&cs(&format!(r"(?<!&)&\s*\(*\s*{escaped}\b(?!\s*->)"))], 0).search(body, 0).is_some();
        // a global, a local whose address is taken, and an array, which may be passed on
        if kind.as_deref().is_none_or(|k| k.contains('[')) || taken || framed(&name) {
            memory = true;
        }
        if depth_left > 0 && kind.as_deref().is_some_and(|k| k == "f32" || k == "float") {
            let set = super::rx(&[&cs(&format!(r"(?<![\w.>]){escaped}\s*=(?!=)\s*(?P<e>[^;]*);"))], 0);
            let found = set.find_all(body);
            if found.len() == 1 {
                let k = set.names["e"];
                let (Some(a), Some(b)) = (found[0][2 * k], found[0][2 * k + 1]) else { return false };
                let inner = strip(&body[a..b]);
                let there = (opening + found[0][0].unwrap(), opening + found[0][1].unwrap());
                if same_at_reads_below(clean, (top, opening, end), there, &name, inner, depth_left - 1) {
                    memory |= reads_memory.search(inner, 0).is_some();
                    for more in names_read(inner) {
                        if !names.contains(&more) {
                            names.push(more);
                        }
                    }
                }
            }
        }
    }
    for name in &names {
        let escaped: String = escape(&cs(name)).iter().collect();
        let changed = format!(r"(?<![\w.>]){escaped}\s*(?:(?:\.\s*\w+|\[[^\];]*\])\s*)*(?:=(?!=)|\+\+|--|(?:<<|>>|[-+*/%|&^])=)|(?:\+\+|--)\s*{escaped}\b");
        if super::rx(&[&cs(&changed)], 0).search(between, 0).is_some() {
            return false;
        }
    }
    if !memory {
        return true;
    }
    // what takes the last read runs after it: the call it is an argument of, the store it is the value of
    let open_at_last = |at: usize| {
        let mut depth = 0i64;
        !repeats && between[at..].iter().all(|&c| {
            depth += i64::from(c == '(') - i64::from(c == ')');
            depth > 0 || c != ')'
        }) && depth > 0
    };
    let same_statement = |at: usize| !repeats && !between[at..].iter().any(|&c| matches!(c, ';' | '{' | '}'));
    if finditer(&call, between, 0, between.len()).iter().any(|m| !open_at_last(m[0].unwrap())) {
        return false;
    }
    // nor a call later in the statement of the last read: C lets it run first
    let rest = body[last..].iter().position(|&c| matches!(c, ';' | '{' | '}')).map_or(body.len(), |at| last + at);
    if call.search(&body[last..rest], 0).is_some() {
        return false;
    }
    // every store that can run between is to a plain local of this function whose address nobody has; or, for a byte
    // read through a pointer, puts that byte itself through a byte pointer: the byte read is then what it was
    let byte = |name: &[char]| own_type(clean, (top, opening, end), name).is_some_and(|k| matches!(k.as_str(), "u8 *" | "s8 *"));
    let through = re(r"^\*\s*([A-Za-z_]\w*)\Z").match_at(value, 0).is_some_and(|m| byte(&value[m[2].unwrap()..m[3].unwrap()]));
    let puts_back = |a: usize| {
        let head = between[..a].iter().rposition(|&c| matches!(c, ';' | '{' | '}')).map_or(0, |at| at + 1);
        let target = strip(&between[head..a]);
        let rest = strip(&between[a + 1..between[a..].iter().position(|&c| c == ';').map_or(between.len(), |at| a + at)]);
        through && between[a] == '=' && rest == local && re(r"^\*\s*[A-Za-z_]\w*\Z").match_at(target, 0).is_some() && byte(strip(&target[1..]))
    };
    let plain = re(r"(?:^|[;{}(,:=]|\belse|\bdo|\w\s)\s*(?P<v>(?!(?:else|do|return)\b)[A-Za-z_]\w*)\s*\Z");
    finditer(&writes, between, 0, between.len()).iter().all(|m| {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        let stepped = matches!(between[a..b], ['+', '+'] | ['-', '-']);
        if !stepped && (same_statement(a) || puts_back(a)) {
            return true;
        }
        let target: Option<String> = match plain.search(&between[..a], 0) {
            Some(hit) => Some(between[..a][hit[2].unwrap()..hit[3].unwrap()].iter().collect()),
            None if stepped => re(r"^\s*([A-Za-z_]\w*)(?!\w|\s*(?:->|\.|\[))").match_at(&between[b..], 0).map(|t| between[b..][t[2].unwrap()..t[3].unwrap()].iter().collect()),
            None => None,
        };
        target.is_some_and(|target| {
            let name = cs(&target);
            let escaped: String = escape(&name).iter().collect();
            own_type(clean, (top, opening, end), &name).is_some() && super::rx(&[&cs(&format!(r"(?<!&)&\s*\(*\s*{escaped}\b"))], 0).search(body, 0).is_none()
        })
    })
}

/// Whether `body[from..to]` is reached only through its first character: no `case` or `default` in it, and every jump to a
/// label in it is in it too.
fn entered_from_the_top(body: &[char], from: usize, to: usize) -> bool {
    let between = &body[from..to];
    if re(r"\b(?:case|default)\b").search(between, 0).is_some() {
        return false;
    }
    let jumps = finditer(&re(r"\bgoto\s+([A-Za-z_]\w*)"), body, 0, body.len());
    finditer(&re(r"(?:^|[;{})\s])([A-Za-z_]\w*)\s*:"), between, 0, between.len()).iter().all(|label| {
        let name = &between[label[2].unwrap()..label[3].unwrap()];
        jumps.iter().filter(|j| &body[j[2].unwrap()..j[3].unwrap()] == name).all(|j| (from..to).contains(&j[0].unwrap()))
    })
}

/// The types whose arithmetic has no step: a value of one reads the same beside `+` as its local did.
const SCALARS: [&str; 17] = ["f32", "f64", "s8", "u8", "s16", "u16", "s32", "u32", "s64", "u64", "int", "char", "short", "long", "float", "double", "unsigned"];

/// Whether `value` has an operator outside brackets that a neighbour could take an operand from.
fn holds_operator(value: &[char]) -> bool {
    let mut depth = 0i64;
    for (at, &c) in value.iter().enumerate() {
        match c {
            '(' | '[' => depth += 1,
            ')' | ']' => depth -= 1,
            _ if depth != 0 || !"+-*/%|&^<>?=!~".contains(c) => {}
            '-' if value.get(at + 1) == Some(&'>') => {}
            '>' if at > 0 && value[at - 1] == '-' => {}
            // a leading `*`, `&` or cast operand is left to the postfix rule
            '*' | '&' if value[..at].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|&p| !(p.is_alphanumeric() || p == '_' || p == ')' || p == ']')) => {}
            _ => return true,
        }
    }
    false
}

/// Whether a value holds an address, so that arithmetic on it steps by what it points at.
fn points(part: &View, value: &[char]) -> bool {
    if value.first() == Some(&'&') || re(r"\*\s*\)|\*\s*\*\s*,").search(value, 0).is_some() {
        return true;
    }
    re(r"(?<![\w.>])[A-Za-z_]\w*").find_all(value).iter().any(|m| {
        let name: String = value[m[0].unwrap()..m[1].unwrap()].iter().collect();
        // (the pattern needs a `*` before the name and one of `;,)=[` after it: `M2C_FIELD` has neither anywhere, and the
        // walk that found it out cost a million backtracks a call)
        if !starred(&part.clean, &value[m[0].unwrap()..m[1].unwrap()]) {
            return false;
        }
        let declared = format!(r"(?:^[ \t]*|[(,]\s*)(?:(?:const|volatile|struct|unsigned|signed)\s+)*[A-Za-z_]\w*\s*\*+\s*{name}\s*[;,)=\[]");
        super::rx(&[&cs(&declared)], MULTILINE).search(&part.clean, 0).is_some()
    })
}

/// Whether `name` stands somewhere in `text` with a `*` before it and one of `;,)=[` after it, spaces aside.
fn starred(text: &[char], name: &[char]) -> bool {
    let Some(&first) = name.first() else { return false };
    let space = |c: &&char| c.is_whitespace() || ('\u{1c}'..='\u{1f}').contains(*c);
    text.iter().enumerate().any(|(at, &c)| {
        c == first
            && text[at..].starts_with(name)
            && text[..at].iter().rev().find(|c| !space(c)) == Some(&'*')
            && text[at + name.len()..].iter().find(|c| !space(c)).is_some_and(|&c| matches!(c, ';' | ',' | ')' | '=' | '['))
    })
}

/// The names the file defines as function-like macros, read once a source (a pattern for each callee walked every line).
fn function_macros(source: &[char]) -> std::rc::Rc<std::collections::HashSet<String>> {
    crate::index::cached(source, "rules.function_macros", || {
        let defined = re_m(r"^[ \t]*#[ \t]*define[ \t]+(\w+)\(");
        let names = finditer(&defined, source, 0, source.len()).iter().filter_map(|m| Some(source[m[2]?..m[3]?].iter().collect())).collect();
        std::rc::Rc::new(names)
    })
}

/// The reads `inline_reads` rewrites: `local` is assigned once (at `statement`, from `value`), every other mention is a
/// read after it in the same block that nothing jumps in front of, the value writes nothing and calls only the file's
/// function-like macros, and no name it reads is changed before the last read. `steady` asks too that the member it reads
/// is not (`member_is_steady`). `None` when any of that fails.
fn inlined_reads(part: &View, local: &[char], value: &[char], written: &[char], statement: (usize, usize), steady: bool) -> Option<Vec<Edit>> {
    let body_end = part.end.min(part.clean.len());
    let body = &part.clean[part.opening..body_end];
    let text: String = value.iter().collect();
    if local.is_empty() || value.is_empty() || re(r"\+\+|--|(?<![=!<>])(?:<<|>>|[-+*/%|&^])?=(?!=)").search(value, 0).is_some() {
        return None;
    }
    for m in finditer(&re(r"\b([A-Za-z_]\w*)\s*\("), value, 0, value.len()) {
        let callee: String = value[m[2].unwrap()..m[3].unwrap()].iter().collect();
        if !matches!(callee.as_str(), "M2C_FIELD" | "sizeof") && !function_macros(&part.source).contains(&callee) {
            return None;
        }
    }
    let n: String = escape(local).iter().collect();
    let word = super::rx(&[&cs(&format!(r"(?<![\w.])(?<!->){n}(?!\w)"))], 0);
    let declaration = super::rx(&[&cs(&format!(r"^[ \t]*(?:(?:register|const|unsigned|signed|struct)\s+)*(?P<t>[A-Za-z_]\w*)[ \t]*(?P<s>\**)[ \t]*{n}[ \t]*;"))], MULTILINE);
    let declared = declaration.search(body, 0)?;
    let group = |g: &str| declaration.names.get(g).and_then(|&k| Some(body[declared[2 * k]?..declared[2 * k + 1]?].iter().collect::<String>()));
    let (kind, stars) = (group("t")?, group("s")?);
    // pointer arithmetic on the value steps by its type: it must be the local's
    let same_type = !stars.is_empty() && {
        let cast = format!(r"\b{}\s*{}", kind, r"\*".repeat(stars.len()));
        super::rx(&[&cs(&cast)], 0).search(value, 0).is_some()
    };
    let scalar = stars.is_empty() && SCALARS.contains(&kind.as_str()) && !points(part, value);
    let operator = holds_operator(value);
    let element = !operator && written.first() == Some(&'&') && stars.len() == 1;
    let (from, to) = (statement.0 - part.opening, statement.1 - part.opening);
    // the end of the block the statement is in
    let mut depth = 0i64;
    let mut close = body.len();
    for (at, &c) in body.iter().enumerate().skip(to) {
        match c {
            '{' => depth += 1,
            '}' if depth == 0 => {
                close = at;
                break;
            }
            '}' => depth -= 1,
            _ => {}
        }
    }
    let mut reads = vec![];
    for m in finditer(&word, body, 0, body.len()) {
        let (a, b) = (m[0].unwrap(), m[1].unwrap());
        if (from..to).contains(&a) || (declared[0].unwrap()..declared[1].unwrap()).contains(&a) {
            continue;
        }
        if a < to || a >= close {
            return None;
        }
        let after = strip(&body[b..body.len().min(b + 8)]);
        let after: String = after.iter().collect();
        let before: String = body[..a].iter().rev().filter(|c| !c.is_whitespace()).take(2).collect();
        let stored = re(r"^(?:=(?!=)|\+\+|--|(?:<<|>>|[-+*/%|&^])=)").match_at(&cs(&after), 0).is_some();
        let address = before.starts_with('&') && !before.starts_with("&&");
        // `*p` of an element's address, `p = &T[i].m;`, is the element, which may be stored to as well
        if element && before.starts_with('*') {
            let star = body[..a].iter().rposition(|&c| c == '*').unwrap();
            let unary = body[..star].iter().rev().find(|c| !c.is_whitespace()).is_none_or(|&c| "(,;{}=<>!&|+-*/%~?:[".contains(c));
            if unary && !after.starts_with("->") && !after.starts_with(['[', '(', '.']) {
                reads.push((part.opening + star, part.opening + b, strip(&written[1..]).to_vec()));
                continue;
            }
        }
        let arithmetic = after.starts_with('+') || after.starts_with('-') && !after.starts_with("->") || after.starts_with('[') || before.starts_with('+') || before.starts_with('-');
        if stored || address || before == "++" || before == "--" || arithmetic && !same_type && !(scalar && !after.starts_with('[')) {
            return None;
        }
        // a cast or dereference in the value binds looser than the postfix operator after the read
        let postfix = (text.starts_with('*') || text.starts_with('(')) && (after.starts_with("->") || after.starts_with('[') || after.starts_with('.'));
        // and an operator in the value looser than what stands beside the read, unless brackets or an `=` end both sides
        let mut left = body[..a].iter().rev().filter(|c| !c.is_whitespace());
        let opens = match left.next() {
            Some('=') => !matches!(left.next(), Some('=' | '!' | '<' | '>')),
            Some(&c) => "(,{;[".contains(c),
            None => true,
        } || body[..a].iter().collect::<String>().trim_end().ends_with("return");
        let closes = after.is_empty() || after.starts_with([')', ',', ';', ']']);
        let wrap = postfix || operator && !(opens && closes);
        let mut put = written.to_vec();
        if wrap {
            put.insert(0, '(');
            put.push(')');
        }
        reads.push((part.opening + a, part.opening + b, put));
    }
    let last = reads.last()?.1 - part.opening;
    // in a loop that starts after the statement, what follows the last read runs before the next pass reads again
    let looped = re(r"\b(?:for|while|do|goto)\b").search(&body[to..last], 0).is_some();
    if steady && !member_is_steady(part, value, body, (to, if looped { close } else { last })) {
        return None;
    }
    if !entered_from_the_top(body, to, last) {
        return None;
    }
    // a loop that starts after the statement: its next pass reads again after what follows the last read
    let repeats = re(r"\b(?:for|while|do)\b").search(&body[to..last], 0).is_some();
    let between = &body[to..if repeats { close } else { last }];
    for m in finditer(&re(r"(?<![\w.>])[A-Za-z_]\w*"), value, 0, value.len()) {
        let used: String = value[m[0].unwrap()..m[1].unwrap()].iter().collect();
        let changed = format!(r"(?<![\w.>]){used}\s*(?:=(?!=)|\+\+|--|(?:<<|>>|[-+*/%|&^])=)|(?:\+\+|--)\s*{used}\b|(?&)\s*{used}\b(?!\s*(?:->|\[))");
        if super::rx(&[&cs(&changed)], 0).search(between, 0).is_some() {
            return None;
        }
    }
    Some(reads)
}

fn group_text<'a>(t: &'a [char], hit: &[Option<usize>], names: &std::collections::HashMap<String, usize>, group: &str) -> Option<&'a [char]> {
    let k = *names.get(group)?;
    match (hit[2 * k], hit[2 * k + 1]) {
        (Some(a), Some(b)) => Some(&t[a..b]),
        _ => Some(&t[0..0]),
    }
}

/// The text of `source[from..to]` as a template writes it. Patterns match the blanked copy, whose positions are the source's,
/// so a captured `f("a", 1)` is written from the source: taken from the blanked copy it lost its strings, and a call with a
/// lone string argument still compiled. A comment is carried only when the span holds all of it (a `//` one with its line's
/// end): half a comment, or a `//` with the template's next text behind it, would comment code out.
fn carried(source: &[char], clean: &[char], marks: &[Hidden], from: usize, to: usize) -> Text {
    let mut out = slice(source, from, to).to_vec();
    for h in marks.iter().filter(|h| h.comment && h.start < to && from < h.end) {
        let line = source[h.start + 1] == '/';
        if h.start < from || h.end > to || (line && h.end == to) {
            for k in h.start.max(from)..h.end.min(to) {
                out[k - from] = clean[k];
            }
        }
    }
    out
}

// ---- where a replacement stands ------------------------------------------------------------------------------------

/// The end of the parenthesised text that starts the code at `at`, past its `)`.
fn past_parentheses(t: &[char], at: usize) -> Option<usize> {
    let open = at + t.get(at..)?.iter().position(|c| !c.is_whitespace())?;
    if t[open] != '(' {
        return None;
    }
    let mut depth = 0;
    for (i, &c) in t.iter().enumerate().skip(open) {
        match c {
            '(' => depth += 1,
            ')' if depth == 1 => return Some(i + 1),
            ')' => depth -= 1,
            _ => {}
        }
    }
    None
}

fn word_at(t: &[char], at: usize) -> (usize, String) {
    let from = at + t[at.min(t.len())..].iter().take_while(|c| c.is_whitespace()).count();
    let to = from + t[from.min(t.len())..].iter().take_while(|&&c| c.is_alphanumeric() || c == '_').count();
    (to, t[from.min(t.len())..to.min(t.len())].iter().collect())
}

/// The end of the one statement that starts the blanked text at `at`; `None` when it does not end there whole.
fn statement_end(t: &[char], at: usize, depth: usize) -> Option<usize> {
    let from = at + t.get(at..)?.iter().position(|c| !c.is_whitespace())?;
    if depth > 40 {
        return None;
    }
    match t[from] {
        ';' => return Some(from + 1),
        '{' => return close(t, from, '{', '}'),
        '}' | ')' => return None,
        _ => {}
    }
    let (after, word) = word_at(t, from);
    match word.as_str() {
        "if" => {
            let body = statement_end(t, past_parentheses(t, after)?, depth + 1)?;
            match word_at(t, body) {
                (rest, next) if next == "else" => statement_end(t, rest, depth + 1),
                _ => Some(body),
            }
        }
        "for" | "while" | "switch" => statement_end(t, past_parentheses(t, after)?, depth + 1),
        "do" => {
            let (rest, next) = word_at(t, statement_end(t, after, depth + 1)?);
            (next == "while").then(|| past_parentheses(t, rest)).flatten().and_then(|end| statement_end(t, end, depth + 1))
        }
        "else" => None,
        _ => {
            let (mut round, mut curly, mut ternary) = (0i32, 0i32, 0i32);
            for (i, &c) in t.iter().enumerate().skip(from) {
                match c {
                    '(' | '[' => round += 1,
                    ')' | ']' => round -= 1,
                    '{' => curly += 1,
                    '}' => curly -= 1,
                    '?' => ternary += 1,
                    // a label or `case`: it and the statement it names are one
                    ':' if round == 0 && curly == 0 && ternary == 0 => return statement_end(t, i + 1, depth + 1),
                    ':' => ternary -= 1,
                    ';' if round == 0 && curly == 0 => return Some(i + 1),
                    _ => {}
                }
                if round < 0 || curly < 0 {
                    return None;
                }
            }
            None
        }
    }
}

/// The whole statements a blanked piece of code is made of; `None` when it starts or ends inside one.
fn statements(t: &[char]) -> Option<Vec<(usize, usize)>> {
    let (mut found, mut at) = (vec![], 0);
    while let Some(skip) = t[at..].iter().position(|c| !c.is_whitespace()) {
        let end = statement_end(t, at + skip, 0)?;
        found.push((at + skip, end));
        at = end;
    }
    Some(found)
}

/// The `;` and `}` of a piece of code: how many statements end in it, when it is not made of whole ones.
fn ends(t: &[char]) -> usize {
    let mut round = 0i32;
    t.iter()
        .filter(|&&c| {
            round += i32::from(c == '(') - i32::from(c == ')');
            round <= 0 && matches!(c, ';' | '}')
        })
        .count()
}

/// Whether an edit that starts inside a statement still leaves as many statements there as before, counted from the
/// start of that statement: a part of one condition and a later statement, rewritten together.
fn same_around(clean: &[char], at: usize, to: usize, new: &[char]) -> bool {
    let mut round = 0i32;
    let start = clean[..at].iter().rposition(|&c| {
        round += i32::from(c == ')') - i32::from(c == '(');
        round <= 0 && matches!(c, ';' | '{' | '}')
    });
    let start = start.map_or(0, |i| i + 1);
    let mut written: Text = clean[start..at].iter().chain(new).copied().collect();
    let mut was = clean[start..to].to_vec();
    // an edit that ends inside blocks it does not close: close them, and count only when every body in both has its
    // braces, so that no statement added inside them can be the one that leaves a test or a loop
    let open = |t: &[char]| t.iter().map(|&c| i32::from(c == '{') - i32::from(c == '}')).sum::<i32>();
    let unclosed = open(&was);
    if unclosed > 0 {
        if open(&written) != unclosed || !all_braced(&was) || !all_braced(&written) {
            return false;
        }
        was.extend(std::iter::repeat_n('}', unclosed as usize));
        written.extend(std::iter::repeat_n('}', unclosed as usize));
    }
    matches!((statements(&was), statements(&written)), (Some(a), Some(b)) if a.len() == b.len())
}

/// Whether every `if`, `for`, `while`, `switch`, `else` and `do` of a blanked piece of code has a body in braces
/// (`else if` and a `do`'s closing `while` aside).
fn all_braced(t: &[char]) -> bool {
    let word = |c: char| c.is_alphanumeric() || c == '_';
    let mut i = 0;
    while i < t.len() {
        if !word(t[i]) {
            i += 1;
            continue;
        }
        let (end, name) = word_at(t, i);
        let after = match name.as_str() {
            "if" | "for" | "while" | "switch" => past_parentheses(t, end),
            "else" | "do" => Some(end),
            _ => {
                i = end;
                continue;
            }
        };
        let Some(after) = after else { return false };
        let body = t[after..].iter().find(|c| !c.is_whitespace());
        let closes_a_do = name == "while" && body == Some(&';') && t[..i].iter().rfind(|c| !c.is_whitespace()) == Some(&'}');
        if !(body == Some(&'{') || closes_a_do || name == "else" && word_at(t, after).1 == "if") {
            return false;
        }
        i = end;
    }
    true
}

/// Whether the statement that starts at `at` is the body of an `if`, `else`, `for`, `while` or `do` written without braces.
fn unbraced_body(clean: &[char], at: usize) -> bool {
    let Some(last) = clean[..at].iter().rposition(|c| !c.is_whitespace()) else { return false };
    let word_before = |end: usize| -> String {
        let from = clean[..end].iter().rposition(|&c| !(c.is_alphanumeric() || c == '_')).map_or(0, |i| i + 1);
        clean[from..end].iter().collect()
    };
    if clean[last] != ')' {
        return matches!(word_before(last + 1).as_str(), "else" | "do");
    }
    let mut depth = 0;
    for i in (0..=last).rev() {
        match clean[i] {
            ')' => depth += 1,
            '(' if depth == 1 => {
                let Some(end) = clean[..i].iter().rposition(|c| !c.is_whitespace()) else { return false };
                return matches!(word_before(end + 1).as_str(), "if" | "for" | "while" | "switch");
            }
            '(' => depth -= 1,
            _ => {}
        }
    }
    false
}

/// Whether a statement may begin after what stands before `at` (or `at` itself): a `;`, a brace, a label's `:` or a preprocessor line.
fn at_boundary(clean: &[char], at: usize) -> bool {
    if clean.get(at).is_some_and(|c| matches!(c, ';' | '{' | '}')) {
        return true;
    }
    let Some(last) = clean[..at].iter().rposition(|c| !c.is_whitespace()) else { return true };
    let line = clean[..last].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1);
    matches!(clean[last], ';' | '{' | '}' | ':') || clean[line..=last].iter().find(|c| !c.is_whitespace()) == Some(&'#')
}

const DECLARATION: &str = r"^(?:(?:struct|union|enum|unsigned|signed|const|volatile|register|static)\s+)*(?!(?:return|goto|else|break|continue|case|do|sizeof)\b)[A-Za-z_]\w*(?![\w])[\s*]+(?<![\w])[A-Za-z_]\w*\s*[;=\[,]";

/// The text to write for an edit of `clean[from..to]` into `out`, or `None` when no spelling of it keeps the program's
/// shape. A replacement of one statement by none or several, where that statement was the body of an `if` or a loop
/// without braces, gets braces: without them only its first statement would stay under the test. Declines where braces
/// cannot say what was meant: a replacement that starts inside a statement, or covers the body and what follows it, and a
/// declaration straight after a label.
fn placed(clean: &[char], from: usize, to: usize, out: Text) -> Option<Text> {
    // a match often starts far above its change, at a name or a brace it writes back: that part is as it was, so the
    // edit is read from the last statement the two share
    let written = blank(&out);
    let shared = clean[from..to].iter().zip(&written).take_while(|(a, b)| a == b).count();
    let (mut kept, mut round) = (0, 0i32);
    for (i, &c) in written[..shared].iter().enumerate() {
        round += i32::from(c == '(') - i32::from(c == ')');
        if round <= 0 && matches!(c, ';' | '{' | '}') {
            kept = i + 1;
        }
    }
    let at = from + kept;
    let rest = place(clean, at, to, out[kept..].to_vec())?;
    Some(out[..kept].iter().copied().chain(rest).collect())
}

fn place(clean: &[char], from: usize, to: usize, out: Text) -> Option<Text> {
    let at = from + clean[from..].iter().take_while(|c| c.is_whitespace()).count();
    let old = &clean[at.min(to)..to];
    let new = blank(&out);
    let (before, after) = (statements(old), statements(&new));
    let unbraced = unbraced_body(clean, at);
    let labelled = clean[..at].iter().rfind(|c| !c.is_whitespace()) == Some(&':');
    if labelled && after.as_ref().and_then(|found| found.first()).is_some_and(|&(a, b)| re(DECLARATION).search(&new[a..b], 0).is_some()) {
        return None;
    }
    let one = |found: &Option<Vec<(usize, usize)>>| found.as_ref().is_some_and(|f| f.len() == 1);
    let same_count = match (&before, &after) {
        (Some(a), Some(b)) => a.len() == b.len(),
        _ => ends(old) == ends(&new),
    };
    let is_if = |t: &[char]| word_at(t, 0).1 == "if";
    // an `if` written where an `else` follows would take that `else`
    let ends_in_if = before.as_ref().and_then(|found| found.last()).is_some_and(|&(a, _)| is_if(&old[a..]));
    let steals = one(&after) && is_if(&new) && !ends_in_if && word_at(clean, to).1 == "else";
    if !unbraced && !steals {
        return (same_count || at_boundary(clean, at) || same_around(clean, at, to, &new)).then_some(out);
    }
    if one(&before) && (!one(&after) || steals) {
        let first = new.iter().position(|c| !c.is_whitespace());
        let last = new.iter().rposition(|c| !c.is_whitespace()).map_or(0, |i| i + 1);
        let mut braced = out[..first.unwrap_or(0)].to_vec();
        braced.push('{');
        if let Some(first) = first {
            braced.push(' ');
            braced.extend_from_slice(&out[first..last]);
            braced.push(' ');
        }
        braced.push('}');
        braced.extend_from_slice(&out[if first.is_some() { last } else { 0 }..]);
        return Some(braced);
    }
    // the same statements, the first still the one under the test
    let kept = match (&before, &after) {
        (Some(a), Some(b)) if a.len() == b.len() => a.first().zip(b.first()).is_none_or(|(x, y)| a.len() == 1 || old[x.0..x.1] == new[y.0..y.1]),
        _ => before.is_none() && same_count,
    };
    kept.then_some(out)
}

/// Whether a group that reads identifiers took `return`, `goto` or `else` for one: `return v;` then reads as a
/// declaration of `v` with the type `return`. A pattern whose group spells the word asked for it.
fn keyword_as_name(pattern: &str, hit: &[Option<usize>], names: &std::collections::HashMap<String, usize>, clean: &[char]) -> bool {
    names.iter().any(|(name, &k)| {
        let (Some(from), Some(to)) = (hit[2 * k], hit[2 * k + 1]) else { return false };
        let word: String = strip(&clean[from..to]).iter().collect();
        if !matches!(word.as_str(), "return" | "goto" | "else") {
            return false;
        }
        let next = clean[to..].iter().find(|c| !(c.is_whitespace() || **c == '*'));
        if !next.is_some_and(|c| c.is_alphabetic() || *c == '_') {
            return false;
        }
        let Some(start) = pattern.find(&format!("(?P<{name}>")) else { return true };
        let mut depth = 0;
        let body: String = pattern[start..]
            .chars()
            .take_while(|&c| {
                depth += i32::from(c == '(') - i32::from(c == ')');
                depth > 0
            })
            .collect();
        // a group that reads any text (a lead-in, a prefix) took the word knowingly; one that reads a name did not
        !body.contains(&word) && !body.contains("[^") && !body.contains(r"[\s\S]")
    })
}

/// Whether a site that writes nothing took a whole `return x;` or `goto l;` through a pattern that does not say the
/// word: `\w+ (?:temp|var)_\w+;`, meant for declarations, reads `return var_v0;` as one.
fn deletes_a_jump(pattern: &str, hit: &[Option<usize>], clean: &[char]) -> bool {
    let (Some(from), Some(to)) = (hit[0], hit[1]) else { return false };
    let text: String = clean[from..to].iter().collect();
    let Some(text) = text.trim().strip_suffix(';') else { return false };
    let mut words = text.split_whitespace();
    let (Some(word @ ("return" | "goto")), Some(name), None) = (words.next(), words.next(), words.next()) else { return false };
    !pattern.contains(word) && name.trim_start_matches('*').chars().all(|c| c.is_alphanumeric() || c == '_')
}

/// `apply(rule, source, name, asm, header)`: `[(family, source)]`; `None` when a pattern is one pyre cannot compile.
/// Where a declaration goes at the head of a body: the start of its first line that is not blank and does not declare a
/// local (`T name;`, `T *a, b[4];`, `T name = value;`), so it follows the leading declarations, as C89 asks.
fn body_head(clean: &[char], opening: usize, end: usize) -> usize {
    let decl = re(r"^[ \t]*(?:(?:struct|union|enum|unsigned|signed|const|volatile|register|static)\s+)*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?[\s*]+[A-Za-z_]\w*\s*(?:\[[^\]\n]*\]\s*)*(?:=[^;\n]*)?(?:,[\s*]*[A-Za-z_]\w*\s*(?:\[[^\]\n]*\]\s*)*(?:=[^;\n]*)?)*;[ \t]*$");
    let statement = re(r"^\s*(?:return|goto|break|continue|case|default|else|do|if|while|for|switch)\b");
    // a declaration whose initializer list runs over several lines (`f32 t[8] = {` ... `};`)
    let braced = re(r"^[ \t]*(?:(?:struct|union|enum|unsigned|signed|const|volatile|register|static)\s+)*[A-Za-z_]\w*(?:\s+[A-Za-z_]\w*)?[\s*]+[A-Za-z_]\w*\s*(?:\[[^\]\n]*\]\s*)*=\s*\{");
    let mut at = opening + 1;
    // the rest of the brace's own line
    while at < end && clean[at] != '\n' {
        if !clean[at].is_whitespace() {
            return opening + 1;
        }
        at += 1;
    }
    at += 1;
    while at < end {
        let stop = clean[at..end].iter().position(|&c| c == '\n').map_or(end, |p| at + p);
        let line = &clean[at..stop];
        let blank = line.iter().all(|c| c.is_whitespace());
        if let Some(m) = braced.search(line, 0).filter(|_| statement.search(line, 0).is_none() && decl.search(line, 0).is_none()) {
            // past the list's closing brace and the `;` after it, to the end of that line
            let mut depth = 0i64;
            let mut i = at + m[1].unwrap() - 1;
            let mut closed = None;
            while i < end {
                match clean[i] {
                    '{' => depth += 1,
                    '}' => {
                        depth -= 1;
                        if depth == 0 {
                            closed = Some(i);
                            break;
                        }
                    }
                    _ => {}
                }
                i += 1;
            }
            let Some(closed) = closed else { return at };
            let mut j = closed + 1;
            while j < end && clean[j] != '\n' && clean[j].is_whitespace() {
                j += 1;
            }
            if j >= end || clean[j] != ';' {
                return at;
            }
            at = clean[j..end].iter().position(|&c| c == '\n').map_or(end, |p| j + p) + 1;
            continue;
        }
        if !blank && (statement.search(line, 0).is_some() || decl.search(line, 0).is_none()) {
            return at;
        }
        at = stop + 1;
    }
    opening + 1
}

/// Conservative preprocessing boundary for textual rewrites: no macro invocations in non-directive
/// source/header tokens, not C type/alias/namespace equivalence. Callers supply complete preprocessing facts.
/// Unknown options and includes refuse: this pure library neither runs a preprocessor nor opens includes.
/// Source is the shared index's primary key; every other fact affecting this answer is in the secondary key.
pub fn macro_free_context(source: &[char], name: &[char], header: Option<&[char]>, flags: Option<&str>, preprocessing: Option<&str>) -> bool {
    let (Some(header), Some(flags), Some(preprocessing)) = (header, flags, preprocessing) else { return false };
    let key = format!("rules.macro_free_context\0{}:{}{}:{}{}:{}", name.len(), name.iter().collect::<String>(), header.len(), header.iter().collect::<String>(), flags.len(), flags);
    let key = format!("{key}{}:{preprocessing}", preprocessing.len());
    crate::index::cached(source, &key, || {
        let meter = crate::pyre::Meter::start(APPLY_STEP_BUDGET);
        let Ok(facts) = crate::json::parse(preprocessing) else { return false };
        let crate::json::Json::Object(entries) = &facts else { return false };
        if entries.len() != 2 || !matches!(facts.get("complete"), Some(crate::json::Json::Bool(true))) { return false }
        let Some(predefines) = facts.get("predefines").and_then(crate::json::Json::as_str) else { return false };
        let predefines = cs(predefines);
        // A complete macro dump has no unresolved conditionals or executable declarations.
        // Merely tagging a fragment of a header as complete is not an inventory.
        let inventory: String = blank(&predefines).iter().collect();
        if inventory.lines().any(|line| {
            let line = line.trim();
            !line.is_empty() && !line.strip_prefix('#').is_some_and(|s| {
                s.trim_start().strip_prefix("define").is_some_and(|rest| rest.starts_with(char::is_whitespace))
            })
        }) { return false }

        let mut options = flags.split_whitespace();
        while let Some(option) = options.next() {
            match option {
                "-O0" | "-O1" | "-O2" | "-O3" | "-mips1" | "-mips2" | "-mips3" | "-mips4"
                | "-non_shared" | "-Xcpluscomm" | "-Wab,-r4300_mul" | "-g" | "-g0" | "-g1" | "-g2" | "-g3"
                | "-ansi" | "-std=c89" | "-std=c90" | "-std=c99" => {},
                "-G" => if !options.next().is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit())) { return false },
                "-woff" => if !options.next().is_some_and(|s| !s.is_empty() && s.bytes().all(|c| c.is_ascii_digit() || c == b',')) { return false },
                _ => return false,
            }
        }
        let mut macros = std::collections::BTreeSet::new();
        let mut executable = String::new();
        for text in [source, header, predefines.as_slice()] {
            let raw: String = text.iter().collect();
            if raw.contains("\\\n") || raw.contains("\\\r\n") || raw.contains("??") { return false }
            let clean = blank(text);
            let clean: String = clean.iter().collect();
            // Translation-phase splicing, universal characters, digraphs and trigraphs can hide tokens
            // from a textual lexer. Refuse them rather than interpreting only part of the input.
            if clean.contains('\\') || clean.contains("%:") || clean.contains("??") { return false }
            for line in clean.lines() {
                if let Some(directive) = line.trim_start().strip_prefix('#') {
                    let directive = directive.trim_start();
                    let end = directive.find(|c: char| !(c.is_ascii_alphanumeric() || c == '_')).unwrap_or(directive.len());
                    match &directive[..end] {
                        "define" | "undef" | "if" | "ifdef" | "ifndef" | "elif" | "else" | "endif" | "line" => {},
                        _ => return false,
                    }
                    if &directive[..end] == "define" && macros_of(&cs(line)).len() != 1 { return false }
                } else {
                    if line.contains('#') { return false }
                    executable.push_str(line);
                    executable.push('\n');
                }
            }
            for (name, _) in macros_of(&cs(&clean)) {
                macros.insert(name.iter().collect::<String>());
            }
        }
        // Reserved preprocessing names include builtins such as __LINE__ and __COUNTER__.
        // Every user macro is refused when used, even if its replacement does not name the changed local:
        // this covers function/object aliases, argument stringification and token concatenation.
        executable.split(|c: char| !(c.is_ascii_alphanumeric() || c == '_'))
            .filter(|s| !s.is_empty())
            .all(|word| !word.starts_with("__")
                && !(word.starts_with('_') && word.chars().nth(1).is_some_and(char::is_uppercase))
                && !matches!(word, "asm" | "_asm" | "alloca" | "_alloca")
                && !macros.contains(word)) && !meter.gave_up()
    })
}

pub fn apply(rule: &RuleSpec, source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    apply_with_context(rule, source, name, asm, Some(header), None, None)
}

/// Explicit preprocessing facts. Legacy entry points deliberately cannot satisfy a context guard.
pub fn apply_with_context(rule: &RuleSpec, source: &[char], name: &[char], asm: &[char], header: Option<&[char]>, flags: Option<&str>, preprocessing: Option<&str>) -> Option<Vec<(String, Text)>> {
    let meter = crate::pyre::Meter::start(APPLY_STEP_BUDGET);
    if rule.sites.iter().any(|s| s.guards.iter().any(|g| g.macro_free_context))
        && !macro_free_context(source, name, header, flags, preprocessing) {
        return Some(vec![]);
    }
    let header = header.unwrap_or(&[]);
    let children = apply_within(rule, source, name, asm, header);
    if !meter.gave_up() {
        return children;
    }
    // A search that gave up answered "no match", and a guard that asks for something's absence, or a rewrite of every use, takes
    // that for the truth: what was made this way may be another program. So the rule makes nothing here, and says so.
    let each = rule.each.as_ref().map_or(&[][..], |each| &each.0[..]);
    let family: String = if rule.all_family.is_empty() { each } else { &rule.all_family }.iter().collect();
    let function: String = name.iter().collect();
    eprintln!("decomprepair: a search of the rule making `{family}` on {function} spent its step budget ({} steps in all); no children from it", meter.steps());
    children.map(|_| vec![])
}

fn apply_within(rule: &RuleSpec, source: &[char], name: &[char], asm: &[char], header: &[char]) -> Option<Vec<(String, Text)>> {
    let asks = |s: &SiteSpec| s.pattern.contains("@PARAM") || s.template.iter().collect::<String>().contains("@PARAM");
    let parameters: Vec<Text> = if rule.sites.iter().any(asks) {
        let span = view(source, name).and_then(|part| Some((signature_span(&part)?, part)));
        span.map(|((from, to), part)| parameter_names(slice(&part.clean, from, to))).unwrap_or_default()
    } else {
        vec![]
    };
    // the target's gate first: most functions lack what most gated rules ask of the listing, and compiling a rule's
    // patterns costs far more than reading the listing
    if rule.gate.iter().any(|entry| !asm_has(asm, entry)) {
        return Some(vec![]);
    }
    let mut compiled: Vec<(Regex, &SiteSpec, Text)> = vec![];
    for site in &rule.sites {
        let named = |text: &[char]| name_parameters(text, &parameters);
        let (pattern, template) = match (named(&cs(&site.pattern)), named(&site.template)) {
            (Some(pattern), Some(template)) => (expand(&pattern.iter().collect::<String>()), template),
            _ => (r"[^\s\S]".to_string(), vec![]),
        };
        compiled.push((Regex::new(&cs(&pattern), MULTILINE).ok()?, site, template));
    }
    let prepend = match &rule.prepend {
        Some((p, t)) => Some((Regex::new(p, MULTILINE).ok()?, t)),
        None => None,
    };
    let Some(part) = view(source, name) else { return Some(vec![]) };
    if part.end - part.opening > MAX_BODY {
        return Some(vec![]);
    }
    if rule.condition_without_branch && !not_one_branch_per_condition(asm, slice(&part.clean, part.opening, part.end)) {
        return Some(vec![]);
    }
    let top = find(source, name)?.0;
    let top = source[..top.min(source.len())].iter().rposition(|&c| c == '\n').map_or(0, |p| p + 1);
    let asks_asm = rule.sites.iter().any(|s| s.guards.iter().any(|g| g.asm.is_some()));
    let code = if asks_asm { asm_code(asm) } else { vec![] };
    let marks = crate::index::cached(source, "csource.hidden", || hidden(source));
    // The source with only its comments blanked, at the same positions: what a guard compares, so that two different
    // literals of one length (`'a'`, `'b'`) are not the same text, and what `:strip` trims, so a literal is never an edge.
    let code_text = crate::index::cached(source, "rules.code_text", || {
        let mut text = blank(source);
        for h in marks.iter().filter(|h| !h.comment) {
            text[h.start..h.end].copy_from_slice(&source[h.start..h.end]);
        }
        text
    });
    let template_re = re(r"\{(\w+)(?::(strip))?\}");
    let (mut found, mut taken): (Vec<Edit>, Vec<(usize, usize)>) = (vec![], vec![]);
    let signature = signature_span(&part);
    // what the first edit's `asm_matches` captured, for the prepended line
    let mut first_captured: Vec<(usize, Vec<(String, Text)>)> = vec![];
    let mut row_reads: Vec<RowRead> = vec![];
    // (the edit's start, its site), and the locals the sites fold away
    let mut taken_by: Vec<(usize, usize)> = vec![];
    let mut folded: Vec<Text> = vec![];
    // (the edit's start, the reads an `inline_reads` edit rewrites with it)
    let mut followers: Vec<(usize, Vec<Edit>)> = vec![];
    // the reads of earlier folds, and whether each value must stay steady: a later `inline_reads` statement that holds
    // some of them folds with them written in its own value (`n = -w; a = n * c;`)
    let mut absorbable: Vec<(usize, usize, bool)> = vec![];
    // (the edit's start, the declaration its site adds at the head of the body)
    let mut declared: Vec<(usize, Text)> = vec![];
    // (the edit's start, the line its site puts before the function)
    let mut above: Vec<(usize, Text)> = vec![];
    // (the edit's start, where the line of its site's `nearest` match starts, the statement its site puts before it)
    let mut staged: Vec<(usize, usize, Text)> = vec![];
    // (the edit's start, a local the function must not use afterwards)
    let mut vanishing: Vec<(usize, Text)> = vec![];
    // what each group of the edits made so far captured, the first one of a name: `@SAME:name@` and `{same:name}`
    let mut bound: Vec<(String, Text)> = vec![];
    // Each `asm_matches` pattern, as filled for a site's match, and what it matched in the listing: a site with a thousand
    // matches names a few dozen callees or symbols, and each search walks the whole listing (8 seconds for one rule on a
    // 3,870-line function before).
    let mut listed: std::collections::HashMap<Text, std::rc::Rc<(Regex, Vec<Vec<Option<usize>>>)>> = Default::default();
    for (number, (pattern, site, site_template)) in compiled.iter().enumerate() {
        let earlier = taken.len();
        let agreeing;
        let pattern = if site.pattern.contains("@SAME:") {
            // a site whose template names a parameter the function lacks edits nothing: left to run, its empty
            // template deleted what it matched (`f();` became `;`)
            if name_parameters(&site.template, &parameters).is_none() {
                continue;
            }
            let Some(written) = name_parameters(&cs(&site.pattern), &parameters) else { continue };
            let Some(filled) = fill_same(&cs(&expand(&written.iter().collect::<String>())), SAME_MATCH, &bound, true) else { continue };
            let Ok(filled) = Regex::new(&filled, MULTILINE) else { continue };
            agreeing = filled;
            &agreeing
        } else {
            pattern
        };
        let spans: Vec<(usize, usize)> = match site.place {
            Place::Body => vec![(part.opening, part.end)],
            Place::Signature => signature.into_iter().collect(),
            Place::Declarations => vec![(0, top)],
            Place::ReturnType => return_type_span(&part, name, top).into_iter().collect(),
            Place::Helpers => helper_spans(&part, name),
            Place::Macros => macro_spans(&part),
        };
        // `literals`: the pattern reads the literals themselves, as only the comments are blanked in `code_text`
        // One site offered only match by match: no child holds two of its edits, so two of them may rewrite the same text
        // around them (one unset read as each local it could have been).
        let alternatives = rule.sites.len() == 1 && rule.all_family.is_empty() && rule.cross.is_none();
        let read: &[char] = if site.literals { &code_text } else { &part.clean };
        let gives_way = site.guards.iter().any(|g| g.gives_way);
        // (in order of their starts: a match taken makes those inside it overlap, so they are passed over as before)
        let every_start = |from: usize, to: usize| {
            let text = &read[..to.min(read.len())];
            let (mut hits, mut at) = (vec![], from);
            while let Some(hit) = pattern.search_from(text, at, false) {
                at = hit[0].unwrap() + 1;
                hits.push(hit);
            }
            hits
        };
        // `sort_statements`: the pattern of one statement of the run
        let run_statement = match &site.sort {
            None => None,
            Some(sort) => match Regex::new(&cs(&expand(&sort.statement)), MULTILINE) {
                Ok(p) => Some(p),
                Err(_) => continue,
            },
        };
        for mut hit in spans.iter().flat_map(|&(from, to)| if gives_way { every_start(from, to) } else { finditer(pattern, read, from, to) }) {
            // `sort_statements`: the site is the whole run its group starts, and the group is written sorted
            let mut sorted: Option<Text> = None;
            if let (Some(sort), Some(statement)) = (&site.sort, &run_statement) {
                let Some(&k) = pattern.names.get(&sort.group) else { continue };
                let (Some(from), Some(to)) = (hit[2 * k], hit[2 * k + 1]) else { continue };
                // (the run is lengthened at the site's end: a group with pattern behind it cannot grow)
                if hit[1] != Some(to) || site.place != Place::Body || site.literals {
                    continue;
                }
                let Some((stop, text)) = sorted_run(sort, statement, source, &part.clean, header, &marks, from, to, (top, part.end)) else { continue };
                hit[1] = Some(stop);
                hit[2 * k + 1] = Some(stop);
                sorted = Some(text);
            }
            let (start, end) = (hit[0].unwrap(), hit[1].unwrap());
            // Any overlap with an earlier site's span, not only a start inside it: a match that began before a taken
            // span and ran into it put both edits into one child, which no compiler took.
            let overlapping: Vec<(usize, usize)> =
                taken.iter().copied().filter(|&(a, b)| if start == end { a <= start && start < b } else { start < b && a < end }).collect();
            let held = |&(a, b): &(usize, usize)| start <= a && b <= end && absorbable.iter().any(|r| (r.0, r.1) == (a, b));
            // (a statement a site deletes takes the reads in it with it: a dead copy of a folded local)
            if !overlapping.is_empty() && !((site.inline_reads.is_some() || site_template.is_empty()) && overlapping.iter().all(held)) {
                continue;
            }
            // the groups the site can name: its own, and those of its `nearest` match
            let mut names = std::borrow::Cow::Borrowed(&pattern.names);
            let mut nearest_at = None;
            if let Some(nearest) = &site.nearest {
                let held = std::cell::RefCell::new(vec![]);
                let filled = fill_asm_slots(&cs(nearest), |n| {
                    let text = strip(group_text(&code_text, &hit, &pattern.names, n).unwrap_or(&[])).to_vec();
                    if !site.guards.iter().any(|g| g.keeps && g.group == n) {
                        held.borrow_mut().push(text.clone());
                    }
                    text
                });
                let Ok(p) = Regex::new(&cs(&expand(&filled.iter().collect::<String>())), MULTILINE) else { continue };
                let Some(found) = nearest_before_holding(&part.clean, part.opening, start, &p, &held.into_inner()) else { continue };
                let own = hit.len() / 2;
                names.to_mut().extend(p.names.iter().map(|(name, &k)| (name.clone(), own + k)));
                nearest_at = found[0];
                hit.extend(found);
            }
            if let Some((name, spare)) = &site.spare_local {
                let like: String;
                let wanted = match spare {
                    Spare::Type(wanted) => wanted,
                    Spare::Like(group) => {
                        let Some(local) = group_text(&code_text, &hit, &names, group) else { continue };
                        let head = slice(&part.clean, part.opening + 1, body_head(&part.clean, part.opening, part.end));
                        let Some(reads) = declared_type_text(head, local) else { continue };
                        like = escape(&cs(&reads)).iter().collect();
                        &like
                    }
                };
                let Some((a, b)) = spare_local(&part.clean, part.opening, part.end, (start, end), wanted) else { continue };
                names.to_mut().insert(name.clone(), hit.len() / 2);
                hit.extend([Some(a), Some(b)]);
            }
            if let Some((name, wanted)) = &site.unset_local {
                let Some((a, b)) = unset_local(&part.clean, part.opening, part.end, wanted) else { continue };
                names.to_mut().insert(name.clone(), hit.len() / 2);
                hit.extend([Some(a), Some(b)]);
            }
            let names = names.as_ref();
            if !site.literals && (keyword_as_name(&site.pattern, &hit, names, &part.clean) || site.template.is_empty() && deletes_a_jump(&site.pattern, &hit, &part.clean)) {
                continue;
            }
            let mut captured: Vec<(String, Text)> = vec![];
            let mut types: Vec<(String, Text)> = vec![];
            let holds = site.guards.iter().all(|g| {
                if g.gives_way {
                    return true;
                }
                if let Some(wanted) = &g.asm {
                    let Some(wanted) = fill_same(&cs(wanted), SAME_TEXT, &bound, true) else { return false };
                    let filled = fill_asm_slots(&wanted, |n| {
                        strip(group_text(&code_text, &hit, names, n).unwrap_or(&[])).to_vec()
                    });
                    // `{=expression}`: a number worked out from the site's groups and what its earlier guards lent
                    let lent = |n: &str| match types.iter().find(|(name, _)| name == n) {
                        Some((_, read)) => Some(read.iter().collect()),
                        None => same_value(n, &bound).unwrap_or_else(|| group_or_capture(&code_text, &hit, names, &captured, n)),
                    };
                    let Some(filled) = fill_computed(&filled, &lent) else { return false };
                    let searched = match listed.get(&filled) {
                        Some(searched) => searched.clone(),
                        None => {
                            let Ok(p) = Regex::new(&filled, MULTILINE) else { return false };
                            let hits = if g.per_call.is_none() { p.find_all(&code) } else { vec![] };
                            let searched = std::rc::Rc::new((p, hits));
                            // (a pattern one `per_call` guard filled holds no hits for a guard that reads them all)
                            if g.per_call.is_none() {
                                listed.insert(filled.clone(), searched.clone());
                            }
                            searched
                        }
                    };
                    let (p, hits) = (&searched.0, &searched.1);
                    let body = slice(&code_text, part.opening, part.end);
                    let fits = |m: &Vec<Option<usize>>| {
                        g.holds.as_ref().is_none_or(|condition| {
                            crate::int_expr::holds(condition, &|n: &str| {
                                or_address(asm, n, |n| {
                                    if let Some(value) = same_value(n, &bound) {
                                        return value;
                                    }
                                    group_text(&code, m, &p.names, n)
                                        .or_else(|| group_text(&code_text, &hit, names, n))
                                        .map(|t| t.iter().collect())
                                })
                            })
                        }) && g.symbol_at.as_ref().is_none_or(|(symbol, base, offset)| {
                            let symbol = strip(group_text(&code_text, &hit, names, symbol).unwrap_or(&[]));
                            match (group_text(&code, m, &p.names, base), group_text(&code, m, &p.names, offset)) {
                                (Some(base), Some(offset)) => symbol_at(&code, symbol, base, offset),
                                _ => false,
                            }
                        }) && g.unnamed.as_ref().is_none_or(|wanted| {
                            group_text(&code, m, &p.names, wanted).is_some_and(|value| {
                                let word = format!(r"(?<![\w.>]){}\b", escape(value).iter().collect::<String>());
                                !value.is_empty() && super::rx(&[&cs(&word)], 0).search(body, 0).is_none()
                            })
                        })
                    };
                    let found_match = match &g.per_call {
                        None => hits.iter().find(|m| fits(m)).cloned(),
                        Some(group) => {
                            let callee = strip(group_text(&code_text, &hit, names, group).unwrap_or(&[]));
                            call_match(p, &code, &part, callee, start, g.every_call, &fits)
                        }
                    };
                    let Some(m) = found_match else { return false };
                    for name in p.names.keys() {
                        if let Some(value) = group_text(&code, &m, &p.names, name) {
                            captured.push((name.clone(), value.to_vec()));
                        }
                    }
                    return true;
                }
                if let Some(condition) = &g.number {
                    return crate::int_expr::holds(condition, &|n: &str| {
                        or_address(asm, n, |n| same_value(n, &bound).unwrap_or_else(|| group_or_capture(&code_text, &hit, names, &captured, n)))
                    });
                }
                if g.looped || g.unlooped {
                    return inside_loop(&part.clean, part.opening, start) == g.looped;
                }
                if let Some(row) = &g.row {
                    let text = |group: &str| strip(group_text(&code_text, &hit, names, group).unwrap_or(&[]));
                    let members: Vec<&[char]> = row.members.iter().map(|m| text(m)).collect();
                    let Some(ty) = members_in_a_row(&part.clean, header, (top, part.end), text(&row.base), &members) else { return false };
                    types.extend(row.name.iter().map(|name| (name.clone(), cs(&ty))));
                    return true;
                }
                if g.keeps {
                    return true;
                }
                if g.not_volatile {
                    return not_volatile(&part.clean, strip(group_text(&code_text, &hit, names, &g.group).unwrap_or(&[])));
                }
                if g.unprototyped {
                    return called_unprototyped(&part.clean, header, strip(group_text(&code_text, &hit, names, &g.group).unwrap_or(&[])));
                }
                if let Some(at) = &g.member_at {
                    let offset = crate::int_expr::value(&at.offset, &|n: &str| same_value(n, &bound).unwrap_or_else(|| group_or_capture(&code_text, &hit, names, &captured, n)));
                    let base = strip(group_text(&code_text, &hit, names, &at.base).unwrap_or(&[]));
                    let read = offset.and_then(|offset| member_at(&part.clean, header, (top, part.end), base, offset, at.kind.as_deref(), at.inner));
                    types.extend(read.iter().map(|name| (at.name.clone(), name.clone())));
                    return read.is_some();
                }
                if let Some(near) = &g.near {
                    let Some(wanted) = fill_same(&cs(&near.pattern), SAME_TEXT, &bound, true) else { return false };
                    let filled = fill_asm_slots(&wanted, |n| {
                        strip(group_text(&code_text, &hit, names, n).unwrap_or(&[])).to_vec()
                    });
                    let Ok(p) = Regex::new(&filled, MULTILINE) else { return false };
                    let mut body = slice(&part.clean, part.opening, if near.around { part.end } else if near.through { end } else { start }).to_vec();
                    if near.around {
                        for k in start.max(part.opening)..end.min(part.opening + body.len()) {
                            if body[k - part.opening] != '\n' {
                                body[k - part.opening] = ' ';
                            }
                        }
                    }
                    if near.lacks {
                        for &(a, b) in &taken[..earlier] {
                            for k in a.max(part.opening)..b.min(part.opening + body.len()) {
                                if body[k - part.opening] != '\n' {
                                    body[k - part.opening] = ' ';
                                }
                            }
                        }
                    }
                    return p.search(&body, 0).is_some() != near.lacks;
                }
                let value = strip(group_text(&code_text, &hit, names, &g.group).unwrap_or(&[]));
                if g.macro_free_context {
                    return true; // The complete rule was checked before any matching or edits.
                }
                if g.same_at_reads {
                    let read = strip(g.others.first().and_then(|o| group_text(&code_text, &hit, names, o)).unwrap_or(&[]));
                    return same_at_reads(&part.clean, (top, part.opening, part.end), (start, end), value, read);
                }
                if g.unread_round {
                    return set_before_next_read(&part.clean, part.opening, part.end, (start, end), value) && !a_global(&part.clean, (top, part.end), value);
                }
                if let Some(wanted) = &g.declared {
                    let read = if value.is_empty() { None } else { declared_like(&part.clean, (top, part.end), wanted, value) };
                    types.extend(read.iter().flatten().cloned());
                    return read.is_some();
                }
                if let Some((base, member, wanted)) = &g.member_declared {
                    let text = |group: &str| strip(group_text(&code_text, &hit, names, group).unwrap_or(&[]));
                    // a helper's own parameters and locals, for a site in one: another helper may use the name for another type
                    let own = if start < top { (helper_start(&part.clean, start), end) } else { (top, part.end) };
                    let read = member_declared_like(&part.clean, header, own, text(base), text(member), wanted);
                    types.extend(read.iter().flatten().cloned());
                    return read.is_some();
                }
                if let Some(wanted) = &g.helper {
                    let read = if value.is_empty() { None } else { helper_like(&part, wanted, value) };
                    types.extend(read.iter().flatten().cloned());
                    return read.is_some();
                }
                if let Some(wanted) = &g.derives {
                    let base = if value.is_empty() { None } else { [&part.clean[..], &blank(header)[..]].iter().find_map(|text| base_of(text, value)) };
                    let read = base.and_then(|base| reads_as(wanted, &base));
                    types.extend(read.iter().flatten().cloned());
                    return read.is_some();
                }
                if let Some(m) = &g.member {
                    let text = |group: &str| strip(group_text(&code_text, &hit, names, group).unwrap_or(&[]));
                    let place = member_place(&part.clean, header, text(&m.record), text(&m.member), m.kind.as_deref().map(text));
                    return literal(text(&m.from)).zip(literal(text(&m.offset))).zip(place).is_some_and(|((from, offset), place)| from + place == offset);
                }
                if let Some(of) = &g.offset_of {
                    let text = |group: &str| strip(group_text(&code_text, &hit, names, group).unwrap_or(&[]));
                    let found = match &of.element {
                        None => offset_of_member(&part.clean, header, (top, part.end), text(&of.base), text(&of.member), of.kind.as_deref()),
                        Some(element) => element_member(&part.clean, header, (top, part.end), text(&of.base), text(&of.member), text(element), of.kind.as_deref()).map(|(place, stride, lent)| {
                            if let Some(name) = &of.stride {
                                captured.push((name.clone(), cs(&stride.to_string())));
                            }
                            (place, lent)
                        }),
                    };
                    let Some((place, lent)) = found else { return false };
                    // (the number goes where an `asm_matches` capture would: `number_holds` and `{=...}` read it there)
                    captured.push((of.name.clone(), cs(&place.to_string())));
                    types.extend(lent);
                    return true;
                }
                if let Some(kind) = &g.spare_parameter {
                    return start < top && spare_parameter(&part.clean, (start, end), value, kind);
                }
                if let Some((group, lent_as)) = &g.size_of {
                    let base = strip(group_text(&code_text, &hit, names, group).unwrap_or(&[]));
                    let Some(bytes) = size_of(&part.clean, header, (top, part.end), base) else { return false };
                    captured.push((lent_as.clone(), cs(&bytes.to_string())));
                    return true;
                }
                if g.product {
                    let of = |n: usize| g.others.get(n).and_then(|o| float_value(strip(group_text(&code_text, &hit, names, o).unwrap_or(&[]))));
                    let whole: Text = value.iter().copied().filter(|&c| c != 'u' && c != 'U').collect();
                    return literal(&whole).zip(of(0)).zip(of(1)).is_some_and(|((n, a), b)| f64::from(a * b) == n as f64);
                }
                if let Some(word) = &g.lacks {
                    // `{other}`: the text another group captured (a loop body that never names the local the site copies)
                    let word: Text = match word.strip_prefix('{').and_then(|w| w.strip_suffix('}')) {
                        Some(other) => strip(group_text(&code_text, &hit, names, other).unwrap_or(&[])).to_vec(),
                        None => cs(word),
                    };
                    let pattern = format!(r"(?<![\w.>]){}(?!\w)", escape(&word).iter().collect::<String>());
                    word.is_empty() || super::rx(&[&cs(&pattern)], 0).search(value, 0).is_none()
                } else if let Some(above) = g.compare {
                    let number = |text: &[char]| literal(text);
                    let than = g.others.first().map_or(&[][..], |o| strip(group_text(&code_text, &hit, names, o).unwrap_or(&[])));
                    number(value).zip(number(than)).is_some_and(|(a, b)| if above { a > b } else { a >= b })
                } else if let Some(plus) = g.apart {
                    let than = g.others.first().map_or(&[][..], |o| strip(group_text(&code_text, &hit, names, o).unwrap_or(&[])));
                    literal(value).zip(literal(than)).is_some_and(|(a, b)| b.checked_add(plus) == Some(a))
                } else if let Some(wanted) = &g.assigned_like {
                    every_assignment(&part, value, wanted)
                } else if let Some(values) = &g.holds_only {
                    only_holds(&part, header, value, values)
                } else if g.assigned_only {
                    only_assigned(&part, value)
                } else if g.unread {
                    // whether it is a local is asked last: reading declarations costs far more than the reads do
                    (never_read_after(&part.clean, part.opening, part.end, end, value)
                        || g.until_return && unread_until_return(&part.clean, part.opening, part.end, end, value)
                        || only_in_site(&part.clean, (top, part.opening, part.end), (start, end), value))
                        && !a_global(&part.clean, (top, part.end), value)
                } else if g.kept {
                    never_written_through(slice(&part.clean, part.opening, part.end), value)
                } else if g.equals_any {
                    g.others.iter().any(|o| strip(group_text(&code_text, &hit, names, o).unwrap_or(&[])) == value)
                } else if g.differs {
                    g.others.iter().all(|o| strip(group_text(&code_text, &hit, names, o).unwrap_or(&[])) != value)
                } else {
                    if g.others.first().is_some_and(|kind| kind == "byte_array") {
                        return file_byte_array(slice(&part.clean, 0, top), value);
                    }
                    let types = if g.others.first().is_some_and(|kind| kind == "int64") { INT64 } else { INTEGER };
                    declared_as(&part, types, value, top)
                }
            });
            if !holds {
                continue;
            }
            let Some(site_template) = &fill_same(site_template, SAME_TEXT, &bound, false) else { continue };
            if !floats_hold(site_template, &captured) {
                continue;
            }
            // (a type that did not take part would leave a declaration without one: no edit)
            let Some(template) = fill_types(&fill_captures(site_template, &captured), &types) else { continue };
            // (arithmetic on what a type read, as on a bit-field's mask, too)
            let numbers = |n: &str| {
                or_address(asm, n, |n| match types.iter().find(|(name, _)| name == n) {
                    Some((_, read)) => Some(read.iter().collect()),
                    None => same_value(n, &bound).unwrap_or_else(|| group_or_capture(&code_text, &hit, names, &captured, n)),
                })
            };
            let Some(template) = fill_computed(&template, &numbers) else { continue };
            // a line the site adds (`declare`, `declare_above`): what the target or a type lent, and arithmetic on it
            let line = |text: &Text| fill_types(&fill_captures(text, &captured), &types).and_then(|text| fill_computed(&text, &numbers));
            let declare = match site.declare.as_ref().map(line) {
                Some(None) => continue,
                filled => filled.flatten(),
            };
            let declare_above = match site.declare_above.as_ref().map(line) {
                Some(None) => continue,
                filled => filled.flatten(),
            };
            // `stage_before_nearest`: the line the `nearest` match starts must hold nothing before it
            let stage = match site.stage.as_ref().map(line) {
                Some(None) => continue,
                filled => filled.flatten(),
            };
            let stage_at = nearest_at.map(|at| part.clean[..at].iter().rposition(|&c| c == '\n').map_or(0, |i| i + 1));
            if stage.is_some() && !stage_at.zip(nearest_at).is_some_and(|(line, at)| line > part.opening && part.clean[line..at].iter().all(|c| c.is_whitespace()) && !unbraced_body(&part.clean, at)) {
                continue;
            }
            let in_body_of = |at: usize| at > part.opening && at < part.end;
            // `substitute`: the edits of one entry in `clean[from..to]`, at the source's positions. None when the pattern
            // cannot be built, a match would drop a literal, or nothing matched and the entry is not optional.
            let substitutions = |entry: &Substitute, spans: &[(usize, usize)]| -> Option<Vec<Edit>> {
                // (a group that took no text would make the pattern match what it never meant)
                let empty = std::cell::Cell::new(false);
                // (`{=expression}`, as in `asm_matches`; one without a value leaves the site alone)
                // `@SAME:name@`: what an earlier site captured, taken literally, as in the site's own `match`
                let pattern = fill_same(&cs(&entry.pattern), SAME_MATCH, &bound, true)?;
                let template = fill_same(&entry.template, SAME_TEXT, &bound, false)?;
                let filled = fill_asm_slots(&fill_computed(&pattern, &numbers)?, |n| {
                    let text = strip(group_text(&code_text, &hit, names, n).unwrap_or(&[])).to_vec();
                    empty.set(empty.get() || text.is_empty());
                    text
                });
                if empty.get() {
                    return None;
                }
                let p = Regex::new(&cs(&expand(&filled.iter().collect::<String>())), MULTILINE).ok()?;
                let mut edits: Vec<Edit> = vec![];
                for m in spans.iter().flat_map(|&(from, to)| finditer(&p, &part.clean, from, to)) {
                    let (from, to) = (m[0]?, m[1]?);
                    if from == to {
                        continue;
                    }
                    let own = |n: &str| p.names.get(n).and_then(|&k| Some((m[2 * k]?, m[2 * k + 1]?)));
                    let lookup = |n: &str| match own(n) {
                        Some((a, b)) => Some(code_text[a..b].iter().collect()),
                        None => numbers(n),
                    };
                    let text = fill_computed(&fill_types(&fill_captures(&template, &captured), &types)?, &lookup)?;
                    let (mut out, mut at): (Text, usize) = (vec![], 0);
                    let mut kept: Vec<(usize, usize)> = vec![];
                    for t in finditer(&template_re, &text, 0, text.len()) {
                        out.extend_from_slice(&text[at..t[0].unwrap()]);
                        let gname: String = text[t[2].unwrap()..t[3].unwrap()].iter().collect();
                        let inner = own(&gname);
                        let outer = names.get(&gname).and_then(|&k| Some((hit[2 * k]?, hit[2 * k + 1]?)));
                        if let Some((mut a, mut b)) = inner.or(outer) {
                            if t[4].is_some() || inner.is_none() {
                                let text = &code_text[a..b];
                                let left = text.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
                                b = a + left + strip(text).len();
                                a += left;
                            }
                            out.extend(carried(source, &part.clean, &marks, a, b));
                            if inner.is_some() {
                                kept.push((a, b));
                            }
                        }
                        at = t[1].unwrap();
                    }
                    out.extend_from_slice(&text[at..]);
                    // as for the site itself: a literal the match covers and no group of it carries would be dropped
                    if marks.iter().any(|h| !h.comment && h.start < to && from < h.end && !kept.iter().any(|&(a, b)| a <= h.start && h.end <= b)) {
                        return None;
                    }
                    // a group's text goes into the site's own replacement, which is looked at whole: only an edit of the body
                    // around the site changes statements where it stands
                    let around = in_body_of(from) && !matches!(entry.reach, Reach::Group(_));
                    let out = if around { placed(&part.clean, from, to, out)? } else { out };
                    edits.push((from, to, out));
                }
                (entry.optional || !edits.is_empty()).then_some(edits)
            };
            // the entries of each group, the earlier entry first where two would take the same text
            let mut inside: Vec<(&str, Vec<Edit>)> = vec![];
            let mut refused = false;
            for entry in &site.substitute {
                let Reach::Group(group) = &entry.reach else { continue };
                let span = names.get(group).and_then(|&k| Some((hit[2 * k]?, hit[2 * k + 1]?)));
                let Some(edits) = substitutions(entry, &span.into_iter().collect::<Vec<_>>()) else {
                    refused = true;
                    break;
                };
                let slot = match inside.iter().position(|(g, _)| *g == group.as_str()) {
                    Some(k) => k,
                    None => {
                        inside.push((group.as_str(), vec![]));
                        inside.len() - 1
                    }
                };
                for e in edits {
                    if !inside[slot].1.iter().any(|o| e.0 < o.1 && o.0 < e.1) {
                        inside[slot].1.push(e);
                    }
                }
            }
            if refused {
                continue;
            }
            let mut out: Text = vec![];
            let mut at = 0;
            let mut written: Vec<(usize, usize)> = vec![];
            for t in finditer(&template_re, &template, 0, template.len()) {
                out.extend_from_slice(&template[at..t[0].unwrap()]);
                let gname: String = template[t[2].unwrap()..t[3].unwrap()].iter().collect();
                if let Some((mut a, mut b)) = names.get(&gname).and_then(|&k| Some((hit[2 * k]?, hit[2 * k + 1]?))) {
                    // the run of a `sort_statements` site, in its new order
                    if let Some(text) = sorted.as_ref().filter(|_| site.sort.as_ref().is_some_and(|sort| sort.group == gname)) {
                        out.extend_from_slice(text);
                        written.push((a, b));
                        at = t[1].unwrap();
                        continue;
                    }
                    if t[4].is_some() {
                        let text = &code_text[a..b];
                        let left = text.iter().take_while(|&&c| crate::scan::py_isspace(c)).count();
                        b = a + left + strip(text).len();
                        a += left;
                    }
                    // the group's text with its `substitute` matches rewritten
                    let mut inner: Vec<&Edit> = inside.iter().filter(|(g, _)| *g == gname).flat_map(|(_, e)| e).filter(|e| a <= e.0 && e.1 <= b).collect();
                    inner.sort();
                    let mut from = a;
                    for e in inner {
                        out.extend(carried(source, &part.clean, &marks, from, e.0));
                        out.extend_from_slice(&e.2);
                        from = e.1;
                    }
                    out.extend(carried(source, &part.clean, &marks, from, b));
                    written.push((a, b));
                }
                at = t[1].unwrap();
            }
            out.extend_from_slice(&template[at..]);
            // The pattern saw a literal as spaces, so it may have matched one where it meant whitespace (`f\(\s*,`), cut one
            // in half, or taken two different ones for a repeated group. A literal no group carries would be dropped
            // without the rule knowing: no edit there.
            let stop = hit[1].unwrap();
            // (a `literals` site read them as they are: what it leaves out, it means to)
            if !site.literals && marks.iter().any(|h| !h.comment && h.start < stop && start < h.end && !written.iter().any(|&(a, b)| a <= h.start && h.end <= b)) {
                continue;
            }
            // only the parts of a body hold statements
            let in_body = matches!(site.place, Place::Body | Place::Helpers);
            // a site whose replacement is the text already there is no change: `; a++, a++)` with its two steps swapped
            // (unless `substitute` rewrites the body around it: looked at again there)
            let unchanged = !site.present && out.as_slice() == &source[start..hit[1].unwrap()];
            if in_body && !unchanged {
                let Some(placed) = placed(&part.clean, start, stop, out) else { continue };
                out = placed;
            }
            if unchanged && site.substitute.iter().all(|entry| matches!(entry.reach, Reach::Group(_))) {
                continue;
            }
            if let Some(rows) = &site.row_table {
                let text = |g: &str| strip(group_text(&code_text, &hit, names, g).unwrap_or(&[])).to_vec();
                let Some(named_at) = names.get(&rows.table).and_then(|&k| hit[2 * k]) else { continue };
                let element = rows.element.as_deref().map(text).unwrap_or_default();
                row_reads.push(RowRead { start, named_at, table: text(&rows.table), stride: text(&rows.row), element });
            }
            // `substitute` around the site: edits that go with the site's own, as an `inline_reads` site's reads do
            let mut around: Vec<Edit> = vec![];
            for entry in &site.substitute {
                let spans = match entry.reach {
                    Reach::Group(_) => continue,
                    Reach::After => vec![(stop, part.end)],
                    Reach::Before => vec![(part.opening, start)],
                    Reach::Body => vec![(part.opening, start), (stop, part.end)],
                    Reach::Block => vec![(stop, block_end(&part.clean, stop, part.end))],
                };
                let Some(edits) = substitutions(entry, &spans) else {
                    refused = true;
                    break;
                };
                for e in edits {
                    if !around.iter().any(|o| e.0 < o.1 && o.0 < e.1) {
                        around.push(e);
                    }
                }
            }
            if refused || unchanged && around.is_empty() || !alternatives && around.iter().any(|r| taken.iter().any(|&(a, b)| r.0 < b && a < r.1)) {
                continue;
            }
            if let Some((local, value)) = &site.inline_reads {
                let group = |g: &str| names.get(g).and_then(|&k| Some((hit[2 * k]?, hit[2 * k + 1]?)));
                let (Some((la, lb)), Some((va, vb))) = (group(local), group(value)) else { continue };
                let local = strip(&part.clean[la..lb]).to_vec();
                // the reads of earlier folds this statement holds are written into its value; each has to be in it
                let mut inner: Vec<&Edit> = followers.iter().flat_map(|f| &f.1).filter(|r| overlapping.contains(&(r.0, r.1))).collect();
                if inner.len() != overlapping.len() || inner.iter().any(|r| r.0 < va || r.1 > vb) {
                    continue;
                }
                inner.sort();
                let (mut clean_value, mut text, mut from): (Text, Text, usize) = (vec![], vec![], va);
                for r in &inner {
                    clean_value.extend_from_slice(&part.clean[from..r.0]);
                    clean_value.extend_from_slice(&r.2);
                    text.extend(carried(source, &part.clean, &marks, from, r.0));
                    text.extend_from_slice(&r.2);
                    from = r.1;
                }
                clean_value.extend_from_slice(&part.clean[from..vb]);
                text.extend(carried(source, &part.clean, &marks, from, vb));
                let steady = site.steady || absorbable.iter().any(|r| r.2 && overlapping.contains(&(r.0, r.1)));
                let Some(reads) = inlined_reads(&part, &local, strip(&clean_value), strip(&text), (start, hit[1].unwrap()), steady) else { continue };
                if reads.iter().any(|r| taken.iter().any(|&(a, b)| r.0 < b && a < r.1)) {
                    continue;
                }
                if reads.iter().any(|r| around.iter().any(|o| r.0 < o.1 && o.0 < r.1)) {
                    continue;
                }
                taken.extend(reads.iter().map(|r| (r.0, r.1)));
                absorbable.extend(reads.iter().map(|r| (r.0, r.1, steady)));
                followers.push((start, reads));
            }
            if !around.is_empty() {
                if !alternatives {
                    taken.extend(around.iter().map(|r| (r.0, r.1)));
                }
                followers.push((start, around));
            }
            taken_by.push((start, number));
            for group in &site.drop_unused {
                let name = strip(group_text(&code_text, &hit, names, group).unwrap_or(&[])).to_vec();
                if !name.is_empty() && name.iter().all(|c| c.is_alphanumeric() || *c == '_') && !folded.contains(&name) {
                    folded.push(name);
                }
            }
            for group in &site.must_vanish {
                vanishing.push((start, strip(group_text(&code_text, &hit, names, group).unwrap_or(&[])).to_vec()));
            }
            if let Some(declare) = &declare {
                let mut text: Text = vec![];
                let mut at = 0;
                for t in finditer(&template_re, declare, 0, declare.len()) {
                    text.extend_from_slice(&declare[at..t[0].unwrap()]);
                    let gname: String = declare[t[2].unwrap()..t[3].unwrap()].iter().collect();
                    if let Some((a, b)) = names.get(&gname).and_then(|&k| Some((hit[2 * k]?, hit[2 * k + 1]?))) {
                        text.extend_from_slice(strip(&carried(source, &part.clean, &marks, a, b)));
                    }
                    at = t[1].unwrap();
                }
                text.extend_from_slice(&declare[at..]);
                declared.push((start, text));
            }
            if let Some(line) = &declare_above {
                let mut text: Text = vec![];
                let mut at = 0;
                for t in finditer(&template_re, line, 0, line.len()) {
                    text.extend_from_slice(&line[at..t[0].unwrap()]);
                    let gname: String = line[t[2].unwrap()..t[3].unwrap()].iter().collect();
                    if let Some((a, b)) = names.get(&gname).and_then(|&k| Some((hit[2 * k]?, hit[2 * k + 1]?))) {
                        text.extend_from_slice(strip(&carried(source, &part.clean, &marks, a, b)));
                    }
                    at = t[1].unwrap();
                }
                text.extend_from_slice(&line[at..]);
                above.push((start, text));
            }
            if let Some((line, to)) = stage.as_ref().zip(stage_at) {
                let mut text: Text = vec![];
                let mut at = 0;
                for t in finditer(&template_re, line, 0, line.len()) {
                    text.extend_from_slice(&line[at..t[0].unwrap()]);
                    let gname: String = line[t[2].unwrap()..t[3].unwrap()].iter().collect();
                    if let Some((a, b)) = names.get(&gname).and_then(|&k| Some((hit[2 * k]?, hit[2 * k + 1]?))) {
                        text.extend_from_slice(strip(&carried(source, &part.clean, &marks, a, b)));
                    }
                    at = t[1].unwrap();
                }
                text.extend_from_slice(&line[at..]);
                staged.push((start, to, text));
            }
            for (name, &k) in names {
                if let Some((a, b)) = hit[2 * k].zip(hit[2 * k + 1]) {
                    let value = strip(&code_text[a..b]);
                    // a group that took only whitespace (an indentation) is bound as it is, until one of that name
                    // takes text: `@SAME:lead@` never matched what an earlier site had
                    let value = if value.is_empty() { &code_text[a..b] } else { value };
                    if value.is_empty() {
                        continue;
                    }
                    let blank = |t: &[char]| t.iter().all(|c| c.is_whitespace());
                    match bound.iter_mut().find(|(n, _)| n == name) {
                        None => bound.push((name.clone(), value.to_vec())),
                        Some((_, old)) if blank(old) && !blank(value) => *old = value.to_vec(),
                        Some(_) => {}
                    }
                }
            }
            found.push((start, hit[1].unwrap(), out));
            first_captured.push((start, captured));
            taken.push((start, hit[1].unwrap()));
        }
    }
    // a table is rewritten whole or not at all: its reads and its declaration only mean the same together
    let mut retyped: Vec<Edit> = vec![];
    let mut tables: Vec<&Text> = vec![];
    for read in &row_reads {
        if tables.contains(&&read.table) {
            continue;
        }
        tables.push(&read.table);
        let reads: Vec<&RowRead> = row_reads.iter().filter(|r| r.table == read.table).collect();
        match row_declaration(&part.clean, header, top, &read.table, &reads) {
            Some((at, stride)) => {
                let mut dimension = vec!['['];
                dimension.extend(stride);
                dimension.push(']');
                retyped.push((at, at, dimension));
            }
            None => found.retain(|edit| !reads.iter().any(|r| r.start == edit.0)),
        }
    }
    found.sort();
    let every_site = (0..compiled.len()).all(|n| taken_by.iter().any(|&(start, site)| site == n && found.iter().any(|e| e.0 == start)));
    let missed = (0..compiled.len()).any(|n| rule.sites[n].required && !taken_by.iter().any(|&(start, site)| site == n && found.iter().any(|e| e.0 == start)));
    let alone = !(0..compiled.len()).any(|n| !rule.sites[n].companion && !rule.sites[n].present && taken_by.iter().any(|&(start, site)| site == n && found.iter().any(|e| e.0 == start)));
    if found.is_empty() || alone || rule.require_all && !every_site || missed {
        return Some(vec![]);
    }
    let mut proto: Vec<Edit> = vec![];
    if let Some((_, text)) = &prepend {
        first_captured.sort_by_key(|c| c.0);
        let (raw, _) = rule.prepend.as_ref().unwrap();
        // a `per_call` rule reads another address at each call: a line for each, not only the first
        let each = rule.sites.iter().any(|s| s.guards.iter().any(|g| g.per_call.is_some()));
        let first = first_captured.first().map(|c| c.1.as_slice()).unwrap_or_default();
        let rest = first_captured.iter().skip(1).map(|c| c.1.as_slice()).filter(|c| each && !c.is_empty());
        let (mut lines, mut callees): (Vec<Text>, Vec<Text>) = (vec![], vec![]);
        // the lines already decided, added or not: a later site of the same address must not add what the first left out
        let mut decided: Vec<Text> = vec![];
        for captured in std::iter::once(first).chain(rest) {
            // a callee an earlier line was for has its prototype rewritten for that address, so it declares nothing more
            let mut wanted = captured.to_vec();
            if let Some((_, value)) = wanted.iter_mut().find(|(n, _)| n == "callee") {
                if callees.contains(value) {
                    *value = cs("(?!)");
                } else {
                    callees.push(value.clone());
                }
            }
            // `{same:name}`: what the sites captured, so the line can name the table and member they rewrote
            let Some(raw) = fill_same(&fill_captures(raw, &wanted), SAME_TEXT, &bound, true) else { return Some(vec![]) };
            let Some(text) = fill_same(&fill_captures(text, captured), SAME_TEXT, &bound, false) else { return Some(vec![]) };
            let Ok(p) = Regex::new(&raw, MULTILINE) else { return Some(vec![]) };
            if decided.contains(&text) {
                continue;
            }
            decided.push(text.clone());
            let mut hay = source.to_vec();
            hay.push('\n');
            hay.extend_from_slice(header);
            if p.search(&hay, 0).is_none() {
                lines.push(text);
            }
        }
        if !lines.is_empty() {
            proto.push((top, top, lines.concat()));
        }
    }
    declared.retain(|(start, _)| found.iter().any(|e| e.0 == *start));
    let head = if declared.is_empty() { part.opening + 1 } else { body_head(&part.clean, part.opening, part.end) };
    let indent: Text = {
        let line = part.clean[head..].iter().take_while(|&&c| c == ' ' || c == '\t').count();
        if line == 0 { cs("    ") } else { part.clean[head..head + line].to_vec() }
    };
    // A site may begin among the leading declarations and run past them: an insertion inside its span moved the text the
    // span's end counts from and left that much of the old text behind. The declaration then goes before the site.
    let clear_of = |edits: &[Edit]| -> usize {
        let first = part.opening + 1;
        let mut at = head;
        while let Some(e) = edits.iter().find(|e| first <= e.0 && e.0 < at && at < e.1) {
            let line = part.clean[first..e.0].iter().rposition(|&c| c == '\n').map_or(first, |i| first + i + 1);
            // never inside a declaration that runs over several lines
            let last = part.clean[first..line].iter().rfind(|c| !c.is_whitespace());
            at = if last.is_none_or(|&c| c == ';') { line } else { first };
        }
        at
    };
    // The declarations of a set of edits, each text once, as one insertion at the head of the body.
    let heads = |edits: &[Edit]| -> Vec<Edit> {
        let at = clear_of(edits);
        let mut texts: Vec<&Text> = vec![];
        for (start, text) in &declared {
            if edits.iter().any(|e| e.0 == *start) && !texts.contains(&text) {
                texts.push(text);
            }
        }
        if texts.is_empty() {
            return vec![];
        }
        let mut lines: Text = vec![];
        for text in texts {
            lines.extend_from_slice(&indent);
            lines.extend_from_slice(text);
            lines.push('\n');
        }
        vec![(at, at, lines)]
    };
    // The lines a set of edits puts before the function, each text once and none the file or its header already has.
    let aboves = |edits: &[Edit]| -> Vec<Edit> {
        let mut lines: Text = vec![];
        let mut texts: Vec<&Text> = vec![];
        for (start, text) in &above {
            let known = |hay: &[char]| hay.windows(text.len()).any(|w| w == &text[..]);
            if edits.iter().any(|e| e.0 == *start) && !texts.contains(&text) && !known(&part.clean) && !known(&blank(header)) {
                texts.push(text);
                lines.extend_from_slice(text);
                lines.push('\n');
            }
        }
        if lines.is_empty() { vec![] } else { vec![(top, top, lines)] }
    };
    // The statements a set of edits stages, each text once at its place, with the indentation of the line it goes before;
    // none (and so no child) when a place lies inside one of the edits, whose text it would cut in two.
    let stages = |edits: &[Edit]| -> Option<Vec<Edit>> {
        let mut lines: Vec<(usize, Vec<&Text>)> = vec![];
        for (start, to, text) in &staged {
            if !edits.iter().any(|e| e.0 == *start) {
                continue;
            }
            if edits.iter().any(|e| e.0 < *to && *to < e.1) {
                return None;
            }
            match lines.iter_mut().find(|(at, _)| at == to) {
                Some((_, texts)) if texts.contains(&text) => {}
                Some((_, texts)) => texts.push(text),
                None => lines.push((*to, vec![text])),
            }
        }
        Some(lines.into_iter().map(|(at, texts)| {
            let indent: Text = part.clean[at..].iter().take_while(|&&c| c == ' ' || c == '\t').copied().collect();
            let mut out: Text = vec![];
            for text in texts {
                out.extend_from_slice(&indent);
                out.extend_from_slice(text);
                out.push('\n');
            }
            (at, at, out)
        }).collect())
    };
    // (a declaration that goes where a staged statement goes stands before it: one insertion, the declaration first)
    let after_heads = |mut lines: Vec<Edit>, heads: Vec<Edit>| -> Vec<Edit> {
        for head in heads {
            match lines.iter_mut().find(|line| line.0 == head.0) {
                Some(line) => drop(line.2.splice(0..0, head.2)),
                None => lines.push(head),
            }
        }
        lines
    };
    let family = |t: &Text| t.iter().collect::<String>();
    let mut out = vec![];
    if let Some(lines) = stages(&found).filter(|_| !rule.all_family.is_empty()) {
        let mut edits = found.clone();
        edits.extend(after_heads(lines, heads(&found)));
        edits.extend(aboves(&found));
        edits.extend(proto.iter().cloned());
        edits.extend(retyped.iter().cloned());
        // (a read inside another edit's statement went into that statement's value)
        let held = |r: &Edit| found.iter().any(|e| e.0 < e.1 && e.0 <= r.0 && r.1 <= e.1);
        edits.extend(followers.iter().filter(|f| found.iter().any(|e| e.0 == f.0)).flat_map(|f| f.1.iter().filter(|r| !held(r)).cloned()));
        edits.sort();
        let child = edit(source, &edits);
        vanishing.retain(|(start, _)| found.iter().any(|e| e.0 == *start));
        if vanishing.iter().all(|(_, local)| !still_used(&child, name, local)) {
            out.push((family(&rule.all_family), without_unused(child, name, &folded)));
        }
    }
    if let Some((fam, over, most)) = &rule.each {
        if found.len() > *over {
            for site in found.iter().take(*most) {
                let Some(lines) = stages(std::slice::from_ref(site)) else { continue };
                let mut edits = vec![site.clone()];
                edits.extend(after_heads(lines, heads(std::slice::from_ref(site))));
                edits.extend(aboves(std::slice::from_ref(site)));
                edits.extend(proto.iter().cloned());
                edits.extend(followers.iter().filter(|f| f.0 == site.0).flat_map(|f| f.1.iter().cloned()));
                edits.sort();
                out.push((family(fam), without_unused(edit(source, &edits), name, &folded)));
            }
        }
    }
    if let Some((fam, most)) = &rule.cross {
        // one edit of every site, the first site's edits outermost: half of it alone may only make things worse
        let choices: Vec<Vec<&Edit>> = (0..compiled.len())
            .map(|n| found.iter().filter(|e| taken_by.iter().any(|&(start, site)| site == n && start == e.0)).collect())
            .collect();
        let total = choices.iter().map(Vec::len).product::<usize>();
        for number in 0..total.min(*most) {
            let mut left = number;
            let mut chosen: Vec<Edit> = vec![];
            for list in choices.iter().rev() {
                chosen.push(list[left % list.len()].clone());
                left /= list.len();
            }
            let Some(lines) = stages(&chosen) else { continue };
            let mut edits = chosen.clone();
            edits.extend(after_heads(lines, heads(&chosen)));
            edits.extend(aboves(&chosen));
            edits.extend(proto.iter().cloned());
            edits.extend(followers.iter().filter(|f| chosen.iter().any(|e| e.0 == f.0)).flat_map(|f| f.1.iter().cloned()));
            edits.sort();
            out.push((family(fam), without_unused(edit(source, &edits), name, &folded)));
        }
    }
    Some(out)
}

// ---- wire format ---------------------------------------------------------------------------------------------------

fn opt_text(a: &str) -> Option<Text> {
    if a == "none" { None } else { Some(super::fmt::text(a)) }
}

fn asm_items(a: &str) -> Vec<AsmItem> {
    use super::fmt::*;
    items(a)
        .into_iter()
        .map(|it| {
            let f = items(it);
            AsmItem {
                ops: items(f[0]).into_iter().map(text).collect(),
                argc: if f[1] == "none" { None } else { Some(int(f[1]) as usize) },
                args: [opt_text(f[2]), opt_text(f[3]), opt_text(f[4]), opt_text(f[5])],
            }
        })
        .collect()
}

fn spec_from(a: &[&str]) -> RuleSpec {
    use super::fmt::*;
    RuleSpec {
        gate: items(a[0]).into_iter().map(asm_items).collect(),
        condition_without_branch: false,
        sites: items(a[1])
            .into_iter()
            .map(|site| {
                let f = items(site);
                SiteSpec {
                    pattern: text(f[0]).iter().collect(),
                    place: Place::Body,
                    guards: items(f[1])
                        .into_iter()
                        .map(|g| {
                            let p = items(g);
                            let kind: String = text(p[0]).iter().collect();
                            if kind == "asm_matches" {
                                let asm = Some(text(p[1]).iter().collect());
                                return Guard { asm, ..Guard::default() };
                            }
                            Guard {
                                equals_any: text(p[0]).iter().collect::<String>() == "group_equals_any",
                                differs: text(p[0]).iter().collect::<String>() == "group_differs",
                                group: text(p[1]).iter().collect(),
                                others: items(p[2]).into_iter().map(|o| text(o).iter().collect()).collect(),
                                ..Guard::default()
                            }
                        })
                        .collect(),
                    template: text(f[2]),
                    row_table: None,
                    required: false,
                    drop_unused: vec![],
                    declare: None,
                    companion: false,
                    present: false,
                    nearest: None,
                    spare_local: None,
                    unset_local: None,
                    must_vanish: vec![],
                    inline_reads: None,
                    steady: false,
                    substitute: vec![],
                    literals: false,
                    declare_above: None,
                    stage: None,
                    sort: None,
                }
            })
            .collect(),
        prepend: if a[2] == "none" {
            None
        } else {
            let p = items(a[2]);
            Some((text(p[0]), text(p[1])))
        },
        require_all: false,
        cross: None,
        all_family: text(a[3]),
        each: if a[4] == "none" {
            None
        } else {
            let p = items(a[4]);
            Some((text(p[0]), int(p[1]) as usize, int(p[2]) as usize))
        },
    }
}

pub fn dispatch(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    match name {
        "rules._fail_on_repeated_group" => Some(b(fail_on_repeated_group(&text(a[0])))),
        "rules._asm_has" => Some(b(asm_has(&text(a[0]), &asm_items(a[1])))),
        // apply(source, name, asm, header, gate, sites, prepend, all_family, each)
        "rules.apply" => {
            let spec = spec_from(&a[4..9]);
            let got = apply(&spec, &text(a[0]), &text(a[1]), &text(a[2]), &text(a[3]))?;
            Some(list(&got, |(f, t)| tuple(&[s(&cs(f)), s(t)])))
        }
        _ => dispatch_files(name, a),
    }
}

// ---- rule files (crate::rule_files) --------------------------------------------------------------------------------

fn string(a: &str) -> String {
    super::fmt::text(a).iter().collect()
}

/// The functions of rules.py that read rule files, in a plain form: a rule travels as its JSON text.
/// `None` where the Python raises (a JSON text it refuses, or a guard it cannot hash).
fn dispatch_files(name: &str, a: &[&str]) -> Option<String> {
    use super::fmt::*;
    use crate::json;
    use crate::rule_files as files;
    match name {
        // problems(json text) -> [sentence]
        "rules.problems" => {
            let found = files::problems_checked(&json::parse(&string(a[0])).ok()?)?;
            Some(list(&found, |p| s(&cs(p))))
        }
        // json_repr(text): `repr(json.loads(text))`, or `error: <JSONDecodeError>`; checks the reader and its sentences
        "rules.json_repr" => Some(s(&cs(&match json::parse(&string(a[0])) {
            Ok(v) => v.repr(),
            Err(e) => format!("error: {e}"),
        }))),
        // compile_summary(json text): ("ok", id, families, archs, lanes, order, needs) or ("error", sentences joined with "; ")
        "rules.compile_summary" => {
            let v = json::parse(&string(a[0])).ok()?;
            if files::problems_checked(&v)?.is_empty() {
                let r = files::compile_rule(&v, "").ok()?;
                let strs = |l: &[String]| list(l, |x| s(&cs(x)));
                Some(tuple(&[s(&cs("ok")), s(&cs(&r.id)), strs(&r.families), strs(&r.archs), strs(&r.lanes), i(r.order).replacen("i:", "", 1), strs(&r.needs)]))
            } else {
                let e = files::compile_rule(&v, "").err()?;
                Some(tuple(&[s(&cs("error")), s(&cs(&e))]))
            }
        }
        // run(json text, source, name, asm, header): the children of the rule written as JSON, as `apply` of its `compile_rule`
        "rules.run" => {
            let v = json::parse(&string(a[0])).ok()?;
            files::problems_checked(&v)?;
            let rule = files::compile_rule(&v, "").ok()?;
            let got = rule.apply(&string(a[1]), &string(a[2]), &string(a[3]), &string(a[4]));
            Some(list(&got, |(f, t)| tuple(&[s(&cs(f)), s(&cs(t))])))
        }
        // load_files(folder, [[file name, text], ...]) -> ([ids], [[path, sentence], ...]): what a folder of rule files loads
        // beside the shipped rules; the shipped files are labelled `builtin:rules/<name>`
        "rules.load_files" => {
            let folder = string(a[0]);
            let mut found: Vec<(String, String)> = items(a[1])
                .into_iter()
                .map(|f| {
                    let p = items(f);
                    (string(p[0]), files::universal_newlines(&string(p[1])))
                })
                .filter(|(n, _)| n.ends_with(".json"))
                .collect();
            found.sort();
            let mut all = files::bundled();
            all.extend(found.into_iter().map(|(n, t)| files::RuleFile { path: format!("{folder}/{n}"), text: Ok(t) }));
            let loaded = files::load_files(&all);
            Some(tuple(&[
                list(&loaded.rules, |r| s(&cs(&r.id))),
                list(&loaded.skipped, |(p, w)| list(&[p.clone(), w.clone()], |x| s(&cs(x)))),
            ]))
        }
        _ => None,
    }
}
