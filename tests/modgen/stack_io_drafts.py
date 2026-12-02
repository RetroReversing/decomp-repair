"""Generators for stack_io_drafts (tests/module_diff.py): the two MIPS IO drafts m2c leaves with a stack aggregate."""
from . import inode_cache_drafts as cache_gen

READ = "__osPfsRWInode"
COPY = ['lwl $v0, 0($sp)', 'lwr $v0, 3($sp)', 'lwl $v1, 4($sp)', 'lwr $v1, 7($sp)',
        'swl $v0, 0($a3)', 'swr $v0, 3($a3)', 'swl $v1, 4($a3)', 'swr $v1, 7($a3)']
REQUEST = ("{dest} = {cast}&{base} + {offset}; {index} = 0; M2C_FIELD(&{base}, s32 *, {status}) = 1; sp1 = {b1}; "
           "M2C_FIELD(&{base}, s8 *, {command}) = {arg}; sp0 = {b0}; sp2 = {b2}; sp3 = {arg}; sp4 = {b4}; sp5 = {b5}; sp6 = {b6}; sp7 = {b7}; "
           "if ((s32) M2C_FIELD(&{count}, u8 *, {count_offset}) > 0) { do { M2C_FIELD({dest}, s8 *, 0) = M2C_UNALIGNED32(sp0); "
           "M2C_FIELD({dest}, M2C_UNK *, 4) = M2C_UNALIGNED32(sp4); {index} += 1; {dest} += 8; } "
           "while ({index} < (s32) M2C_FIELD(&{count}, u8 *, {count_offset})); } *{dest} = {end};")
SCAN = ['addiu $sp, $sp, -304', 'sw $s0, 272($sp)', 'addiu $s4, $sp, 16', 'addiu $a1, $sp, 16', 'addu $a2, $zero, $zero', 'andi $s0, $s1, 255',
        'lw $v0, 0($s2)', 'lbu $v0, 100($s2)', 'lw $v0, 96($s2)', 'lhu $v0, 0($v1)', 'xori $v0, $v0, 3', 'addiu $v1, $v1, 2',
        'sll $v0, $s3, 8', 'sw $v0, 0($s5)']
INODE = ("{total} = 0; if (!(M2C_FIELD({arg}, s32 *, 0) & 1)) { return 5; } {status} = 2; if (__osCheckId({arg}) != 2) { "
         "{bank} = 0; if ((u8) M2C_FIELD({arg}, u8 *, 0x64) > 0U) { {loop}: {wanted} = {bank} & 0xFF; "
         "{status} = " + READ + "({arg}, (u16 (*)[]) &sp10[0], 0, {wanted}); "
         "if ({status} == 0) { {first} = 1; if ({wanted} == 0) { {first} = M2C_FIELD({arg}, s32 *, 0x60); } "
         "{index} = {first}; if ({index} < 0x80) { {cursor} = &(&sp10[0])[{index}]; "
         "do { {index} += 1; {total} += *{cursor} == 3; {cursor} += 2; } while ({index} < 0x80); } {bank} += 1; "
         "if ((u32) ({bank} & 0xFF) >= (u8) M2C_FIELD({arg}, u8 *, 0x64)) { goto {done}; } goto {loop}; } } "
         "else { {done}: *{result} = {total} << 8; {status} = 0; } } return {status};")


def fill(tpl, names):
    for k, v in names.items():
        tpl = tpl.replace("{" + k + "}", str(v))
    return tpl


