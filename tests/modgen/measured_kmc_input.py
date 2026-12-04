"""Generators for measured_kmc_input.variants: the four measured shapes (three-byte input cursor with its byte or float tail, narrow forwarded
call argument, indexed callback record, mask word inputs) as measured rows plus m2c C, mutated. `resolve` travels as [name, value] rows;
the Python stand-in is `dict(table).get`."""
import random

from decomprepair import measured_kmc_input as module

from . import common

IDS = ["a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "x", "y", "z", "obj", "src", "val", "rec", "ptr"]


def pick(rng, n):
    pool = IDS[:]
    rng.shuffle(pool)
    return pool[:n]


def num(rng, v):
    return rng.choice([str(v), hex(v)])


def rows_of(lines, changed):
    """lines: target lines; `changed` maps a line index to (left, right) replacing it with a marked row; ('', x) rows are extras."""
    rows = []
    for i, line in enumerate(lines):
        if i in changed:
            rows.append(["i", *changed[i]])
        else:
            rows.append([" ", line, line])
    return rows


def cursor(rng):
    first, second, third = rng.choice([(0, 1, 2), (4, 5, 6), (0x10, 0x11, 0x12)])
    flt = rng.random() < .5
    neg = rng.random() < .4
    obj, inp, loc, scale = pick(rng, 4)
    lines = ["lbu $v0, ($a1)", "addiu $a1, $a1, 1", f"sb $v0, {first}($a0)", "lbu $v0, ($a1)", "addiu $a1, $a1, 1", f"sb $v0, {second}($a0)", "lbu $v0, ($a1)"]
    if flt:
        lines += [f"lui $at, %hi({scale})", f"ldc1 $f2, %lo({scale})($at)", "mtc1 $v0, $f0", "nop", "cvt.s.w $f0, $f0"] + (["neg.s $f0, $f0"] if neg else []) + [
            "cvt.d.s $f0, $f0", "mul.d $f0, $f0, $f2", "addiu $v0, $a1, 1", "cvt.s.d $f0, $f0", "jr $ra", f"swc1 $f0, {third}($a0)"]
        tail = f"M2C_FIELD({obj}, f32 *, {num(rng, third)}) = (f32) ((f64) {'-' if neg else ''}(f32) M2C_FIELD({loc}, u8 *, 1) * {scale});"
        ret_at = 2 + 7 + 3 + len(lines) - len(lines)
    else:
        lines += [f"sb $v0, {third}($a0)", "jr $ra", "addiu $v0, $a1, 1"]
        tail = f"M2C_FIELD({obj}, u8 *, {num(rng, third)}) = (u8) M2C_FIELD({loc}, u8 *, 1);"
    changed = {1: ("addiu $a1, $a1, 1", ""), lines.index("addiu $v0, $a1, 1"): ("addiu $v0, $a1, 1", "addiu $v0, $a1, 3")}
    rows = rows_of(lines, changed)
    body = (f"void *{loc}; {loc} = {inp} + 1; M2C_FIELD({obj}, u8 *, {num(rng, first)}) = (u8) M2C_FIELD({inp}, u8 *, 0); "
            f"M2C_FIELD({obj}, u8 *, {num(rng, second)}) = (u8) M2C_FIELD({inp}, u8 *, 1); {tail} return {loc} + 1 + 1;")
    src = f"void *f(void *{obj}, void *{inp}) {{\n    {body}\n}}\n"
    return src, "f", "", rows, None


def wrapper(rng):
    get, draw = rng.choice([("get_ctx", "draw")]), None
    get, draw = "get_ctx", "draw_it"
    field = rng.choice([16, 20, 0x18])
    names = pick(rng, 14)
    cur, ctx, word = names[0], names[1], rng.choice([5, 0x20])
    a = names[2:11]
    lines = ["move $s0, $a0"] + [rng.choice(["sw $ra, 20($sp)", "move $s1, $a1", "sw $s2, 16($sp)", "move $s3, $a2"]) for _ in range(rng.randint(5, 7))]
    lines += [f"jal {get}", "move $s6, $a3", f"lw $a1, {field}($v0)", "move $a0, $s0", "move $a2, $fp", "andi $a3, $s6, 255", "addiu $v1, $a1, 8"]
    lines += [rng.choice(["sw $v1, 0($v0)", "addiu $at, $zero, -1", "sw $at, 4($a1)", "lw $t0, 8($sp)"]) for _ in range(rng.randint(5, 14))]
    lines += [f"jal {draw}", "sw $s5, 32($sp)"]
    changed = {0: ("move $s0, $a0", "move $s5, $a0"), lines.index("move $s6, $a3"): ("move $s6, $a3", "move $fp, $a3")}
    rows = rows_of(lines, changed)
    body = (f"void *{cur}; void *{ctx}; {ctx} = {get}(); {cur} = M2C_FIELD({ctx}, void **, {num(rng, field)}); M2C_FIELD({ctx}, void **, {num(rng, field)}) = (void *) ({cur} + 8); "
            f"M2C_FIELD({cur}, s32 *, 0) = {num(rng, word)}; M2C_FIELD({cur}, s32 *, 4) = -1; {draw}({a[0]}, {a[1]}, {a[2]}, {a[3]} & 0xFF, (s32) {a[4]}, (s32) {a[5]}, (s32) {a[6]}, (s32) {a[7]}, (s32) {a[8]});")
    src = f"void *{get}();\nvoid f(s32 {a[0]}, M2C_UNK {a[1]}, M2C_UNK {a[2]}, s32 {a[3]}, u8 {a[4]}, u8 {a[5]}, u8 {a[6]}, u8 {a[7]}, u8 {a[8]}) {{\n    {body}\n}}\n"
    return src, "f", "", rows, None


def record(rng):
    prepare, rec, arg, first, second, owner, table = "prep", "rec_root", "idx", "cb_one", "cb_two", "owner_tab", "tab"
    index, left, right, copied, byte, backup = rng.choice([(0, 4, 8, 12, 16, 20), (1, 8, 12, 2, 5, 3)])
    address = rng.choice([8, 0x10])
    lines = [f"jal {prepare}", "move $s0, $a0", f"lui $v1, %hi({rec})", f"lw $v1, %lo({rec})($v1)", f"sb $s0, {index}($v1)", f"lui $a0, %hi({table})", f"lw $a0, %lo({table})($a0)",
             f"lui $v0, %hi({first})", f"addiu $v0, $v0, %lo({first})", f"sw $v0, {left}($v1)", f"lui $v0, %hi({second})", f"addiu $v0, $v0, %lo({second})", f"sw $v0, {right}($v1)",
             f"lui $v1, %hi({rec})", f"lw $v1, %lo({rec})($v1)", "addu $a0, $a0, $s0", f"lbu $v0, {byte}($a0)", f"sb $v0, {copied}($v1)", f"lui $v1, %hi({rec})", f"lw $v1, %lo({rec})($v1)",
             f"lbu $a0, {index}($v1)", "move $v0, $zero", f"sb $a0, {backup}($v1)"]
    rows = rows_of(lines, {})
    rows.insert(1, ["i", "", "andi $s0, $s0, 255"])
    body = (f"{prepare}(); M2C_FIELD({rec}, u8 *, {num(rng, index)}) = {arg}; M2C_FIELD({rec}, M2C_UNK **, {num(rng, left)}) = &{first}; M2C_FIELD({rec}, M2C_UNK **, {num(rng, right)}) = &{second}; "
            f"M2C_FIELD({rec}, u8 *, {num(rng, copied)}) = (u8) M2C_FIELD((M2C_FIELD(&{owner}, s32 *, {num(rng, address)}) + {arg}), u8 *, {num(rng, byte)}); "
            f"M2C_FIELD({rec}, u8 *, {num(rng, backup)}) = (u8) M2C_FIELD({rec}, u8 *, {num(rng, index)}); return 0;")
    pre = rng.choice(["", "extern char *tab;\n", "char tab[4];\n"])
    src = f"extern void *{rec};\n{pre}s32 f(u8 {arg}) {{\n    {body}\n}}\n"
    resolve = rng.choice([[[owner, 0x80100000], [table, 0x80100000 + address]], [[owner, 0x80100000], [table, 0x80100000 + address + 4]], [[owner, 1]], []])
    return src, "f", "", rows, resolve


def mask(rng):
    glob = "g_tab"
    first, second, guard, f1, f2, f3 = rng.choice([(8, 12, 16, 20, 24, 28), (4, 8, 12, 16, 20, 24)])
    call = "do_it"
    lines = [f"lui $v1, %hi({glob})", f"lw $v1, %lo({glob})($v1)", "andi $a0, $a0, 255", "sll $v0, $a0, 3", "subu $v0, $v0, $a0", "sll $v0, $v0, 3", "sw $ra, 20($sp)", "addu $a3, $v1, $v0",
             f"lw $v0, {first}($a3)", "move $a2, $a1", f"lw $v1, {second}($a3)", "and $v0, $a2, $v0", "and $v1, $a2, $v1", "beqz $v1, 12", "sltu $a1, $zero, $v0",
             f"lw $v0, {guard}($a3)", "and $v0, $a2, $v0"] + ["nop"] * rng.randint(0, 3) + ["move $v1, $a3"] + ["nop"] * rng.randint(0, 3) + [
            f"lw $v0, {f1}($v1)"] + ["nop"] * rng.randint(1, 4) + [f"lw $v0, {f2}($v1)"] + ["nop"] * rng.randint(1, 4) + [f"lw $v0, {f3}($v1)", "nop", f"jal {call}", "nop"]
    rows = rows_of(lines, {lines.index("move $v1, $a3"): ("move $v1, $a3", "")})
    index, bits, entry, slot, pressed = pick(rng, 5)
    fields = [second] + [rng.choice([16, 20, 24, 28, 32]) for _ in range(7)] + [guard, f1, f2, f3, rng.choice([36, 40])]
    arms = " ".join(f"if ({pressed} & M2C_FIELD({entry}, s32 *, {num(rng, fl)})) {{ {bits} |= {1 << i}; }}" for i, fl in enumerate(fields))
    body = (f"s32 {index}; s32 {bits}; void *{entry}; {index} = {slot} & 0xFF; {entry} = (void *)({glob}); {entry} = (void *)((char *){entry} + (s32)(({index} * {rng.choice([56, 56, 56, 57])}))); "
            f"{bits} = ({pressed} & M2C_FIELD({entry}, s32 *, {num(rng, first)})) != 0; {arms} {call}({index}, {bits}, {pressed}, {entry});")
    src = f"void f(s32 {slot}, s32 {pressed}) {{\n    {body}\n}}\n"
    return src, "f", "", rows, None


EDITS = [("M2C_FIELD", "FIELD"), ("u8 *, 1", "u8 *, 2"), (" = 0;", " = 1;"), ("void *", "s32 "), ("return", "return 1 +"), ("(f32)", "(f64)"), ("& 0xFF", "& 0xFE"), ("f(", "f2(")]
ROW_EDITS = [("$a1", "$a2"), ("$v0", "$v1"), ("addiu", "addu"), ("jal", "j"), ("nop", "sll $zero, $zero, 0"), ("lw", "lh"), ("move", "or")]


def args(rng):
    src, name, header, rows, resolve = rng.choice([cursor, cursor, wrapper, record, mask])(rng)
    src = common.mutate(rng, src, EDITS, (0, 0, 0, 0, 1))
    rows = [list(r) for r in rows]
    for _ in range(rng.choice([0, 0, 0, 1])):
        r = rng.choice(rows)
        k = rng.choice([1, 2])
        pairs = [(a, b) for a, b in ROW_EDITS if a in r[k]]
        if pairs:
            r[k] = common.mutate(rng, r[k], pairs, (1,))
    if rng.random() < .1:
        header = rng.choice(["void f(void);", "int get_ctx;", "extern char *tab;"])
    return [src, name if rng.random() > .03 else "g", header, rows, resolve]


FUNCTIONS = {"measured_kmc_input.variants": args}


def _variants_py(source, name, header, rows, resolve):
    table = None if resolve is None else dict((n, v) for n, v in resolve)
    return module.variants(source, name, header, [tuple(r) for r in rows], None if table is None else table.get)


WRAPPERS = {"measured_kmc_input.variants": _variants_py}
