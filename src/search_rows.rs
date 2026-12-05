//! What the judge's difference rows say, for the search engine (`search.rs`): the Rust twin of the row readers decompdecomp's deep
//! search ranks and steers with (app/permuter_focus.py, allocation_evidence.py, repair_ranking.py, trial_evidence.py,
//! row_coverage.py, residual_followups.py and the row features of search_frontier.py).
//!
//! A row is `[marker, target instruction, candidate instruction]` as the judge prints them (a marker other than a space is a
//! difference: `r` register, `s` stack, `i` operand, `|` replaced, `<` only in the target, `>` only in the candidate, `o` moved).
//! Everything here reads rows and nothing else: no compiler, no database. It is advice for ordering, never a verdict.
//!
//! The processor-specific readers are the library's own MIPS modules (`mips_search`, `mips_stack`, `normalization_repairs`); another
//! processor has no such reader here, so its rows give the neutral answers the Python gives a processor without one.
use crate::modules::{cs, rx};
use crate::pyre::Regex;
use crate::search_rows_tables as tables;
use crate::value::Value;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

pub type Row = [String; 3];

/// `repair_ranking.GUARDED`: finite target-backed proposals go before generic ones.
pub const GUARDED: [&str; 12] = [
    "indexed_record_sequence",
    "matched_zero_argument_call",
    "zero_argument_parameter_alias",
    "matched_integer_prototype",
    "mips_debug_break",
    "live_return_address",
    "live_return_address_initializers",
    "kmc_address_operand_order",
    "kmc_float_comparison_order",
    "callee_array_extent",
    "callee_buffer_extent",
    "loop_sentinel_placement",
];
/// `repair_ranking.STRUCTURAL`.
pub const STRUCTURAL: [&str; 8] = [
    "scratch_role_reuse",
    "scalar_storage_reuse",
    "row_number_staging",
    "explicit_loop_backedge",
    "integer_array_pointer_phase",
    "inferred_record_layout",
    "scalar_normalization_scope",
    "m2c_field_record_view",
];

// ---- small text helpers ----------------------------------------------------------------------------------------------------

fn re(pattern: &str) -> Regex {
    rx(&[&cs(pattern)], 0)
}

fn re_i(pattern: &str) -> Regex {
    rx(&[&cs(pattern)], 2)
}

fn found(regex: &Regex, text: &str) -> bool {
    regex.search(&cs(text), 0).is_some()
}

/// `re.fullmatch`: the whole text.
fn fullmatch(pattern: &str, text: &str, ignore_case: bool) -> Option<Vec<Option<usize>>> {
    let regex = if ignore_case { re_i(&format!(r"(?:{pattern})\Z")) } else { re(&format!(r"(?:{pattern})\Z")) };
    regex.match_at(&cs(text), 0)
}

/// `re.match` at the start.
fn matched<'a>(regex: &Regex, text: &'a [char]) -> Option<Vec<Option<usize>>> {
    let _ = text;
    regex.match_at(text, 0)
}

fn group(text: &[char], m: &[Option<usize>], k: usize) -> Option<String> {
    Some(text[m[2 * k]?..m[2 * k + 1]?].iter().collect())
}

/// `regex.sub(replace, text)`: every non-overlapping match replaced by `replace(match groups)`.
fn sub_with(regex: &Regex, text: &str, mut replace: impl FnMut(&[char], &[Option<usize>]) -> String) -> String {
    let chars = cs(text);
    let mut out = String::new();
    let mut last = 0;
    for m in regex.find_all(&chars) {
        let (start, end) = (m[0].unwrap(), m[1].unwrap());
        out.extend(chars[last..start].iter());
        out.push_str(&replace(&chars, &m));
        last = end;
    }
    out.extend(chars[last..].iter());
    out
}

fn is_blank(text: &str) -> bool {
    text.is_empty()
}

fn words(text: &str) -> Vec<&str> {
    text.split_whitespace().collect()
}

fn opcode(text: &str) -> &str {
    text.split_whitespace().next().unwrap_or("")
}

/// A `Counter`: how often each text occurs.
fn counter<'a>(items: impl Iterator<Item = &'a str>) -> BTreeMap<&'a str, i64> {
    let mut counts = BTreeMap::new();
    for item in items {
        *counts.entry(item).or_insert(0) += 1;
    }
    counts
}

pub fn rows_from_value(value: &Value) -> Option<Vec<Row>> {
    let list = value.items()?;
    let mut rows = Vec::with_capacity(list.len());
    for row in list {
        let cells = row.items()?;
        if cells.len() != 3 {
            return None;
        }
        rows.push([cells[0].as_str()?.to_string(), cells[1].as_str()?.to_string(), cells[2].as_str()?.to_string()]);
    }
    Some(rows)
}

pub fn rows_to_value(rows: &[Row]) -> Value {
    Value::List(rows.iter().map(|row| Value::List(row.iter().map(|cell| Value::str(cell.as_str())).collect())).collect())
}

fn wire(rows: &[Row]) -> String {
    rows_to_value(rows).to_wire()
}

// ---- permuter_focus ----------------------------------------------------------------------------------------------------------

const SIGNED_LOW: [&str; 14] = ["lb", "lbu", "lh", "lhu", "lw", "lwu", "ld", "sb", "sh", "sw", "sd", "lwc1", "swc1", "ldc1"];

fn signed_low(op: &str) -> bool {
    SIGNED_LOW.contains(&op) || op == "sdc1" || op == "addiu"
}

/// `int(text, 16 if '0x' in text else 10)` for the literals `NUMBER` matches (a leading `-` allowed).
fn number_text(literal: &str) -> String {
    let (negative, digits) = match literal.strip_prefix('-') {
        Some(rest) => (true, rest),
        None => (false, literal),
    };
    let value: i128 = if let Some(hex) = digits.strip_prefix("0x").or_else(|| digits.strip_prefix("0X")) {
        i128::from_str_radix(hex, 16).unwrap_or(0)
    } else {
        digits.parse().unwrap_or(0)
    };
    (if negative { -value } else { value }).to_string()
}

/// `permuter_focus.normalized`'s `operands`: the operands of an instruction with its `%hi`/`%lo` names resolved to numbers (an
/// automatic `func_`/`D_` name is its own address), or None when something stays unknown.
fn operands(text: &str) -> Option<String> {
    let opcode = text.split(' ').next().unwrap_or("");
    if !signed_low(opcode) && opcode != "ori" && opcode != "lui" {
        return None;
    }
    let relocation = re(r"%(hi|lo)\(([A-Za-z_]\w*)\)");
    let auto = crate::modules::symbols::auto_name_rx();
    let mut unknown = false;
    let replaced = sub_with(&relocation, text, |chars, m| {
        let kind = group(chars, m, 1).unwrap_or_default();
        let symbol = group(chars, m, 2).unwrap_or_default();
        let whole: String = chars[m[0].unwrap()..m[1].unwrap()].iter().collect();
        let address = crate::modules::symbols::auto_address(&auto, &symbol);
        match address {
            Some(address) if (kind == "hi") == (opcode == "lui") => {
                let mut value = if kind == "hi" { ((address + 0x8000) >> 16) & 0xffff } else { address & 0xffff };
                if kind == "lo" && signed_low(opcode) && value >= 0x8000 {
                    value -= 0x10000;
                }
                value.to_string()
            }
            _ => {
                unknown = true;
                whole
            }
        }
    });
    if unknown || replaced.contains('%') {
        return None;
    }
    let number = re(r"(?<![\w$])-?0x[0-9a-fA-F]+|(?<![\w$])-?\b[0-9]+\b");
    Some(sub_with(&number, &replaced, |chars, m| number_text(&chars[m[0].unwrap()..m[1].unwrap()].iter().collect::<String>())))
}

