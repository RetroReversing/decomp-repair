"""Generators for likely_branch_cursor (tests/module_diff.py): a KMC list loop with a branch-likely and a shared cursor advance."""
from . import common
from .wave3_m_common import func

ABI = {16: "$s0", 17: "$s1", 18: "$s2", 19: "$s3", 20: "$s4", 21: "$s5", 22: "$s6", 23: "$s7"}


def asm_text(rng, cur=None, nxt=None):
    cur = cur if cur is not None else rng.randint(0, 7)
    nxt = nxt if nxt is not None else rng.choice([r for r in range(8) if r != cur])
    reg = lambda k, numeric: f"${16 + k}" if numeric else f"$s{k}"
    num = rng.random() < .25
    c, n = reg(cur, num), reg(nxt, num)
    test = rng.choice(["$v0", "$a0", "$2", "$zero", c, n])
    row = lambda: rng.choice(["", "", "/* 1A2B 80001000 0C000000 */ "])
    loop, join = rng.choice([("L80001000", "L80001020"), ("L1", "L2")])
    rel = rng.choice(["release", "func_80002000"])
    lw_off = rng.choice(["0", "0x0", ""])
    lines = [f".{loop}:", f"{row()}lw {n}, {lw_off}({c})", f"{row()}beql {test}, $zero, .{join}", f"{row()}addu {c}, {n}, $zero",
             *([f"{row()}lw $a0, 4({n})"] if rng.random() < .9 else []), f"{row()}jal {rel}", f"{row()}addu {c}, {n}, $zero", f".{join}:", f"{row()}bnez {c}, .{loop}", f"{row()}nop"]
    if rng.random() < .15:
        lines.insert(2, f"{row()}nop")  # the load no longer sits right before the branch
    if rng.random() < .1:
        lines.insert(rng.randint(0, 3), f"{row()}beql $a1, $zero, .L9")
    if rng.random() < .05:
        lines.append(".Ldecomp_cursor_active:")
    if rng.random() < .15:
        lines[-2] = f"{row()}bnez {c}, .Lother"
    return "\n".join(lines) + "\n", cur, nxt, rel


def asm_case(rng):
    return [asm_text(rng)[0]]


def source_case(rng):
    asm, cur, nxt, rel = asm_text(rng)
    ind = rng.choice(["    ", "  ", "\t"])
    var = f"var_s{cur if rng.random() < .93 else (cur + 1) % 8}"
    tmp = f"temp_s{nxt if rng.random() < .93 else (nxt + 1) % 8}"
    release = rel if rng.random() < .93 else "other"
    zero = rng.choice(["0", "0x0", "0", "1"])
    end = rng.choice(["NULL", "0", "NULL", "1"])
    decl_v = f"{ind}void *{var};" if rng.random() < .95 else f"{ind}void *{var}, *x;"
    decl_t = f"{ind}void *{tmp};" if rng.random() < .95 else ""
    body = [decl_v, decl_t, f"{ind}s32 active;", f"{ind}do {{",
            f"{ind*2}{tmp} = M2C_FIELD({var}, void **, {zero});",
            f"{ind*2}if (active == 0) {{",
            f"{ind*3}{var} = {tmp};",
            f"{ind*2}}} else {{",
            f"{ind*3}{var} = {tmp};",
            f"{ind*3}{release}();",
            f"{ind*2}}}",
            f"{ind}}} while ({var} != {end});"]
    if rng.random() < .1:
        body.insert(5, f"{ind*2}foo(&{var});")
    if rng.random() < .05:
        body.insert(4, f"{ind*2}goto out;")
    if rng.random() < .1:
        body.append(common.c_text(rng, 3))
    source = func(rng, "\n".join(b for b in body if b))
    if rng.random() < .05:
        source = source.replace("M2C_FIELD", "FIELD")
    header = rng.choice(["", "", "", f"#define {var} 1\n", "#define other 2\n"])
    name = "func_80001234" if rng.random() < .96 else "missing"
    return [source, name, asm, header]


FUNCTIONS = {"likely_branch_cursor.applies": asm_case, "likely_branch_cursor.draft_asm": asm_case, "likely_branch_cursor.rewrite": source_case}
