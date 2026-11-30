"""Generators for strided_table_loop (tests/module_diff.py): m2c loops over tables with explicit induction variables
(the sources of tests/test_strided_table_loop.py with random symbols, widths, steps and spoilers), with the target's assembly."""
import sys
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from common import mutate  # noqa: E402

KINDS = ["s16", "u16", "s16", "u16", "u8", "s32", "u32", "s8", "f32"]
ADDR = ["D_80100004", "D_80100006", "D_80100008", "D_80100000", "D_80100002", "D_80100003", "D_80100106", "D_8010000C", "sName"]


def lines(*xs):
    return "\n".join(xs) + "\n"


def sym_asm(rng, sym, reg="$s4", saved=False, op="sh"):
    if saved or rng.random() < .15:
        return lines(f"lui $s7, %hi({sym})", f"addiu $s7, $s7, %lo({sym})", f"addu $v0, {reg}, $s7", f"{op} $v0, 0($v0)")
    return lines(f"lui $at, %hi({sym})", rng.choice([f"addu $at, $at, {reg}"] * 5 + [f"sll $at, $at, 1"]), f"{op} $v0, %lo({sym})($at)")


def half_source(rng):
    syms = rng.sample(ADDR[:6], rng.randint(2, 3))
    kind = rng.choice(KINDS)
    step = rng.choice([8, 8, 8, 2, 6, 0x10, "0x8"])
    ext = [f"extern {kind} {s}{rng.choice(['', '', '[]'])};" for s in syms]
    if rng.random() < .3:
        ext.append(f"extern {rng.choice(KINDS)} {rng.choice(ADDR)};")
    body = []
    for i, s in enumerate(syms):
        form = rng.choice(["*((&%s) + off) = %d;", "*((&%s) + off) = %d;", "*(off + (&%s)) = %d;", "x = *(%s + off);", "*(((s16 *) (((s8 *) (&%s)) + off))) = %d;",
                           "*(%s + off) = %d;", "x = *(off + %s);"])
        body.append("    " + (form % (s, i + 1) if form.count("%") == 2 else form % s))
    helper = ""
    if rng.random() < .15:
        helper = f"inline static {kind} *at(long arg0)\n{{\n  return (&{syms[0]}) + arg0;\n}}\n\n"
        body.append("    *at(off) = 3;")
    return f"{lines(*ext)}{helper}void f(void)\n{{\n  s32 off;\n  s32 i;\n  off = 0;\n  i = 0;\n  do\n  {{\n" + "\n".join(body) + f"\n    off += {step};\n    i++;\n  }}\n  while (i < 4);\n}}\n", syms, step


def half_asm(rng, syms, step):
    out = ""
    for s in syms:
        out += sym_asm(rng, s, op=rng.choice(["sh", "sh", "lhu", "sb", "lbu", "lw"]))
    out += rng.choice([f"addiu $s4, $s4, 0x{step:x}" if isinstance(step, int) else "addiu $s4, $s4, 0x8", f"addiu $s4, $s4, {step}", "addiu $s4, $s4, 0x8"]) + "\n"
    if rng.random() < .3:
        out = "/* 0 80000000 3C018010 */ " + out.replace("\n", " */\n/* 4 */ ", 1)
    return out


def args_offset(rng):
    src, syms, step = half_source(rng)
    return [src, rng.choice(["f"] * 12 + ["g"]), rng.choice(["mips"] * 15 + ["arm"]), half_asm(rng, syms, step)]


def record_source(rng):
    kind = rng.choice(["s16", "u16", "u8"])
    n = rng.randint(2, 3)
    if kind == "u8":
        base = rng.choice([0x80100002, 0x80100000])
        syms = [f"D_{base + i:08X}" for i in range(n)]
        body = [f"    x{i} = *({s} + off);" for i, s in enumerate(syms)]
        ext = [f"extern u8 {s}[];" for s in syms]
        if rng.random() < .6:
            ext.insert(0, f"extern u16 D_{base - 2:08X};")
        asm = lines(*[f"lbu $v0, %lo({s})($v0)" for s in syms])
    else:
        syms = [f"D_{0x80100004 + 2 * i:08X}" for i in range(n)]
        body = [f"    *(((s16 *) (((s8 *) (&{s})) + off))) = {i};" for i, s in enumerate(syms)]
        ext = [f"extern {kind} {s};" for s in syms]
        asm = lines(*[f"sh $v0, %lo({s})($at)" for s in syms])
    if rng.random() < .15:
        asm = asm.replace(f"%lo({syms[-1]})", "%lo(D_8010FFFF)")
    if rng.random() < .1:
        asm = "nop\n"
    src = f"{lines(*ext)}void f(void)\n{{\n  s32 off;\n  s32 i;\n  off = 0;\n  i = 0;\n  do\n  {{\n" + "\n".join(body) + "\n    off += 6;\n    i++;\n  }\n  while (i < 4);\n}\n"
    return [src, "f", "mips", asm]


