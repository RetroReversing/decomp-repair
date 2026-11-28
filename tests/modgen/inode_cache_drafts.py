"""Generators for inode_cache_drafts (tests/module_diff.py): the page-cache initializer m2c wrote for a MIPS inode reader."""
import random

from . import common

READ = "__osPfsRWInode"
REQUIRED = ['addiu $sp, $sp, -304', 'sw $s0, 272($sp)', 'addiu $s5, $sp, 16', 'addiu $a1, $sp, 16', 'andi $s0, $s3, 255',
            'lw $s1, 96($s2)', 'lbu $v0, 100($s2)', 'sb $zero, 257($v0)', 'sb $v0, 256($s4)', 'lhu $a0, 0($a2)',
            'sllv $t0, $s6, $v0', 'lbu $v1, 257($v0)', 'sb $v1, 257($v0)', 'addiu $a2, $a2, 2', 'srl $v1, $v1, 8',
            'srl $v0, $v0, 2', 'sll $v1, $v1, 5']
KEYS = ["clear", "dest", "cache", "counter", "fs", "bank", "loop", "first", "status", "result", "index", "page", "entry", "word",
        "high", "slot", "done"]
TEMPLATE = ("{clear} = 0xFF; {dest} = {cache} + 0xFF; do { M2C_FIELD({dest}, s8 *, 0x101) = 0; {clear} -= 1; {dest} -= 1; } "
            "while ({clear} >= 0); M2C_FIELD({cache}, s8 *, 0x100) = 0xFF; {counter} = 0; if (M2C_FIELD({fs}, u8 *, 0x64) != 0) { "
            "{bank} = 0 & 0xFF; {loop}: {first} = 1; if ({bank} == 0) { {first} = M2C_FIELD({fs}, s32 *, 0x60); } "
            "{status} = " + READ + "({fs}, (u16 (*)[]) &sp10[0], 0, {bank}); "
            "{result} = {status}; if (!(({status} != 0) & ({status} != 3))) { {index} = {first}; if ({index} < 0x80) { "
            "{page} = &(&sp10[0])[{index}]; do { {entry} = *{page}; {word} = {entry} & 0xFFFF; {index} += 1; "
            "if ({word} >= M2C_FIELD({fs}, s32 *, 0x60)) { {high} = (u32) {word} >> 8; "
            "if ({high} != {bank}) { {slot} = {cache} + (((u32) ({entry} & 0xFF) >> 2) + (({high} & 7) << 5)); "
            "M2C_FIELD({slot}, u8 *, 0x101) = (u8) (M2C_FIELD({slot}, u8 *, 0x101) | (1 << ({bank} & 7))); "
            "} } {page} += 2; } while ({index} < 0x80); } "
            "{counter} += 1; {bank} = {counter} & 0xFF; "
            "if ((u32) ({counter} & 0xFF) >= (u8) M2C_FIELD({fs}, u8 *, 0x64)) { goto {done}; } "
            "goto {loop}; } } else { {done}: {result} = 0; } return {result};")
TYPES = {"clear": "s32", "counter": "s32", "bank": "s32", "first": "s32", "status": "s32", "result": "s32", "index": "s32",
         "word": "s32", "dest": "void*", "page": "u16*", "entry": "u16", "high": "u32", "slot": "void*"}


def fill(names):
    out = TEMPLATE
    for k, v in names.items():
        out = out.replace("{" + k + "}", v)
    return out


def rewrite(rng):
    pool = ["a%d" % i for i in range(40)] + ["temp_v0", "var_s0", "fs", "cache", "D_80001"]
    names = dict(zip(KEYS, rng.sample(pool, len(KEYS))))
    if rng.random() < .1:
        names["slot"] = names["dest"]
    if rng.random() < .05:
        names["fs"] = names["cache"]
    body = fill(names)
    if rng.random() < .08:
        body = body.replace("0x100", "0x101", 1)
    loc = {names[k]: t for k, t in TYPES.items()}
    if rng.random() < .1:
        loc[names["page"]] = "u16"
    if rng.random() < .05:
        loc["extra"] = "s32"
    rows = list(REQUIRED) + ["jal " + READ] + ["slti $v0, $a1, 128"] * 2
    if rng.random() < .1:
        rows.remove(rng.choice(rows))
    if rng.random() < .05:
        rows.append("jalr $t9")
    rng.shuffle(rows)
    fs, cache = names["fs"], names["cache"]
    name = "func_80001234"
    decl = f"s32 {READ}(void *, u16 (*)[], M2C_UNK, s32);\n" if rng.random() < .93 else ""
    sig_args = f"void *{fs}, void *{cache}" if rng.random() < .95 else f"void *{cache}, void *{fs}"
    other = rng.choice(["", "", "void other(void) {\n    x = 1;\n}\n", "/* c */\n"])
    inner = ("    " + body) if rng.random() < .96 else body.replace("done", "dne")
    source = f"{other}{decl}s32 {name}({sig_args})\n{{\n{inner}\n}}\n"
    if rng.random() < .05:
        source += "void g(void) { " + READ + "(0); }\n"
    context = rng.choice(["", "", "", "#define bank 1\n", READ + "(1);", "x"])
    end = source.rfind("}", 0, source.find("void g") if "void g" in source else len(source))
    if rng.random() < .05:
        name = "missing"
    return [source, name, context, loc, body, end, rows]


def evidence(rng):
    rows = list(REQUIRED) + ["jal " + READ] + ["slti $v0, $a1, 128"] * rng.choice([2, 2, 2, 1, 3])
    if rng.random() < .3:
        rows.remove(rng.choice(rows))
    if rng.random() < .1:
        rows.append(rng.choice(["jal other", "jalr $t9", "jal " + READ]))
    rng.shuffle(rows)
    return [rows]


def _rewrite_py(source, name, context, loc, body, end, rows):
    from decomprepair.integer_repair_support import view
    from decomprepair import inode_cache_drafts as m
    part = view(source, name)
    return m.rewrite(part, name, context, loc, body, end, rows) if part else None


FUNCTIONS = {"inode_cache_drafts.rewrite": rewrite, "inode_cache_drafts.evidence": evidence}
WRAPPERS = {"inode_cache_drafts.rewrite": _rewrite_py}