def request_case(rng):
    pool = ["a%d" % i for i in range(30)] + ["temp_v0", "var_s0", "device", "config", "input", "dest", "i"]
    keys = ["dest", "index", "base", "count", "arg"]
    n = dict(zip(keys, rng.sample(pool, 5)))
    if rng.random() < .05:
        n["count"] = n["base"]
    num = lambda: rng.choice([str(rng.randint(0, 255)), hex(rng.randint(0, 255)), "%dU" % rng.randint(0, 9), "0x%XU" % rng.randint(0, 99)])
    for k in ["offset", "status", "command", "count_offset", "end"] + ["b%d" % i for i in range(8) if i != 3]:
        n[k] = num()
    if rng.random() < .6:
        n["offset"], n["status"], n["command"], n["count_offset"] = (str(rng.randint(1, 60)) for _ in range(4))
    n["cast"] = rng.choice(["", "(char *)"])
    body = fill(REQUEST, n)
    if rng.random() < .06:
        body = body.replace("sp3 = ", "sp3 = 1 + ", 1)
    ival = lambda s: int(s.rstrip("uUlL"), 16 if s.lower().startswith("0x") else 10)
    addr = {n["base"]: rng.choice([0x80100000, 0x80200000, 0xFFFFFF00]), n["count"]: rng.choice([0x80300000, 0x80100000])}
    rows = list(COPY) + ['addiu $sp, $sp, -16', 'addiu $a3, $a3, 8', 'slt $v0, $a2, $v0', 'addiu $a2, $a2, 1']
    pre = []
    for f, op, reg in [("offset", "addiu", "$a3, $a3"), ("status", "sw", "$v0"), ("command", "sb", "$a0")]:
        tail = "" if f == "offset" else "($at)"
        pre.append(f"{op} {reg}, %lo({n['base']} + {ival(n[f])}){tail}")
    pre += [f"lbu $a1, %lo({n['count']} + {ival(n['count_offset'])})($a1)", f"lbu $v0, %lo({n['count']} + {ival(n['count_offset'])})($v0)"]
    stores = []
    for i in range(8):
        if i == 3:
            stores.append("sb $a0, 3($sp)")
        else:
            v = ival(n["b%d" % i])
            stores += [f"addiu $v0, $zero, {v}", f"sb $v0, {i}($sp)"]
    tailrows = [f"addiu $v0, $zero, {ival(n['end'])}", "sb $v0, 0($a3)"]
    lines = pre + stores + rows + tailrows
    r = rng.random()
    if r < .06:
        lines.remove(rng.choice(lines))
    elif r < .1:
        lines.append(rng.choice(["jal foo", "lbu $v0, 1($a0)", "sb $v0, 3($sp)", "addiu $v0, $zero, 300"]))
    elif r < .14:
        k = rng.randrange(len(stores))
        stores[k] = rng.choice(["sb $v0, 2($sp)", "sb $a1, 5($sp)", "addiu $v0, $zero, 99"])
        lines = pre + stores + rows + tailrows
    if rng.random() < .1:
        addr[n["base"]] = 0xFFFFFFFF
    if rng.random() < .15:
        lines = [l.replace(" 12", " 0xc") for l in lines]
    ext = "".join(f"extern M2C_UNK {s};\n" for s in dict.fromkeys([n["base"], n["count"]]) if rng.random() < .96)
    if rng.random() < .05:
        ext += f"extern M2C_UNK {n['base']};\n"
    sig = rng.choice(["void send_byte(s8 %s)" % n["arg"]] * 9 + ["void send_byte(s8 x)"])
    body_c = "\n".join(f"    {p}" for p in ["s8 sp0;", "s32 %s;" % n["index"], body])
    other = rng.choice(["", "", "void o(void) {\n    x = 1;\n}\n"])
    source = f"{other}{ext}{sig} {{\n{body_c}\n}}\n"
    loc = {f"sp{i}": "s8" for i in range(8)}
    loc.update({n["dest"]: "s8*", n["index"]: "s32"})
    if rng.random() < .06:
        loc["extra"] = "s32"
    table = None if rng.random() < .05 else [[k, v] for k, v in addr.items() if rng.random() < .97]
    context = rng.choice(["", "", "", "volatile int %s;" % n["base"], "#define D_80100008 1\n"])
    end = source.rfind("}")
    return [source, "send_byte" if rng.random() < .96 else "nothere", context, loc, body, end, lines, table]