/// `permuter_focus.normalized`: operand-rendering differences the linker proves away are not differences (search advice only).
pub fn normalized(rows: &[Row]) -> Vec<Row> {
    rows.iter()
        .map(|row| {
            let [marker, left, right] = row;
            if marker == "i" && (left.contains('%') || right.contains('%')) {
                let (a, b) = (operands(left), operands(right));
                if a.is_some() && a == b {
                    return [" ".to_string(), left.clone(), right.clone()];
                }
            }
            row.clone()
        })
        .collect()
}

pub fn scheduling_only(rows: &[Row]) -> bool {
    let rows = normalized(rows);
    if rows.is_empty() {
        return false;
    }
    let changed: Vec<&Row> = rows.iter().filter(|r| r[0] != " ").collect();
    !changed.is_empty()
        && changed.iter().all(|r| r[0] == "o")
        && counter(rows.iter().filter(|r| !r[1].is_empty()).map(|r| r[1].as_str())) == counter(rows.iter().filter(|r| !r[2].is_empty()).map(|r| r[2].as_str()))
}

fn char_rows(rows: &[Row]) -> Vec<Vec<Vec<char>>> {
    rows.iter().map(|r| r.iter().map(|c| cs(c)).collect()).collect()
}

/// The processor's search hints (`repair_search_hints`): only MIPS has a reader.
pub struct Hints {
    pub register_chains: Vec<Vec<String>>,
    pub branch_target: bool,
    pub delay_slot: bool,
    pub return_copy_rotation: Vec<String>,
}

pub fn hints(rows: &[Row], arch: Option<&str>) -> Hints {
    if arch.unwrap_or("mips") != "mips" {
        return Hints { register_chains: vec![], branch_target: false, delay_slot: false, return_copy_rotation: vec![] };
    }
    let found = crate::modules::mips_search::read(&char_rows(rows));
    Hints { register_chains: found.register_chains, branch_target: found.branch_target, delay_slot: found.delay_slot, return_copy_rotation: found.return_copy_rotation }
}

/// `permuter_focus.classify`: the kind of difference, as one word.
pub fn classify(rows: &[Row], arch: Option<&str>) -> &'static str {
    if scheduling_only(rows) {
        return "scheduling";
    }
    let normal = normalized(rows);
    let changed: Vec<&Row> = normal.iter().filter(|r| r[0] != " ").collect();
    let markers: BTreeSet<&str> = changed.iter().map(|r| r[0].as_str()).collect();
    let text = changed.iter().flat_map(|r| r[1..].iter().map(|c| c.as_str())).collect::<Vec<_>>().join(" ");
    if !markers.is_empty() && markers.iter().all(|m| *m == "r") {
        return "register";
    }
    if found(&re(r"\b(?:jalr?|callq?|bl|bctrl)\b"), &text) {
        return "call";
    }
    if markers.contains("s") {
        return "stack";
    }
    let hint = hints(&normal, arch);
    if hint.branch_target || hint.delay_slot {
        return "control";
    }
    if markers.contains("i") || found(&re(r"\b(?:lui|li|ldc1|lwc1|movabs)\b"), &text) {
        return "constant";
    }
    if markers.iter().any(|m| matches!(*m, "<" | ">" | "|" | "o")) {
        "control"
    } else {
        ""
    }
}

