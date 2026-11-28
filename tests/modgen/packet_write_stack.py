"""Generators for packet_write_stack (tests/module_diff.py): the packet write m2c wrote for a MIPS controller-pak write."""
from . import common

STATUS = "pakQueryStatus"
DECLS = ['M2C_UNK __osSiRawStartDma(M2C_UNK, void *);', 'M2C_UNK osRecvMesg(s32, M2C_UNK, M2C_UNK);',
         'u32 pakQueryStatus(s32, u16 *);', 'M2C_UNK pfs_build_write_cmd(s32, M2C_UNK);', 'M2C_UNK pif_lock();',
         'M2C_UNK pif_unlock();']
CALLS = ["pif_lock", STATUS, STATUS, "pfs_build_write_cmd", "__osSiRawStartDma", "osRecvMesg", "__osSiRawStartDma", "osRecvMesg",
         "pif_unlock"]
POOL = ["a%d" % i for i in range(30)] + ["temp_v0", "var_s0", "queue", "D_80001", "D_80002"]


def body_for(n, cast1, cast2):
    return (f"pif_lock(); {n['base']} = {cast1}&{n['order']} + {n['offset']}; {n['result']} = {STATUS}({n['queue']}, &sp20); "
            f"if ({n['result']} == 0) {{ {n['kind']} = sp20 & 0xC000 & 0xFFFF; "
            f"if ({n['kind']} == 0x8000) {{ if ((u32) ({n['channel']} & 0xFF) >= 0x40U) {{ "
            f"{n['result']} = -1U; }} }} else if ({n['kind']} != 0xC000) {{ {n['result']} = 8; }} "
            f"if ({n['result']} != 0) {{ }} else {{ {n['loop']}: if (sp22 & 0x80) {{ "
            f"{STATUS}({n['queue']}, &sp20); goto {n['loop']}; }} pfs_build_write_cmd({n['channel']} & 0xFF, {n['data']}); "
            f"{n['dma']} = {cast2}&{n['order']} + {n['offset']}; "
            f"__osSiRawStartDma(1, {n['dma']}); osRecvMesg({n['queue']}, 0, 1); __osSiRawStartDma(0, {n['dma']}); "
            f"M2C_FIELD(&{n['stream']}, s8 *, {n['stamp']}) = 5; osRecvMesg({n['queue']}, 0, 1); "
            f"sp10 = M2C_UNALIGNED32(M2C_FIELD({n['base']}, M2C_UNK *, 4)); sp14 = M2C_UNALIGNED32(M2C_FIELD({n['base']}, M2C_UNK *, 8)); "
            f"sp18 = M2C_UNALIGNED32(M2C_FIELD({n['base']}, M2C_UNK *, 0xC)); "
            f"{n['result']} = (u32) (sp11 & 0xC0) >> 4; }} }} pif_unlock(); return {n['result']};")


def base_rows(order, stream, offset, stamp):
    rows = ["addiu $sp, $sp, -64", "addiu $a1, $sp, 32", "addiu $a1, $sp, 32", "lhu $v1, 32($sp)", "lbu $v0, 34($sp)",
            "andi $v0, $v0, 128", "andi $v1, $v1, 49152", "sltiu $v0, $v0, 64"]
    rows += ["jal " + c for c in CALLS]
    for reg, off in (("$v0", 4), ("$v1", 8), ("$a0", 12)):
        rows += [f"lwl {reg}, {off}($s2)", f"lwr {reg}, {off + 3}($s2)"]
    for reg, off in (("$v0", 16), ("$v1", 20), ("$a0", 24)):
        rows += [f"swl {reg}, {off}($sp)", f"swr {reg}, {off + 3}($sp)"]
    rows += ["lbu $v0, 17($sp)", "andi $v0, $v0, 192", "srl $s0, $v0, 4"]
    rows += [f"addiu $s2, $s2, %lo({order} + {offset})", f"addiu $s0, $s0, %lo({order} + {offset})",
             f"sb $v0, %lo({stream} + {stamp})($at)"]
    return rows


def _mutate(rng, rows):
    if rng.random() < .12:
        rows.remove(rng.choice(rows))
    if rng.random() < .05:
        rows.append(rng.choice(["jal other", "jalr $t9"]))
    return rows


def evidence(rng):
    rows = base_rows("ord", "stm", rng.choice([12, 20]), rng.choice([5, 9]))
    rows = _mutate(rng, rows)
    rng.shuffle(rows) if rng.random() < .05 else None
    return [rows]


def applies(rng):
    rows = base_rows("ord", "stm", 12, 5)
    rows = [r.replace("49152", "(0xC000 & 0xFFFF)").replace("192", "0xC0").replace(", 128", ", 0x80") if rng.random() < .5 else r
            for r in rows]
    rows = [(" " * rng.randint(0, 2)) + r for r in rows]
    return [_mutate(rng, rows)]


def rewrite(rng):
    pool = rng.sample(POOL, 10)
    n = dict(zip(["queue", "channel", "data", "order", "stream", "base", "result", "kind", "dma", "loop"], pool))
    n["offset"] = rng.choice(["0x10", "0x1C", "12", "4U"])
    n["stamp"] = rng.choice(["0x2", "0x1FU", "7"])
    if rng.random() < .07:
        n["dma"] = n["base"]
    if rng.random() < .05:
        n["stream"] = n["order"]
    cast1, cast2 = (rng.choice(["", "(char *)"]) for _ in range(2))
    body = body_for(n, cast1, cast2)
    if rng.random() < .07:
        body = body.replace("0x40U", "0x41U")
    loc = {"sp10": "M2C_UNK", "sp14": "M2C_UNK", "sp18": "M2C_UNK", "sp20": "u16", n["kind"]: "s32", n["result"]: "u32",
           n["base"]: "void*", n["dma"]: "void*"}
    if rng.random() < .07:
        loc["extra"] = "s32"
    if rng.random() < .05:
        loc[n["kind"]] = "u32"
    name = "func_80001234"
    decls = list(DECLS) + [f"extern M2C_UNK {n['order']};", f"extern M2C_UNK {n['stream']};"]
    rng.shuffle(decls)
    if rng.random() < .07:
        decls.pop()
    if rng.random() < .04:
        decls.append("extern M2C_UNK extra;")
    sig = f"u32 {name}(s32 {n['queue']}, s32 {n['channel']}, M2C_UNK {n['data']})"
    if rng.random() < .05:
        sig = sig.replace("u32", "s32", 1)
    source = "\n".join(decls) + "\n" + sig + "\n{\n    " + body + "\n}\n"
    if rng.random() < .06:
        source += "void tail(void) { x = 1; }\n"
    end = source.rfind("}")
    if rng.random() < .05:
        end = rng.choice([-1, -2, 0, len(source) // 2])
    context = rng.choice(["", "", "", "#define bytes 1\n", "pif_lock();", "x " + n["order"]])
    rows = base_rows(n["order"], n["stream"], int(n["offset"].rstrip("U"), 0), int(n["stamp"].rstrip("U"), 0))
    rows = _mutate(rng, rows)
    if rng.random() < .04:
        name = "missing"
    return [source, name, context, loc, body, end, rows]


def _rewrite_py(source, name, context, loc, body, end, rows):
    from decomprepair.integer_repair_support import view
    from decomprepair import packet_write_stack as m
    part = view(source, name)
    return m.rewrite(part, name, context, loc, body, end, rows) if part else None


FUNCTIONS = {"packet_write_stack.rewrite": rewrite, "packet_write_stack.evidence": evidence, "packet_write_stack.applies": applies}
WRAPPERS = {"packet_write_stack.rewrite": _rewrite_py}