JOIN_SOURCE = '''void f(void)
{
  s32 i;
  u16 *p;
  i = 0;
  p = &table;
  do
  {
    if (a != 0)
    {
      if (b == 0)
      {
        if (c & 2)
        {
          first(i);
          p += 4;
        }
        else
        {
          goto block_9;
        }
      }
      else
      {
        do
        {
          if (d)
          {
            second(i);
            goto block_9;
          }
        }
        while (0);
        e = 1;
        p += 4;
      }
    }
    else
    {
      block_9:
      p += 4;
    }
    i++;
  }
  while (i < 4);
}
'''

JOIN_EDITS = [("p += 4;\n        }\n        else\n        {\n          goto block_9;", "p += 4;\n        }\n        else\n        {\n          other();"),
              ("goto block_9;\n          }", "k = 1;\n          }"), ("while (i < 4)", "while (0)"), ("while (i < 4)", "while (i < 8)"),
              ("block_9", "block_7"), ("p += 4;", "p += 010;"), ("p += 4;", "p += 0x4;"), ("i++;", "i++;\n    continue;"),
              ("      block_9:\n      p += 4;", "      block_9:\n      p += 4;\n      q = 1;"), ("e = 1;", "while (z) { w(); }"),
              ("e = 1;", "e = 1;\n        goto block_9;"), ("else\n    {\n      block_9", "else if (x)\n    {\n      y();\n    }\n    else\n    {\n      block_9"),
              ("  do\n  {\n    if (a", "  do\n  {\n    h = 1;\n    if (a"), ("i++;\n  }", "i++;\n  }\n  k();"), ("{\n    if (a != 0)", "{\n  // c\n    if (a != 0)"),
              ("(c & 2)", "(c & 2) /* x */"), ("p += 4;\n        }\n      }", "p += 4;\n        }\n      }\n      x();"), ("(a != 0)", "(a != 0 && f(1,2))")]


def args_join(rng):
    src = mutate(rng, JOIN_SOURCE, JOIN_EDITS, rounds=(0, 0, 1, 1, 2, 3))
    if rng.random() < .05:
        src = src[:rng.randint(0, len(src))]
    return [src, "f", rng.choice(["mips"] * 20 + ["arm"]), ""]


def args_sign(rng):
    x = rng.choice(["t", "val", "x1"])
    cond = rng.choice([f"{x} & 0x8000", f"({x} & 0x8000)", f"{x} & 32768", f"{x} & 0x4000", f"{x}&0x8000"])
    src = f"void f(void)\n{{\n  s32 {x};\n  if ({cond})\n  {{\n    g();\n  }}\n}}\n"
    asm = rng.choice(["sll $v0, $v1, 16\nbgez $v0, .L1\nnop\n", "sll $v0, $v1, 0x10\nbltz $v0, .L1\n", "sll $v0, $v1, 16\n  bgez $a0, .L1\n", "andi $v0, $v1, 0x8000\nbeqz $v0, .L1\n", "sll $v0, $v1, 16\nbgez $v0, .L2"])
    return [src, rng.choice(["f"] * 10 + ["g"]), rng.choice(["mips"] * 10 + ["arm"]), asm]


def args_repeated(rng):
    t = rng.choice(["t", "val"])
    load = rng.choice(["*(p + 1)", "*r", "p->x", "*(q + k)", "f(1)", "(*(p)", "a * b"])
    cast = rng.choice(["(u16) ", "(u16) ", "", "(s8)", "(u32) "])
    use = rng.choice([f"*q = ((*r) ^ {t}) & {t};", f"*q = {t} + {t};", f"*q = {t};", f"*q = {t} & 1 + {t};", f"*q = {t} ^ {t}; h(&{t});", f"{t} += 1; *q = {t} + {t};", f"*q = x{t} & {t} & {t};", f"*q = {t}++ + {t};", f"*q = (&{t}) + {t};", f"*q = {t} == {t};"])
    after = rng.choice(["", f"  {t} = 5;\n", f"  z = {t};\n", f"  {t} = 5;\n  z = {t};\n", f"  {t}= 1;\n"])
    src = f"void f(void)\n{{\n  u16 {t};\n  {t} = {cast}({load});\n  {use}\n{after}}}\n"
    return [src, rng.choice(["f"] * 10 + ["g"]), rng.choice(["mips"] * 10 + ["arm"]), ""]