/// `permuter_focus.stack_distance`.
pub fn stack_distance(rows: &[Row]) -> i64 {
    let offset = re(r"-?0x[0-9a-f]+");
    let mut distance = 0;
    for [marker, left, right] in rows {
        if marker != "s" || !left.contains("$sp") || !right.contains("$sp") {
            continue;
        }
        let find = |text: &str| -> Vec<String> {
            let chars = cs(text);
            offset.find_all(&chars).iter().map(|m| chars[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect()
        };
        let (a, b) = (find(left), find(right));
        if a.len() == 1 && b.len() == 1 {
            let parse = |t: &str| -> i64 {
                let (neg, d) = t.strip_prefix('-').map_or((false, t), |r| (true, r));
                let v = i64::from_str_radix(d.trim_start_matches("0x"), 16).unwrap_or(0);
                if neg {
                    -v
                } else {
                    v
                }
            };
            distance += (parse(&a[0]) - parse(&b[0])).abs();
        }
    }
    distance
}

// ---- stack layout and allocation clues ------------------------------------------------------------------------------------

/// What the processor's stack-layout reading (`arch.stack_layout`) says of the rows; empty for a processor without one.
#[derive(Clone, Debug, Default)]
struct Frame {
    frame_only_gap: Option<i64>,
    target_frame: Option<i64>,
    candidate_frame: Option<i64>,
    frame_delta: Option<i64>,
    /// (target offset, candidate offset, delta) of each stack operand that is not a saved register
    local_operands: Vec<(i64, i64, i64)>,
}

fn stack_layout(rows: &[Row], arch: Option<&str>) -> Frame {
    if arch != Some("mips") {
        return Frame::default();
    }
    let cells: Vec<[Vec<char>; 3]> = rows.iter().map(|r| [cs(&r[0]), cs(&r[1]), cs(&r[2])]).collect();
    let Some(Some(repair)) = crate::modules::mips_stack::repair_layout(&cells, true) else { return Frame::default() };
    let layout = repair.layout;
    Frame {
        frame_only_gap: repair.frame_only_gap.map(|v| v as i64),
        target_frame: layout.target_frame.map(|v| v as i64),
        candidate_frame: layout.candidate_frame.map(|v| v as i64),
        frame_delta: layout.frame_delta.map(|v| v as i64),
        local_operands: layout.local_operands.iter().map(|r| (r.target as i64, r.candidate as i64, r.delta as i64)).collect(),
    }
}

#[derive(Clone, Debug, Default)]
pub struct Diagnosis {
    pub frame_only_gap: Option<i64>,
    pub return_copy_rotation: Vec<String>,
    pub target_instructions: usize,
    pub candidate_instructions: usize,
    pub possible_tail_merging: bool,
    pub copy_near_miss: bool,
    pub register_only: bool,
    pub register_map: Vec<(String, String)>,
    pub register_cycles: Vec<Vec<String>>,
    pub register_chains: Vec<Vec<String>>,
    pub branch_target: bool,
    pub delay_slot: bool,
    pub scheduling: bool,
    pub allocation_schedule: bool,
    pub target_frame: Option<i64>,
    pub candidate_frame: Option<i64>,
    pub frame_delta: Option<i64>,
    pub spill_offsets: Vec<(i64, i64)>,
    pub differences: usize,
}

fn register_regex(arch: Option<&str>) -> Regex {
    match arch.unwrap_or("mips") {
        "mips" => re(r"\$[A-Za-z0-9]+\b"),
        // the other processors' register names are not read here: nothing matches, as the Python's `_NO_REGISTERS`
        _ => re(r"(?!)"),
    }
}

fn normalise_registers(regex: &Regex, text: &str) -> String {
    sub_with(regex, text, |_, _| "$reg".to_string())
}

fn find_registers(regex: &Regex, text: &str) -> Vec<String> {
    let chars = cs(text);
    regex.find_all(&chars).iter().map(|m| chars[m[0].unwrap()..m[1].unwrap()].iter().collect()).collect()
}

/// `allocation_evidence.cycles`: only closed, bijective substitutions.
pub fn cycles(mapping: &[(String, String)]) -> Vec<Vec<String>> {
    let edges: BTreeMap<&str, &str> = mapping.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
    if edges.len() != mapping.len() || edges.values().collect::<HashSet<_>>().len() != edges.len() {
        return vec![];
    }
    let mut result: Vec<Vec<String>> = vec![];
    let mut visited: HashSet<&str> = HashSet::new();
    for start in edges.keys() {
        let mut path: Vec<&str> = vec![];
        let mut node = *start;
        while edges.contains_key(node) && !visited.contains(node) && !path.contains(&node) {
            path.push(node);
            node = edges[node];
        }
        visited.extend(path.iter().copied());
        if node == *start && path.len() > 1 {
            result.push(path.iter().map(|s| s.to_string()).collect());
        }
    }
    result.truncate(8);
    result
}

/// `allocation_evidence.diagnose`.
pub fn diagnose(rows: &[Row], arch: Option<&str>) -> Diagnosis {
    let rows = normalized(rows);
    let hint = hints(&rows, arch);
    let valid = true; // rows here are always three strings
    let changed: Vec<&Row> = rows.iter().filter(|r| r[0] != " ").collect();
    let register = register_regex(arch);
    let mut mapping: BTreeMap<String, String> = BTreeMap::new();
    let mut reverse: BTreeMap<String, String> = BTreeMap::new();
    let mut coherent = !changed.is_empty() && valid;
    for [marker, left, right] in changed.iter().copied() {
        let (a, b) = (find_registers(&register, left), find_registers(&register, right));
        if marker != "r" || normalise_registers(&register, left) != normalise_registers(&register, right) || a.is_empty() || a.len() != b.len() {
            coherent = false;
            continue;
        }
        for (target, candidate) in a.iter().zip(b.iter()) {
            if mapping.get(target).is_some_and(|c| c != candidate) || reverse.get(candidate).is_some_and(|t| t != target) {
                coherent = false;
            }
            mapping.insert(target.clone(), candidate.clone());
            reverse.insert(candidate.clone(), target.clone());
        }
    }
    let swaps: Vec<(String, String)> = if coherent { mapping.iter().filter(|(a, b)| a != b).map(|(a, b)| (a.clone(), b.clone())).collect() } else { vec![] };
    let left = counter(changed.iter().filter(|r| !r[1].is_empty()).map(|r| r[1].as_str()));
    let right = counter(changed.iter().filter(|r| !r[2].is_empty()).map(|r| r[2].as_str()));
    let scheduling = !changed.is_empty() && left == right;
    let normal_side = |side: usize| -> BTreeMap<String, i64> {
        let mut counts = BTreeMap::new();
        for r in changed.iter().filter(|r| !r[side].is_empty()) {
            *counts.entry(normalise_registers(&register, &r[side])).or_insert(0) += 1;
        }
        counts
    };
    let allocation_schedule = changed.iter().any(|r| r[0] == "o") && !scheduling && normal_side(1) == normal_side(2);
    let frame = stack_layout(&rows, arch);
    let spill_offsets: Vec<(i64, i64)> = {
        let slots: BTreeSet<(i64, i64)> = frame.local_operands.iter().filter(|o| o.2 != 0).map(|o| (o.0, o.1)).collect();
        slots.into_iter().collect()
    };
    let call_rx = re(r"(?:jal|callq?|bl)\s+(\S+)");
    let calls = |side: usize| -> BTreeMap<String, i64> {
        let mut counts = BTreeMap::new();
        for r in &rows {
            let chars = cs(&r[side]);
            if let Some(m) = matched(&call_rx, &chars) {
                if let Some(name) = group(&chars, &m, 1) {
                    *counts.entry(name).or_insert(0) += 1;
                }
            }
        }
        counts
    };
    let (target_calls, candidate_calls) = (calls(1), calls(2));
    let target_count = rows.iter().filter(|r| !r[1].is_empty()).count();
    let candidate_count = rows.iter().filter(|r| !r[2].is_empty()).count();
    let merging = target_count > 0
        && 0.8 * (target_count as f64) <= candidate_count as f64
        && candidate_count < target_count
        && target_calls.iter().any(|(c, n)| *n >= 3 && candidate_calls.get(c).copied().unwrap_or(0) < *n);
    let move_rx = r"move\s+\$\w+,\s*\$\w+";
    let copy_near = !changed.is_empty()
        && changed.iter().filter(|r| r[0] == ">").count() == 1
        && changed.iter().all(|[m, a, b]| {
            (m == "r" && normalise_registers(&register, a) == normalise_registers(&register, b)) || (m == ">" && is_blank(a) && fullmatch(move_rx, b, false).is_some())
        });
    let register_only = valid
        && !changed.is_empty()
        && changed.iter().all(|[marker, left, right]| marker == "r" && normalise_registers(&register, left) == normalise_registers(&register, right));
    Diagnosis {
        frame_only_gap: frame.frame_only_gap,
        return_copy_rotation: hint.return_copy_rotation,
        target_instructions: target_count,
        candidate_instructions: candidate_count,
        possible_tail_merging: merging,
        copy_near_miss: copy_near,
        register_only,
        register_cycles: cycles(&swaps),
        register_map: swaps,
        register_chains: hint.register_chains,
        branch_target: hint.branch_target,
        delay_slot: hint.delay_slot,
        scheduling,
        allocation_schedule,
        target_frame: frame.target_frame,
        candidate_frame: frame.candidate_frame,
        frame_delta: frame.frame_delta,
        spill_offsets,
        differences: changed.len(),
    }
}

/// `frame_plateau.gap`: the bytes a frame is too small by, when that is the whole difference.
pub fn frame_plateau_gap(rows: &[Row], arch: Option<&str>) -> Option<i64> {
    stack_layout(&normalized(rows), arch).frame_only_gap
}

/// `matching_investigations.paired_loads`: only two rows change and they are the same two loads swapped.
pub fn paired_loads(rows: &[Row]) -> bool {
    let changed: Vec<&Row> = rows.iter().filter(|r| r[0] != " ").collect();
    if changed.len() != 2 {
        return false;
    }
    let (a, b) = (changed[0], changed[1]);
    let load = re(r"(?:lw|ld|lh|lhu|lb|lbu|lwc1|ldc1)\s");
    a[1] == b[2] && a[2] == b[1] && a[1] != a[2] && [&a[1], &a[2]].iter().all(|x| load.match_at(&cs(x), 0).is_some())
}

/// `snapshot_branch_repairs.missing_masks`: target-only `andi ..., 0xffff` rows.
pub fn missing_masks(rows: &[Row]) -> usize {
    let mask = r"andi\s+[^,]+,\s*[^,]+,\s*(?:0xffff|65535)";
    normalized(rows).iter().filter(|r| r[0] == "<" && fullmatch(mask, r[1].trim(), true).is_some()).count()
}

/// `normalization_repairs.frame_gap` (a MIPS partial-frame gap; an unreadable row set is no gap).
pub fn frame_gap(rows: &[Row]) -> Option<i64> {
    let cells: Vec<[Vec<char>; 3]> = rows.iter().map(|r| [cs(&r[0]), cs(&r[1]), cs(&r[2])]).collect();
    crate::modules::normalization_repairs::frame_gap(&cells).ok().flatten().map(|v| v as i64)
}

// ---- repair_ranking ----------------------------------------------------------------------------------------------------------

fn four_word_transfer(instructions: &[&str]) -> bool {
    let pattern = r"\w+\s+(\$\w+),\s*(-?(?:0x[0-9a-fA-F]+|[0-9]+))\((\$\w+)\)";
    let mut decoded: Vec<(String, i64, String)> = vec![];
    for op in instructions {
        let text = op.trim();
        let Some(m) = fullmatch(pattern, text, false) else { return false };
        let chars = cs(text);
        let offset_text = group(&chars, &m, 2).unwrap_or_default();
        let offset = if offset_text.contains("0x") { i64::from_str_radix(offset_text.trim_start_matches('-').trim_start_matches("0x"), 16).unwrap_or(0) * if offset_text.starts_with('-') { -1 } else { 1 } } else { offset_text.parse().unwrap_or(0) };
        decoded.push((group(&chars, &m, 1).unwrap_or_default(), offset, group(&chars, &m, 3).unwrap_or_default()));
    }
    if decoded.len() < 8 {
        // the Python slices `[:4]` and `[4:]`; a shorter list is not two blocks of four
        return false;
    }
    for block in [&decoded[..4], &decoded[4..]] {
        let first = block[0].1;
        let bases: HashSet<&str> = block.iter().map(|e| e.2.as_str()).collect();
        if bases.len() != 1 || !block.iter().enumerate().all(|(i, e)| e.1 == first + 4 * i as i64) || block.len() != 4 {
            return false;
        }
    }
    let values: Vec<&str> = decoded[..4].iter().map(|e| e.0.as_str()).collect();
    values.iter().collect::<HashSet<_>>().len() == 4 && values == decoded[4..].iter().map(|e| e.0.as_str()).collect::<Vec<_>>()
}

pub const TOPIC_GROUPED: &str = "Grouped copies";
pub const TOPIC_WIDTH: &str = "Load width and indexing";
pub const TOPIC_CALLS: &str = "Call signatures";
pub const TOPIC_UNSIGNED: &str = "Unsigned conversions";

pub fn topic_repairs(topic: &str) -> &'static [&'static str] {
    match topic {
        TOPIC_GROUPED => &["global_record_copy", "word_block_copy", "float_record_copy"],
        TOPIC_WIDTH => &["field_width", "symbol_access_width", "pointer_byte_step", "pointer_walk_index"],
        TOPIC_CALLS => &["float_argument_bits", "float_prototype", "matched_integer_prototype", "passthrough_argument"],
        TOPIC_UNSIGNED => &["float_unsigned_conversion"],
        _ => &[],
    }
}

/// `repair_ranking.matching_topics`: narrow MIPS patterns that select an existing repair or a brief tip.
pub fn matching_topics(rows: &[Row]) -> Vec<&'static str> {
    let target_rows: Vec<(&str, &str)> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| (r[1].as_str(), r[0].as_str())).collect();
    let target: Vec<(&str, &str)> = target_rows.iter().map(|(left, marker)| (opcode(left), *marker)).collect();
    let changed: Vec<(&str, &str)> = rows.iter().filter(|r| r[0] != " ").map(|r| (opcode(&r[1]), opcode(&r[2]))).collect();
    let mut topics: Vec<&'static str> = vec![];
    for (load, store) in [("lw", "sw"), ("lwc1", "swc1")] {
        let mut hit = false;
        if target.len() >= 6 {
            for i in 0..target.len() - 5 {
                let window = &target[i..i + 6];
                let shaped = window[..3].iter().all(|(op, _)| *op == load) && window[3..].iter().all(|(op, _)| *op == store);
                if shaped && window.iter().any(|(_, m)| *m != " ") && (i == 0 || target[i - 1].0 != load) && (i + 6 == target.len() || target[i + 6].0 != store) {
                    topics.push(TOPIC_GROUPED);
                    hit = true;
                    break;
                }
            }
        }
        if hit {
            break;
        }
    }
    if topics.is_empty() && target.len() >= 8 {
        for i in 0..target.len() - 7 {
            let window = &target[i..i + 8];
            let ops: Vec<&str> = window.iter().map(|(op, _)| *op).collect();
            let word = ops == ["lw", "lw", "lw", "lw", "sw", "sw", "sw", "sw"];
            let float = ops == ["lwc1", "lwc1", "lwc1", "lwc1", "swc1", "swc1", "swc1", "swc1"];
            if (word || float) && window.iter().any(|(_, m)| *m != " ") {
                let texts: Vec<&str> = target_rows[i..i + 8].iter().map(|(t, _)| *t).collect();
                if four_word_transfer(&texts) {
                    topics.push(TOPIC_GROUPED);
                    break;
                }
            }
        }
    }
    let widths = ["lb", "lbu", "lh", "lhu", "lw", "lwc1", "ldc1"];
    if changed.iter().any(|(a, b)| widths.contains(a) && widths.contains(b) && a != b) {
        topics.push(TOPIC_WIDTH);
    }
    if changed.iter().any(|(a, b)| matches!(*a, "jal" | "jalr") || matches!(*b, "jal" | "jalr" | "cvt.d.s" | "cvt.s.d")) {
        topics.push(TOPIC_CALLS);
    }
    if target.iter().any(|(op, marker)| matches!(*op, "trunc.w.s" | "trunc.w.d") && *marker != " ") {
        topics.push(TOPIC_UNSIGNED);
    }
    topics
}