def inode_case(rng):
    if rng.random() < .25:
        return cache_gen.rewrite(rng)
    pool = ["a%d" % i for i in range(40)] + ["temp_v0", "var_s0", "fs"]
    keys = ["total", "status", "bank", "wanted", "first", "index", "cursor", "loop", "done", "arg", "result"]
    n = dict(zip(keys, rng.sample(pool, len(keys))))
    if rng.random() < .08:
        n["cursor"] = n["index"]
    body = fill(INODE, n)
    if rng.random() < .06:
        body = body.replace("0x80", "0x7F", 1)
    loc = {n[k]: "s32" for k in ["total", "status", "bank", "wanted", "first", "index"]}
    loc[n["cursor"]] = "u16*"
    if rng.random() < .08:
        loc[n["cursor"]] = "u16"
    rows = list(SCAN) + ["jal __osCheckId", "jal " + READ] + ["slti $v0, $a0, 128"] * 2
    if rng.random() < .1:
        rows.remove(rng.choice(rows))
    if rng.random() < .05:
        rows.append("jalr $t9")
    rng.shuffle(rows)
    name = "func_80001234"
    decl = f"s32 {READ}(void *, u16 (*)[], M2C_UNK, s32);\n" if rng.random() < .94 else ""
    sig = f"s32 {name}(void *{n['arg']}, s32 *{n['result']})" if rng.random() < .95 else f"s32 {name}(void *{n['result']}, s32 *{n['arg']})"
    source = f"{rng.choice(['', '/* c */\n'])}{decl}{sig}\n{{\n    {body}\n}}\n"
    context = rng.choice(["", "", "", READ + "(1);"])
    if rng.random() < .05:
        name = "missing"
    return [source, name, context, loc, body, source.rfind("}"), rows]


def request_ev(rng):
    rows = list(COPY) + ['addiu $sp, $sp, -16', 'addiu $a3, $a3, 8', 'slt $v0, $a2, $v0', 'addiu $a2, $a2, 1', 'lbu $a1, 1($a1)', 'lbu $v0, 2($v0)']
    if rng.random() < .3:
        rows.remove(rng.choice(rows))
    if rng.random() < .15:
        rows.append(rng.choice(["jal x", "jalr $t9", "lbu $v1, 3($v1)"]))
    if rng.random() < .2:
        rows = [r.replace(" 8", " 0x8") for r in rows]
    return [rows]


def inode_ev(rng):
    if rng.random() < .3:
        return cache_gen.evidence(rng)
    rows = list(SCAN) + ["jal __osCheckId", "jal " + READ] + ["slti $v0, $a0, 128"] * rng.choice([2, 2, 2, 1, 3])
    if rng.random() < .3:
        rows.remove(rng.choice(rows))
    if rng.random() < .1:
        rows.append(rng.choice(["jal other", "jalr $t9"]))
    rng.shuffle(rows)
    return [rows]


def _request_py(source, name, context, loc, body, end, lines, table):
    from decomprepair.integer_repair_support import view
    from decomprepair import stack_io_drafts as m
    part = view(source, name)
    if not part:
        return None
    resolve = None if table is None else (lambda s: dict((k, v) for k, v in table).get(s))
    return m.request(part, name, context, loc, body, end, lines, resolve)


def _inode_py(source, name, context, loc, body, end, lines):
    from decomprepair.integer_repair_support import view
    from decomprepair import stack_io_drafts as m
    part = view(source, name)
    return m.inode(part, name, context, loc, body, end, lines) if part else None


FUNCTIONS = {"stack_io_drafts.request": request_case, "stack_io_drafts.inode": inode_case,
             "stack_io_drafts.request_evidence": request_ev, "stack_io_drafts.inode_evidence": inode_ev}
WRAPPERS = {"stack_io_drafts.request": _request_py, "stack_io_drafts.inode": _inode_py}