def args_base(rng):
    sym = rng.choice(["D_80100010", "sTable", "D_80100014"])
    kind = rng.choice(["u16", "u16", "s32", "u8"])
    n = rng.choice([2, 2, 3, 1])
    form = rng.choice(["*((u16 *) (((s8 *) (&%s)) + off))", "*((u16 *) (((s8 *) %s) + off))", "*((u16 *) (((s8 *) (%s)) + off))", "*((s16 *) (((u8 *) &%s) + off))"])
    ref = form % sym
    pre = rng.choice(["", "", "  x = 1;\n"])
    body = "\n".join(f"    {v} = {ref};" for v in "abc"[:n])
    arr = rng.choice(["", "", "[]"])
    other = rng.choice(["", "extern u16 D_80100010;\n"]) if arr else ""
    src = f"extern {kind} {sym}{arr};\n{other}void f(void)\n{{\n  s32 i;\n  s32 off;\n  i = 0;\n  off = 0;\n{pre}  do\n  {{\n{body}\n    off += 2;\n    i++;\n  }}\n  while (i < 4);\n}}\n"
    if rng.random() < .08:
        src = src.replace("do\n", "x = 1;\n  do\n", 1).replace(f"extern {kind} {sym}{arr};", f"extern {kind} {sym}{arr};\nvoid decomp_base_{sym}(void);") if rng.random() < .5 else src.replace("  do\n", "  {\n", 1)
    reg = rng.choice(["$s7", "$s7", "$v1"])
    first = rng.choice(["$s1", "$s1", "$s7"])
    second = "$s7" if first != "$s7" else "$s1"
    if rng.random() < .5:
        add = f"addu $v0, {first}, {reg}"
    else:
        add = f"addu $v0, {reg}, {first}"
    asm = lines(f"lui {reg}, %hi({sym})", f"addiu {reg}, {reg}, %lo({sym})", ".L1:", add, "lhu $v0, 0($v0)", f"addiu {first if rng.random() < .85 else '$s2'}, {first}, 2")
    return [src, "f", rng.choice(["mips"] * 15 + ["arm"]), asm]


def args_order(rng):
    names = ["a", "b", "i", "c"]
    n = rng.choice([3, 4, 5, 5])
    stmts = ["p = &D_80100020;", "a = 0;", "q = &other;", "b = 0;", "i = 0;", "c = 0;"]
    stmts = stmts[:n]
    rng.shuffle(stmts)
    if rng.random() < .1:
        stmts[0] = "p = " + rng.choice(["x", "0x10"]) + ";"
    pre = rng.choice(["  call(&other);\n", "", "  call();\n"])
    mid = "\n".join("  " + s for s in stmts)
    decl = "  s32 a;\n  s32 b;\n  s32 i;\n  s32 c;\n  u16 *p;\n  u16 *q;\n"
    cond = rng.choice(["i < 4", "i < 4", "a < 8", "x != 0"])
    src = f"void f(void)\n{{\n{decl}{pre}{mid}\n  do\n  {{\n    a += 8;\n    b += 2;\n    c += 4;\n    i++;\n  }}\n  while ({cond});\n}}\n"
    init = []
    pieces = [("zero", "$s5"), ("sym", "$s6"), ("zero", "$s4"), ("copy", "$s2"), ("zero", "$s1")]
    pieces = pieces[:rng.choice([3, 4, 5, 5])]
    for kind, reg in pieces:
        if kind == "zero":
            init.append(rng.choice([f"addu {reg}, $zero, $zero", f"move {reg}, $zero", f"or {reg}, $zero, $zero"]))
        elif kind == "sym":
            init += [f"lui {reg}, %hi(D_80100020)", f"addiu {reg}, {reg}, %lo(D_80100020)"]
        else:
            init.append(rng.choice([f"addu {reg}, $s0, $zero", f"move {reg}, $s0"]))
    if rng.random() < .1:
        init.insert(rng.randint(0, len(init)), "sw $v0, 0($sp)")
    head = rng.choice(["jal call\nnop\n", "jal call\nnop\n", "", "jal call\nnop\njal other\nnop\n"])
    tail = rng.choice([".L1:\nlw $v0, 0($s6)\naddiu $s4, $s4, 8\naddiu $s1, $s1, 2\naddiu $s5, $s5, 1\nslti $v0, $s5, 4\nbnez $v0, .L1\nnop\n"] * 4 + [".L1:\nnop\nbeq $v0, $zero, .L1\n", "lw $v0, 0($s6)\nbnez $v0, .L9\n"])
    asm = head + "\n".join(init) + "\n" + tail
    if rng.random() < .4:
        asm = asm.replace(".L1:\n", ".L1:\n", 1)
    return [src, rng.choice(["f"] * 12 + ["g"]), rng.choice(["mips"] * 15 + ["arm"]), asm]