/// `repair_ranking.evidence_priority`: high-yield repairs early when the current mismatch supports them (family -> position).
pub fn evidence_priority(rows: &[Row]) -> HashMap<&'static str, usize> {
    let topics = matching_topics(rows);
    let mut preferred: Vec<&'static str> = vec![];
    if topics.contains(&TOPIC_WIDTH) {
        preferred.push("symbol_access_width");
    }
    if topics.contains(&TOPIC_CALLS) {
        preferred.push("float_argument_bits");
    }
    if scheduling_only(rows) {
        preferred.push("statement_interleave");
    }
    preferred.push("m2c_refinement");
    preferred.into_iter().enumerate().map(|(i, f)| (f, i)).collect()
}

/// `repair_ranking.weak_limits`: exploratory trials kept for a few families, more when the diff supports them.
pub fn weak_limits(rows: &[Row], arch: Option<&str>) -> HashMap<&'static str, usize> {
    let changed: Vec<(&String, &String)> = rows.iter().filter(|r| r[0] != " ").map(|r| (&r[1], &r[2])).collect();
    let focus = classify(rows, arch);
    let storage = focus == "stack" || focus == "register";
    let globals_differ = changed.iter().any(|(a, b)| [a, b].iter().any(|c| c.contains("%hi(") || c.contains("%lo(")));
    HashMap::from([
        ("global_scalar_type", if globals_differ { 8 } else { 2 }),
        ("local_storage", if storage { 8 } else { 2 }),
        ("local_declaration_order", if storage || focus == "scheduling" { 8 } else { 2 }),
    ])
}

const BROAD_LINES: [&str; 4] = ["debug_statement_boundary", "source_lines", "cpu-statement-lines", "cpu-statement-lines-body"];

/// `trial_evidence.order`: one broad line family in each window of eight, when the output has no scheduling evidence.
pub fn trial_evidence_order(families: Vec<String>, rows: &[Row], diagnosis: &Diagnosis) -> Vec<String> {
    if rows.is_empty() || diagnosis.scheduling || diagnosis.allocation_schedule || diagnosis.branch_target || diagnosis.delay_slot {
        return families;
    }
    let (mut lines, mut ordinary): (Vec<String>, Vec<String>) = (vec![], vec![]);
    for family in &families {
        if BROAD_LINES.contains(&family.as_str()) {
            lines.push(family.clone());
        } else {
            ordinary.push(family.clone());
        }
    }
    if lines.is_empty() {
        return families;
    }
    let mut result = vec![];
    let mut lines: std::collections::VecDeque<String> = lines.into();
    while !ordinary.is_empty() || !lines.is_empty() {
        let take = ordinary.len().min(7);
        result.extend(ordinary.drain(..take));
        if let Some(line) = lines.pop_front() {
            result.push(line);
        }
        if ordinary.is_empty() {
            result.extend(lines.drain(..));
            break;
        }
    }
    result
}

