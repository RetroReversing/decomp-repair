//! Regression tests for the differences between the Python library's answers (v0.6.716, recorded by decompdecomp's
//! tools/repair_differential.py) and this crate's: `mips.asm_reason`'s hand-written reasons, `m2cfix`'s siblings (the sources' own
//! field macros, `M2C_BREAK`), and a record argument for `mips_callback_flow.trace`. Every expected answer is what the Python
//! returned for the same call (synthetic inputs only).
use decomprepair_core::ffi;

type Entry = unsafe extern "C" fn(*const u8, usize, *const u8, usize, *mut usize) -> *mut u8;

fn call(entry: Entry, name: &str, args: &[&str]) -> Option<String> {
    let joined = args.join("\t");
    let mut len = 0usize;
    unsafe {
        let ptr = entry(name.as_ptr(), name.len(), joined.as_ptr(), joined.len(), &mut len);
        if ptr.is_null() {
            return None;
        }
        let text = String::from_utf8(std::slice::from_raw_parts(ptr, len).to_vec()).unwrap();
        ffi::decomprepair_free(ptr, len);
        Some(text)
    }
}

fn json(name: &str, args: &[&str]) -> Option<String> {
    call(ffi::decomprepair_dispatch_json, name, args)
}

fn json2(name: &str, args: &[&str]) -> Option<String> {
    call(ffi::decomprepair_dispatch_json2, name, args)
}

/// A text argument as the ABI takes it.
fn t(text: &str) -> String {
    let mut out = String::from("u:");
    for c in text.chars() {
        match c {
            '\\' => out.push_str("\\\\"),
            '\t' => out.push_str("\\T"),
            '\n' => out.push_str("\\N"),
            ',' => out.push_str("\\C"),
            '[' => out.push_str("\\L"),
            ']' => out.push_str("\\R"),
            '(' => out.push_str("\\P"),
            ')' => out.push_str("\\Q"),
            '=' => out.push_str("\\E"),
            '{' => out.push_str("\\B"),
            '}' => out.push_str("\\D"),
            c => out.push(c),
        }
    }
    out
}

fn bytes(hex: &str) -> String {
    let list: Vec<String> = (0..hex.len()).step_by(2).map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap().to_string()).collect();
    format!("[{}]", list.join(","))
}

// ---- 2. mips.asm_reason ----------------------------------------------------------------------------------------------------

#[test]
fn asm_reason_names_hand_written_code() {
    let args = |hex: &str| vec![bytes(hex), "1".to_string(), "0".to_string(), t(""), t("")];
    let ask = |hex: &str| {
        let a = args(hex);
        let refs: Vec<&str> = a.iter().map(|x| x.as_str()).collect();
        json("mips.asm_reason", &refs)
    };
    assert_eq!(
        ask("8c82000024100001ac82000003e0000800000000").as_deref(),
        Some(r#""writes s0 before saving it: compiled code keeps callee-saved registers for its caller and saves one before its first write""#)
    );
    assert_eq!(
        ask("20820001108000030000000003e000080000000003e0000800000000").as_deref(),
        Some(r#""uses addi (integer arithmetic that traps on overflow): C's + and - don't trap, and its compilers emit addiu/addu instead""#)
    );
    // bltzal $zero, +8; nop; jr $ra; nop
    assert_eq!(
        ask("041000010000000003e0000800000000").as_deref(),
        Some(r#""uses bltzal $zero to capture $ra (PC-relative addressing): compilers don't emit this, so this is hand-written assembly""#)
    );
    // bal +16 (bgezal $zero, +16); nop; jr $ra; nop
    assert_eq!(
        ask("041100030000000003e0000800000000").as_deref(),
        Some(r#""uses PC-relative bal (bgezal $zero) calls: compiled C calls with jal/jalr, so this is hand-written assembly""#)
    );
    // PIC bgezal $zero, .+8 (imm == 1) is NOT flagged as bal
    assert_eq!(
        ask("041100010000000003e0000800000000").as_deref(),
        Some("null")
    );
    // addiu $sp, $sp, -0x44 (non-8-byte-aligned frame); addiu $sp, $sp, 0x44; jr $ra; nop
    assert_eq!(
        ask("27bdffbc27bd004403e0000800000000").as_deref(),
        Some(r#""adjusts $sp by -0x44 (not 8-byte aligned): MIPS ABIs keep $sp 8-byte aligned, so this is hand-written assembly""#)
    );
    // addiu $sp, $sp, -0x48 (8-byte-aligned frame) is NOT flagged
    assert_eq!(
        ask("27bdffb827bd004803e0000800000000").as_deref(),
        Some("null")
    );
}

// ---- 3. m2cfix ---------------------------------------------------------------------------------------------------------------

#[test]
fn m2cfix_expands_the_sources_own_field_macros() {
    let source = "#define W(p,o) (*(int*)((char*)(p)+(o)))\n#define P(p,o) (*(char**)((char*)(p)+(o)))\nvoid f(char *a) { W(P(a,4),8)=W(a,12); }";
    let got = json("m2cfix.expand_macros", &[&t(source), &t("")]).unwrap();
    let want = "#define W(p,o) (*(int*)((char*)(p)+(o)))\n#define P(p,o) (*(char**)((char*)(p)+(o)))\nvoid f(char *a) { (*(int *)((char *)((*(char* *)((char *)(a) + (4)))) + (8)))=(*(int *)((char *)(a) + (12))); }";
    assert_eq!(got, format!("\"{}\"", want.replace('\n', "\\u000a")));
}

#[test]
fn m2cfix_rewrites_the_break_macro() {
    let got = json("m2cfix.refine_draft", &[&t("int f(void) { M2C_BREAK(9); return 1; }"), &t("f"), &t("break 9")]).unwrap();
    assert_eq!(got, r#""int f(void) { __builtin_mips_debug_break(); return 1; }""#);
}

// ---- 4. a record for mips_callback_flow.trace ------------------------------------------------------------------------------------

#[test]
fn callback_flow_takes_the_record_the_python_callers_pass() {
    let image = bytes(&"00".repeat(64));
    let record = format!("[[[{},{}],[{},0],[{},64],[{},2147483648]]]", t("name"), t("f"), t("rom"), t("size"), t("vram"));
    let positional = format!("[[{},0,64,2147483648,0]]", t("f"));
    let by_record = json("mips_callback_flow.trace", &[&image, &record, &t("big"), "64", "64"]);
    let by_position = json("mips_callback_flow.trace", &[&image, &positional, &t("big"), "64", "64"]);
    assert_eq!(by_record.as_deref(), Some(r#"{"t":[[],false]}"#));
    assert_eq!(by_record, by_position);
}