def args_narrow(rng):
    syms = rng.sample(["D_80100030", "D_80100034", "D_80100038", "sVal"], rng.randint(1, 3))
    ext = "".join(f"extern {rng.choice(['s32', 's32', 'u32', 'f32', 's16', 's32'])} {s}{rng.choice(['', '', '[]', '[4]'])};\n" for s in syms)
    body = ""
    asm = ""
    for s in syms:
        body += rng.choice([f"  a = *((s32 *) (((s8 *) (&{s})) + off));\n", f"  b = {s};\n", f"  c = {s} + 1;\n", f"  {s} = 3;\n", "  z = 1;\n"])
        base = rng.choice(["$v0", "$v0", "$s3", "$a0"])
        op = rng.choice(["lhu", "lw", "lhu", "lbu", "sh", "sb", "lb", "lh", "sw"])
        if rng.random() < .5:
            asm += lines(f"lui {base}, %hi({s})", f"addu {base}, {base}, $s1", f"{op} $v1, %lo({s})({base})")
        elif rng.random() < .6:
            asm += lines(f"lui {base}, %hi({s})", f"{op} $v1, %lo({s})({base})")
        else:
            asm += lines(f"lui {base}, %hi({s})", f"{op} $v1, 0({base})")
        if rng.random() < .2:
            asm += f"{rng.choice(['lw', 'lhu'])} $v1, %lo({rng.choice(syms)})($v0)\n"
    src = f"{ext}void f(void)\n{{\n{body}}}\n"
    return [src, "f", rng.choice(["mips"] * 15 + ["arm"]), asm]


def args_result(rng):
    counter = rng.choice(["i", "k"])
    use = rng.choice(["", "", "  use(i);\n", f"  {counter} = 0;\n"])
    cases = ""
    for n in range(rng.randint(1, 3)):
        v = rng.choice(["i", "i", "i", "w"])
        g = rng.choice(["result", "result", "other_g", "res2"])
        cases += f"    case {n}:\n      {v} = call{n}({n});\n      {g} = {v};\n      break;\n"
    src = f"extern s32 result;\nextern s32 res2;\nvoid f(void)\n{{\n  s32 i;\n  do\n  {{\n    {counter} += {rng.choice([2, 4, '0x10', 3])};\n  }}\n  while (i < 4);\n  switch (x)\n  {{\n{cases}  }}\n{use}}}\n"
    return [src, rng.choice(["f"] * 10 + ["g"]), rng.choice(["mips"] * 10 + ["arm"]), ""]


def record_chain(rng):
    """The record family's input: the byte-offset family's own output."""
    from decomprepair import strided_table_loop as m
    for _ in range(8):
        src, syms, step = half_source(rng)
        asm = half_asm(rng, syms, step)
        made = m.byte_offset_variants(src, "f", "mips", asm)
        if made:
            return [made[0][1], "f", "mips", asm + rng.choice(["", f"lhu $v0, %lo({syms[0]})($v1)\n"])]
    return record_source(rng)


def args_record(rng):
    return record_chain(rng) if rng.random() < .5 else record_source(rng)


FUNCTIONS = {
    "strided_table_loop.byte_offset_variants": args_offset,
    "strided_table_loop.record_field_variants": args_record,
    "strided_table_loop.join_increment_variants": args_join,
    "strided_table_loop.sign_test_variants": args_sign,
    "strided_table_loop.repeated_load_variants": args_repeated,
    "strided_table_loop.loop_base_pointer_variants": args_base,
    "strided_table_loop.loop_init_order_variants": args_order,
    "strided_table_loop.narrow_symbol_variants": args_narrow,
    "strided_table_loop.call_result_direct_variants": args_result,
}