fn join(parts: &[&[&'static str]]) -> Vec<&'static str> {
    parts.iter().flat_map(|p| p.iter().copied()).collect()
}

/// `repair_ranking.order`: the families sorted by how well the current difference supports them (the position of a family in the
/// preferred list; the ones that list does not name keep their order, last). `arch` is what the Python's caller passes (None).
pub fn order(families: &[String], rows: &[Row], arch: Option<&str>) -> Vec<String> {
    let rows = normalized(rows);
    let focus = classify(&rows, arch);
    let diagnosis = diagnose(&rows, arch);
    let markers: BTreeSet<&str> = rows.iter().filter(|r| r[0] != " ").map(|r| r[0].as_str()).collect();
    let only = |allowed: &[&str]| !markers.is_empty() && markers.iter().all(|m| allowed.contains(m));
    let register_priority = tables::L159_24;
    let with_priority = |first: &[&'static str]| join(&[first, register_priority]);
    let mut preferred: Vec<&'static str> = if diagnosis.frame_only_gap.is_some_and(|g| g != 0) || frame_plateau_gap(&rows, Some("mips")).is_some_and(|g| g != 0) {
        tables::L174_20.to_vec()
    } else if !diagnosis.return_copy_rotation.is_empty() {
        tables::L176_20.to_vec()
    } else if !diagnosis.register_cycles.is_empty() {
        with_priority(tables::L178_20)
    } else if !diagnosis.register_chains.is_empty() && diagnosis.register_only {
        with_priority(tables::L181_20)
    } else if focus == "control" && (diagnosis.branch_target || (diagnosis.delay_slot && !diagnosis.scheduling)) {
        tables::L185_20.to_vec()
    } else if paired_loads(&rows) {
        tables::L188_20.to_vec()
    } else if only(&["s"]) {
        tables::L190_20.to_vec()
    } else if frame_gap(&rows).is_some_and(|g| g != 0) {
        tables::L193_20.to_vec()
    } else if diagnosis.register_only || diagnosis.copy_near_miss {
        with_priority(tables::L196_20)
    } else if diagnosis.scheduling {
        tables::L199_20.to_vec()
    } else if diagnosis.allocation_schedule {
        tables::L201_20.to_vec()
    } else if focus == "call" {
        tables::L204_20.to_vec()
    } else if only(&["r", "s"]) {
        if markers.contains("s") {
            tables::L206_20.to_vec()
        } else {
            register_priority.to_vec()
        }
    } else if markers.contains("r") && markers.iter().all(|m| *m == "r" || *m == "i") {
        tables::L211_20.to_vec()
    } else if markers.iter().any(|m| matches!(*m, "<" | ">" | "|" | "o")) {
        tables::L214_20.to_vec()
    } else if markers.contains("i") {
        tables::L217_20.to_vec()
    } else {
        vec![]
    };
    let control = if focus == "control" { tables::L220_15 } else { &[] };
    let delayed = if focus == "register" || focus == "call" || diagnosis.scheduling { tables::L220_72 } else { &[] };
    preferred = join(&[control, delayed, tables::L220_187, &preferred]);
    if diagnosis.register_only {
        preferred = join(&[tables::L222_20, &preferred]);
    } else if diagnosis.scheduling || diagnosis.delay_slot {
        preferred = join(&[tables::L224_20, &preferred]);
    }
    preferred = join(&[tables::L225_14, &preferred]);
    if diagnosis.register_only || diagnosis.scheduling || diagnosis.allocation_schedule {
        preferred = join(&[tables::L227_18, &preferred]);
    }
    preferred = join(&[&GUARDED, tables::L231_22, &STRUCTURAL, tables::L231_53, &preferred]);
    if diagnosis.register_only {
        preferred = join(&[&GUARDED, tables::L233_26, &preferred]);
    } else if diagnosis.scheduling {
        preferred = join(&[&GUARDED, tables::L235_26, &preferred]);
    }
    if focus == "scheduling" {
        preferred = join(&[&GUARDED, tables::L237_30, &preferred]);
    }
    if missing_masks(&rows) > 0 {
        preferred = join(&[&GUARDED, tables::L242_26, &preferred]);
    }
    let focused: Vec<&'static str> = matching_topics(&rows).into_iter().flat_map(topic_repairs).copied().collect();
    preferred = join(&[&focused, &preferred]);
    let mut ranked: Vec<String> = families.to_vec();
    ranked.sort_by_key(|f| preferred.iter().position(|p| p == f).unwrap_or(preferred.len())); // stable, as `sorted`
    trial_evidence_order(ranked, &rows, &diagnosis)
}

// ---- row_coverage -----------------------------------------------------------------------------------------------------------

/// A row key of `row_coverage.bad`: `('t', k)` is the k-th target instruction, `('g', k, j)` the j-th extra candidate one after it.
pub type RowKey = (char, i64, i64);

/// `row_coverage.bad`: the keys of the rows that differ.
pub fn bad(rows: &[Row]) -> BTreeSet<RowKey> {
    let mut out = BTreeSet::new();
    let (mut ordinal, mut extra) = (-1i64, 0i64);
    for [marker, target, _] in rows {
        if !target.is_empty() {
            ordinal += 1;
            extra = 0;
            if marker != " " {
                out.insert(('t', ordinal, 0));
            }
        } else {
            if marker != " " {
                out.insert(('g', ordinal, extra));
            }
            extra += 1;
        }
    }
    out
}

/// `row_coverage.coverage`: `(fixed, broken)` of a child against the parent's differing keys.
pub fn coverage(parent_bad: &BTreeSet<RowKey>, child_rows: &[Row]) -> (BTreeSet<RowKey>, BTreeSet<RowKey>) {
    let child_bad = bad(child_rows);
    let targets = |keys: &BTreeSet<RowKey>| -> BTreeSet<RowKey> { keys.iter().filter(|k| k.0 == 't').copied().collect() };
    let gaps = |keys: &BTreeSet<RowKey>| -> BTreeMap<i64, i64> {
        let mut out = BTreeMap::new();
        for (_, k, j) in keys.iter().filter(|k| k.0 == 'g') {
            let entry = out.entry(*k).or_insert(0);
            *entry = (*entry).max(*j + 1);
        }
        out
    };
    let (parent_t, child_t) = (targets(parent_bad), targets(&child_bad));
    let (before, after) = (gaps(parent_bad), gaps(&child_bad));
    let mut fixed: BTreeSet<RowKey> = parent_t.difference(&child_t).copied().collect();
    let mut broken: BTreeSet<RowKey> = child_t.difference(&parent_t).copied().collect();
    for (gap, count) in &before {
        for j in after.get(gap).copied().unwrap_or(0)..*count {
            fixed.insert(('g', *gap, j));
        }
    }
    for (gap, count) in &after {
        for j in before.get(gap).copied().unwrap_or(0)..*count {
            broken.insert(('g', *gap, j));
        }
    }
    (fixed, broken)
}

pub type Cover = (BTreeSet<RowKey>, BTreeSet<RowKey>);

/// `row_coverage.predicted_bad`: the rows expected to still differ if the children applied together.
pub fn predicted_bad(parent_bad: &BTreeSet<RowKey>, covers: &[&Cover]) -> f64 {
    let fixed: BTreeSet<RowKey> = covers.iter().flat_map(|c| c.0.iter().copied()).collect();
    let mut counts: BTreeMap<RowKey, i64> = BTreeMap::new();
    for (_, broken) in covers.iter().map(|c| (&c.0, &c.1)) {
        for row in broken.difference(&fixed) {
            *counts.entry(*row).or_insert(0) += 1;
        }
    }
    parent_bad.difference(&fixed).count() as f64 + counts.values().map(|n| if *n >= 2 { 1.0 } else { 0.5 }).sum::<f64>()
}

/// `row_coverage.worth_keeping`.
pub fn worth_keeping(cover: &Cover) -> bool {
    !cover.0.is_empty()
}

/// `row_coverage.rank_children`: the `limit` children that fix rows, best first (`items`: score, family, child, cover).
pub fn rank_children(items: &[(i64, String, String, Cover)], limit: usize, per_family: usize) -> Vec<(i64, String, String, Cover)> {
    let mut ordered: Vec<&(i64, String, String, Cover)> = items.iter().filter(|i| worth_keeping(&i.3)).collect();
    ordered.sort_by_key(|i| (-(i.3 .0.len() as i64 - i.3 .1.len() as i64), i.3 .1.len() as i64, i.0));
    let mut taken: HashMap<&str, usize> = HashMap::new();
    let mut out = vec![];
    for item in ordered {
        let count = taken.entry(item.1.as_str()).or_insert(0);
        if *count < per_family {
            *count += 1;
            out.push(item.clone());
        }
    }
    out.truncate(limit);
    out
}

/// `row_coverage.contributes`: every member fixes a row no other member fixes.
pub fn contributes(group: &[&Cover]) -> bool {
    for (i, (fixed, _)) in group.iter().enumerate() {
        let others: BTreeSet<RowKey> = if group.len() > 1 { group.iter().enumerate().filter(|(j, _)| *j != i).flat_map(|(_, c)| c.0.iter().copied()).collect() } else { BTreeSet::new() };
        if fixed.difference(&others).next().is_none() {
            return false;
        }
    }
    true
}

fn combinations(count: usize, size: usize) -> Vec<Vec<usize>> {
    let mut out = vec![];
    let mut current: Vec<usize> = vec![];
    fn walk(start: usize, count: usize, size: usize, current: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
        if current.len() == size {
            out.push(current.clone());
            return;
        }
        for i in start..count {
            current.push(i);
            walk(i + 1, count, size, current, out);
            current.pop();
        }
    }
    walk(0, count, size, &mut current, &mut out);
    out
}

/// `row_coverage.groups`: `(predicted_bad, indexes)` of the combinations (of the given sizes) in which every member fixes a row of
/// its own, fewest predicted rows first (a triple before an equal pair), at most `limit`.
pub fn groups(parent_bad: &BTreeSet<RowKey>, items: &[Cover], sizes: &[usize], limit: usize) -> Vec<(f64, Vec<usize>)> {
    let mut scored: Vec<(f64, i64, Vec<usize>)> = vec![];
    for &size in sizes {
        for group in combinations(items.len(), size) {
            let covers: Vec<&Cover> = group.iter().map(|&i| &items[i]).collect();
            if contributes(&covers) {
                scored.push((predicted_bad(parent_bad, &covers), -(size as i64), group));
            }
        }
    }
    scored.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal).then(a.1.cmp(&b.1)));
    scored.into_iter().take(limit).map(|(left, _, group)| (left, group)).collect()
}

// ---- search_frontier / residual_followups ------------------------------------------------------------------------------------

/// `search_frontier.mismatch_positions`: target-indexed residuals.
pub fn mismatch_positions(rows: &[Row]) -> BTreeSet<(usize, String)> {
    let mut positions = BTreeSet::new();
    let mut index = 0;
    for [marker, target, _] in normalized(rows) {
        if !target.is_empty() {
            if marker != " " {
                positions.insert((index, target));
            }
            index += 1;
        }
    }
    positions
}

pub const RESIDUAL_BURSTS: usize = 3;
pub const RESIDUAL_PROBES: usize = 2;

/// `residual_followups.FAMILIES`.
pub fn residual_families(kind: &str) -> &'static [&'static str] {
    match kind {
        "scheduling" => &[
            "narrow_load_subtraction", "one_shot_scope", "debug_statement_boundary", "delayed_narrow_capture", "debug_conversion_tail", "shared_shift_mask", "plain_float_slots", "return_contract",
            "narrow_expression_inline", "embedded_call_assignment", "inline_call_count", "typed_pointer_snapshot", "call_one_shot_scope", "debug_initialization_group", "debug_constant_initialization",
            "allocation_initialization_order", "scalar_schedule_order", "paired_load_order", "combined_scheduling", "local_declaration_order", "declaration_order", "byte_fill_constant",
        ],
        "allocation" => &[
            "parameter_carriers", "dead_copy_source", "divisor_normalization_copy", "divisor_value_scope", "divisor_flag_split", "regional_load_reuse", "delayed_narrow_capture", "shared_shift_mask",
            "return_contract", "narrow_expression_inline", "plain_float_slots", "narrow_call_destination", "branch_scalar_lifetime", "later_local_reuse", "later_operation_reuse", "later_call_reuse",
            "branch_local_reuse", "split_integer_phase", "split_integer_lifetime", "merge_integer_lifetimes", "loop_weight_scope",
        ],
        _ => &[],
    }
}

/// `residual_followups.kind`: only complete, same-length rows with an actually repaired target location earn a follow-up.
pub fn residual_kind(before: &[Row], after: &[Row], arch: Option<&str>) -> Option<&'static str> {
    if before.is_empty() || after.is_empty() {
        return None;
    }
    let (b, a) = (mismatch_positions(before), mismatch_positions(after));
    if b.difference(&a).next().is_none() {
        return None;
    }
    let diagnosis = diagnose(after, arch);
    if diagnosis.target_instructions == 0 || diagnosis.target_instructions != diagnosis.candidate_instructions {
        return None;
    }
    if diagnosis.target_frame != diagnosis.candidate_frame {
        return None;
    }
    if diagnosis.register_only {
        return Some("allocation");
    }
    if diagnosis.scheduling {
        return Some("scheduling");
    }
    None
}

/// `residual_followups.select`: up to `PROBES` of the proposals in the kind's families, best first.
pub fn residual_select(proposals: &[(String, String)], before: &[Row], after: &[Row], arch: Option<&str>) -> Vec<(String, String)> {
    let Some(kind) = residual_kind(before, after, arch) else { return vec![] };
    let preferred = residual_families(kind);
    let mut items: Vec<&(String, String)> = proposals.iter().collect();
    items.sort_by_key(|p| preferred.iter().position(|f| *f == p.0).unwrap_or(preferred.len()));
    items.into_iter().filter(|p| preferred.contains(&p.0.as_str())).take(RESIDUAL_PROBES).cloned().collect()
}

// ---- the frontier's structural slots (search_frontier.Frontier.offer) --------------------------------------------------------

/// `search_frontier.structure`: how much of the difference is structural (a register, stack or move row counts one, any other three).
pub fn structure(rows: &[Row]) -> i64 {
    normalized(rows).iter().filter(|r| r[0] != " ").map(|r| if matches!(r[0].as_str(), "r" | "s" | "o") { 1 } else { 3 }).sum()
}

/// `search_frontier.missing_operations`: target-only operations that are not branch-displacement noise.
pub fn missing_operations(rows: &[Row]) -> i64 {
    normalized(rows).iter().filter(|r| r[0] == "<" && !r[1].trim().is_empty() && !matches!(opcode(&r[1]), "nop" | "b" | "beq" | "bne" | "j")).count() as i64
}

/// `diff_summary.summarize(rows)['position_differences']`: how many instruction positions differ, when the rows are comparable.
pub fn position_differences(rows: &[Row]) -> Option<i64> {
    let (mut left, mut right) = (vec![], vec![]);
    let mut unknown = 0;
    let branch = fullmatch_regex_branch();
    for [marker, target, candidate] in rows {
        if !target.is_empty() {
            left.push(target.as_str());
        }
        if !candidate.is_empty() {
            right.push(candidate.as_str());
        }
        if marker == " " {
            continue;
        }
        let (a, b) = (target.split(' ').next().unwrap_or(""), candidate.split(' ').next().unwrap_or(""));
        let known = matches!(marker.as_str(), "r" | "s" | "o" | ">" | "<");
        if !known {
            let opcode = !a.is_empty() && !b.is_empty() && a != b;
            let branch_target = marker == "i" && a == b && branch.match_at(&cs(a), 0).is_some();
            if !(opcode || branch_target || marker == "i" || marker == "|") {
                unknown += 1;
            }
        }
    }
    let comparable = !left.is_empty() && left.len() == right.len() && unknown == 0;
    comparable.then(|| left.iter().zip(right.iter()).filter(|(a, b)| a != b).count() as i64)
}

fn fullmatch_regex_branch() -> Regex {
    // diff_summary.BRANCH
    re(r"^(?:j[a-z0-9]*|callq?|loop[a-z]*|b|bl|blr|blx|br|bctr|bctrl|cbnz|cbz|tbnz|tbz|b(?:eq|ne|lt|le|gt|ge|c1t|c1f)[a-z0-9+-]*|b\.(?:eq|ne|lt|le|gt|ge|hi|ls|hs|lo|mi|pl))$")
}

/// `search_frontier.shape_axes`: `(registers, order)`: how much of the difference is register content and how much is order.
pub fn shape_axes(rows: &[Row], arch: Option<&str>) -> Option<(i64, i64)> {
    let rows = normalized(rows);
    let target: Vec<&str> = rows.iter().filter(|r| !r[1].is_empty()).map(|r| r[1].as_str()).collect();
    let candidate: Vec<&str> = rows.iter().filter(|r| !r[2].is_empty()).map(|r| r[2].as_str()).collect();
    let register = register_regex(arch);
    let a: Vec<String> = target.iter().map(|t| normalise_registers(&register, t)).collect();
    let b: Vec<String> = candidate.iter().map(|t| normalise_registers(&register, t)).collect();
    if a.len() > 512 || counter(a.iter().map(|x| x.as_str())) != counter(b.iter().map(|x| x.as_str())) {
        return None;
    }
    let matching: usize = crate::modules::difflib::Matcher::new(&a, &b).matching_blocks().iter().map(|m| m.2).sum();
    let order = (a.len() - matching) as i64;
    let (left, right) = (counter(target.iter().copied()), counter(candidate.iter().copied()));
    let registers: i64 = left.iter().map(|(k, n)| (n - right.get(k).copied().unwrap_or(0)).max(0)).sum();
    Some((registers, order))
}

/// `search_frontier.unhelpful_detour`: a register-only parent that gained both frame and code size.
pub fn unhelpful_detour(arch: Option<&str>, baseline: &[Row], rows: &[Row]) -> bool {
    let Some(arch) = arch else { return false };
    if classify(baseline, None) != "register" {
        return false;
    }
    let (before, after) = (stack_layout(baseline, Some(arch)), stack_layout(rows, Some(arch)));
    let (Some(before_delta), Some(after_delta)) = (before.frame_delta, after.frame_delta) else { return false };
    if before_delta != 0 {
        return false;
    }
    let target_count = rows.iter().filter(|r| !r[1].is_empty()).count();
    let candidate_count = rows.iter().filter(|r| !r[2].is_empty()).count();
    after_delta < 0 && candidate_count > target_count && structure(rows) >= structure(baseline)
}

/// `search_frontier.structure_recovery`.
pub fn structure_recovery(before: &[Row], after: &[Row], arch: Option<&str>) -> bool {
    let (a, b) = (diagnose(before, arch), diagnose(after, arch));
    b.register_only
        && a.target_instructions == b.target_instructions
        && b.target_instructions == b.candidate_instructions
        && b.target_frame.is_some()
        && a.target_frame == b.target_frame
        && b.target_frame == b.candidate_frame
        && (!a.register_only || a.target_frame != a.candidate_frame)
}

/// `search_frontier.allocation_bridge`.
pub fn allocation_bridge(before: &[Row], after: &[Row], arch: Option<&str>) -> bool {
    let a = diagnose(before, arch);
    (a.scheduling || a.copy_near_miss) && a.target_frame.is_some() && a.target_frame == a.candidate_frame && structure_recovery(before, after, arch)
}

/// `search_frontier.mask_recovery`.
pub fn mask_recovery(before: &[Row], after: &[Row], arch: Option<&str>) -> bool {
    if arch != Some("mips") {
        return false;
    }
    let (old, new) = (diagnose(before, arch), diagnose(after, arch));
    missing_masks(before) > missing_masks(after)
        && old.target_instructions > 0
        && old.target_instructions == new.target_instructions
        && old.target_frame.is_some()
        && old.target_frame == old.candidate_frame
        && old.candidate_frame == new.candidate_frame
        && (new.target_instructions as i64 - new.candidate_instructions as i64).abs() <= 2
}

/// `search_frontier.pipeline_recovery`: an otherwise recovered operation sequence with at most two extra NOPs.
pub fn pipeline_recovery(before: &[Row], after: &[Row], arch: Option<&str>) -> bool {
    if arch != Some("mips") || before.is_empty() || after.is_empty() {
        return false;
    }
    let rows = normalized(after);
    let sequence = |column: usize| -> Vec<&str> { rows.iter().filter(|r| !r[column].is_empty()).map(|r| opcode(&r[column])).filter(|op| *op != "nop").collect() };
    let nops = |column: usize| rows.iter().filter(|r| !r[column].is_empty() && opcode(&r[column]) == "nop").count() as i64;
    let extra = nops(2) - nops(1);
    let (target, candidate) = (sequence(1), sequence(2));
    if target.is_empty() || target.len() > 512 || counter(target.iter().copied()) != counter(candidate.iter().copied()) {
        return false;
    }
    let matched: usize = crate::modules::difflib::Matcher::new(&target, &candidate).matching_blocks().iter().map(|m| m.2).sum();
    if target.len() - matched > 2 {
        return false;
    }
    let (a, b) = (diagnose(before, arch), diagnose(&rows, arch));
    0 < extra && extra <= 2 && a.target_frame.is_some() && a.target_frame == a.candidate_frame && a.candidate_frame == b.candidate_frame && b.candidate_frame == b.target_frame && structure(&rows) < structure(before)
}

/// One candidate's row-derived features for `select_frontier` (the fields the Python `Frontier.offer` computes, and the gateway's
/// `deep-frontier` takes). The regional features (`region_gain`, `damage`, `region_shape`) are `search_regions`' recovered-region
/// snapshots (app/region_repairs.py): the candidate's against its parent's.
#[derive(Clone, Debug, Default)]
pub struct FrontierNode {
    pub score: i64,
    pub fitness: i64,
    pub frame_distance: i64,
    pub damage: i64,
    pub layout: Vec<i64>,
    pub axes: Option<(i64, i64)>,
    pub frame_gap: Option<i64>,
    pub mask_recovery: bool,
    pub pipeline_recovery: bool,
    pub allocation_bridge: bool,
    pub position_differences: Option<i64>,
    pub missing_operations: i64,
    pub repaired_len: usize,
    pub structure_recovery: bool,
    pub region_gain: i64,
    pub region_shape: Option<String>,
    pub kind: String,
    pub allocation: String,
    pub output: String,
}

/// `Frontier.offer`'s node for a candidate that scored `score` with `rows`, against its parent's rows (`baseline`) and the best score.
/// None when the candidate is an unhelpful detour (a register-only parent that gained frame and size without repairing anything).
pub fn frontier_node(layout: [usize; 7], rows: &[Row], baseline: &[Row], score: i64, baseline_score: Option<i64>, arch: Option<&str>, output: String) -> Option<FrontierNode> {
    let mut repaired = mismatch_positions(baseline).difference(&mismatch_positions(rows)).count();
    if baseline_score.is_some_and(|b| score > b.saturating_mul(2)) {
        repaired = 0;
    }
    if repaired == 0 && baseline_score.map_or(true, |b| score >= b) && unhelpful_detour(arch, baseline, rows) {
        return None;
    }
    let normal = normalized(rows);
    let within = |factor: i64| baseline_score.is_some_and(|b| score <= b.saturating_mul(factor));
    let diagnosis = diagnose(&normal, arch);
    let (before_regions, after_regions) = (crate::search_regions::snapshot(baseline, arch), crate::search_regions::snapshot(&normal, arch));
    Some(FrontierNode {
        score,
        fitness: structure(&normal),
        frame_distance: stack_distance(&normal),
        damage: crate::search_regions::damage(&before_regions, &after_regions),
        layout: layout.iter().map(|&n| n as i64).collect(),
        axes: shape_axes(&normal, arch),
        frame_gap: frame_plateau_gap(&normal, arch),
        mask_recovery: within(4) && mask_recovery(baseline, &normal, arch),
        pipeline_recovery: within(4) && pipeline_recovery(baseline, &normal, arch),
        allocation_bridge: within(2) && allocation_bridge(baseline, &normal, arch),
        position_differences: position_differences(&normal),
        missing_operations: missing_operations(&normal),
        repaired_len: repaired,
        structure_recovery: within(2) && structure_recovery(baseline, &normal, arch),
        region_gain: crate::search_regions::gain(&before_regions, &after_regions),
        region_shape: after_regions.as_ref().map(|snapshot| snapshot.shape()),
        kind: classify(&normal, None).to_string(),
        allocation: format!("{:?}", (classify(&normal, None), diagnosis.target_frame, diagnosis.candidate_frame, &diagnosis.spill_offsets, &diagnosis.register_map, diagnosis.scheduling)),
        output,
    })
}

fn first_min_by_key<T, K: Ord>(items: impl Iterator<Item = T>, mut key: impl FnMut(&T) -> K) -> Option<T> {
    let mut best: Option<(K, T)> = None;
    for item in items {
        let k = key(&item);
        if best.as_ref().map_or(true, |(bk, _)| k < *bk) {
            best = Some((k, item));
        }
    }
    best.map(|(_, item)| item)
}

fn push_unique(selected: &mut Vec<usize>, index: usize) {
    if !selected.contains(&index) {
        selected.push(index);
    }
}

pub const FRONTIER_WIDTH: usize = 6;
pub const REGIONAL_SLOTS: usize = 2;

/// `Frontier.offer`'s beam selection (the gateway's `deep-frontier select_frontier` is the same code): the indexes of the nodes kept.
pub fn select_frontier(nodes: &[FrontierNode], width: usize, regional_slots: usize, baseline_score: Option<i64>, baseline_axes: Option<(i64, i64)>, baseline_missing: i64) -> Vec<usize> {
    let n = nodes.len();
    if n == 0 || width == 0 {
        return vec![];
    }
    let mut numeric: Vec<usize> = (0..n).collect();
    numeric.sort_by_key(|&i| (nodes[i].score, nodes[i].fitness, nodes[i].frame_distance));
    let mut structural: Vec<usize> = (0..n).collect();
    structural.sort_by_key(|&i| (nodes[i].damage, nodes[i].fitness, nodes[i].frame_distance, nodes[i].score));
    let mut selected: Vec<usize> = vec![numeric[0]];
    if let Some(base) = baseline_score {
        let first = &nodes[selected[0]].layout;
        if let Some(i) = first_min_by_key((0..n).filter(|&i| &nodes[i].layout != first && nodes[i].score <= base * 4), |&i| (nodes[i].fitness, nodes[i].score)) {
            selected.push(i);
        }
    }
    if let (Some(axes), Some(base)) = (baseline_axes, baseline_score) {
        for axis in 0..2 {
            let value = |a: (i64, i64)| if axis == 0 { a.0 } else { a.1 };
            if let Some(i) = first_min_by_key((0..n).filter(|&i| nodes[i].axes.is_some_and(|a| value(a) < value(axes)) && nodes[i].score <= base * 4), |&i| (value(nodes[i].axes.unwrap()), nodes[i].score)) {
                push_unique(&mut selected, i);
            }
        }
    }
    if let Some(i) = first_min_by_key((0..n).filter(|&i| nodes[i].frame_gap.is_some_and(|g| g != 0)), |&i| (nodes[i].frame_gap.unwrap(), nodes[i].score)) {
        push_unique(&mut selected, i);
    }
    if let Some(base) = baseline_score {
        if let Some(i) = first_min_by_key((0..n).filter(|&i| nodes[i].score <= base * 4 && nodes[i].mask_recovery), |&i| (nodes[i].missing_operations, nodes[i].fitness, nodes[i].score)) {
            push_unique(&mut selected, i);
        }
        if let Some(i) = first_min_by_key((0..n).filter(|&i| nodes[i].score <= base * 4 && nodes[i].pipeline_recovery), |&i| (nodes[i].fitness, nodes[i].score)) {
            push_unique(&mut selected, i);
        }
        if let Some(i) = first_min_by_key((0..n).filter(|&i| nodes[i].score <= base * 2 && nodes[i].allocation_bridge), |&i| nodes[i].score) {
            push_unique(&mut selected, i);
        }
    }
    if let Some(i) = first_min_by_key((0..n).filter(|&i| nodes[i].position_differences.is_some()), |&i| (nodes[i].position_differences.unwrap(), nodes[i].score)) {
        push_unique(&mut selected, i);
    }
    if let Some(base) = baseline_score {
        if let Some(i) = first_min_by_key((0..n).filter(|&i| nodes[i].score <= base * 2 && nodes[i].missing_operations < baseline_missing), |&i| (nodes[i].missing_operations, nodes[i].fitness, nodes[i].score)) {
            push_unique(&mut selected, i);
        }
    }
    let mut repaired: Vec<usize> = (0..n).filter(|&i| nodes[i].repaired_len > 0).collect();
    repaired.sort_by_key(|&i| (-(nodes[i].repaired_len as i64), nodes[i].damage, nodes[i].fitness, nodes[i].score));
    if let Some(&first) = repaired.first() {
        push_unique(&mut selected, first);
    }
    if let Some(base) = baseline_score {
        if let Some(&i) = structural.iter().find(|&&i| nodes[i].score <= base * 2 && nodes[i].structure_recovery) {
            push_unique(&mut selected, i);
        }
    }
    if regional_slots > 0 {
        let mut regional: Vec<usize> = (0..n).collect();
        regional.sort_by_key(|&i| (-nodes[i].region_gain, nodes[i].damage, nodes[i].score));
        let mut shapes: HashSet<&str> = HashSet::new();
        let mut taken = 0;
        for i in regional {
            let node = &nodes[i];
            if node.region_gain <= 0 {
                continue;
            }
            let Some(shape) = node.region_shape.as_deref() else { continue };
            if shapes.insert(shape) {
                push_unique(&mut selected, i);
                taken += 1;
                if taken == regional_slots {
                    break;
                }
            }
        }
    }
    for &i in &structural {
        if !selected.iter().any(|&s| nodes[s].kind == nodes[i].kind) {
            selected.push(i);
        }
    }
    for &i in &structural {
        if !selected.iter().any(|&s| nodes[s].allocation == nodes[i].allocation) {
            selected.push(i);
        }
    }
    for &i in &structural {
        push_unique(&mut selected, i);
    }
    let mut out = Vec::with_capacity(width.min(selected.len()));
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for i in selected {
        let count = counts.entry(nodes[i].output.as_str()).or_insert(0);
        if *count >= 2 {
            continue;
        }
        *count += 1;
        out.push(i);
        if out.len() == width {
            break;
        }
    }
    out
}
