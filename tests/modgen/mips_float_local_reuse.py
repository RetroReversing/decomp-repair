"""Generators for mips_float_local_reuse: the module tests' sources (switch-case locals, two accumulators, guarded lifetimes with gotos,
a float difference across a call with its assembly, and the clamp-lifetime function) mutated (registers, names, extra uses, address
escapes, jumps, labels, declarations) with matching or mutated assembly."""
from . import common

C = common.test_constants("mips_float_local_reuse")
K = common.test_constants("float_clamp_lifetime")
SWITCH, ACC, GUARD, ACROSS = C["SOURCE"], C["ACCUMULATORS"], C["GUARDED_LIFETIMES"], C["ACROSS_CALL"]
CLAMP = K["SOURCE"]
CLAMP_ASM = K["ASSEMBLY"]
CALL_ROWS = ["lwc1 $f2, 0x34($s1)", "mul.s $f2, $f2, $f0", "lwc1 $f0, 0x3c($s2)", "jal read_again", "sub.s $f28, $f0, $f2"]


def listing(rows):
    return "\n".join(f"/* {i * 4:06X} {0x80000000 + i * 4:08X} 00000000 */ {op}" for i, op in enumerate(rows))


EDITS = {
    "SWITCH": [("send(temp_fs3);", "send(temp_fs3 + var_fs3);"), ("send(temp_fs3);", "out = &temp_fs3;"), ("temp_fs3 = read();", "if (selector) temp_fs3 = read();"),
               ("send(temp_fs3);", "bypass: send(temp_fs3);"), ("f32 temp_fs3;", "float temp_fs3;"), ("f32 temp_fs3;", "f32 temp_fs3, other;"), ("temp_fs3_2", "temp_fs4"),
               ("temp_fs3", "var_fs3_2"), ("    f32 var_fs3;", "    f32 var_fs3;\n    f32 var_s3;"), ("break;", "return;"), ("case 1:", "case 1: x();"),
               ("send(var_fs3);", "send(var_fs3); send(var_fs3);"), ("var_fs3 = read();", "var_fs3 = read(); goto out;"), ("    }\n}", "    }\nout: nop();\n}"),
               ("f32 var_fs3;", "int var_fs3;"), ("var_fs3", "var_fs3_2"), ("temp_fs3 = read();", "temp_fs3 = var_fs3;"), ("void f(int selector) {", "void f(int selector) {\n#define X 1"),
               ("send(temp_fs3);", "p->x = temp_fs3;"), ("temp_fs3 = read();", "temp_fs3 + 1;"), ("var_fs3 = read();", "var_fs3= read ();")],
    "ACC": [("poll();", "observe(var_s5);"), ("poll();", "observe(&var_s5);"), ("poll();", "if (broken()) goto done;"), ("    emit(", "done: emit("), ("var_s5 = temp_s5_2", "if (test()) var_s5 = temp_s5_2"),
            ("temp_s6_2", "temp_s5_3"), ("f32 temp_s6_2;", "float temp_s6_2;"), ("var_s6 = temp_s6_2 + adjust();", "var_s6 = temp_s6_2;"), ("poll();", "return;"),
            ("poll();", "break;"), ("var_s5 = temp_s5_2 + adjust();", "var_s5 = adjust() + temp_s5_2;"), ("temp_s5_2 + adjust()", "temp_s5_2 + var_s5"),
            ("f32 temp_s5_2;", "f32 temp_s5_2; f32 temp_s5_2;"), ("temp_s5_2 = first();", "temp_s5_2 = first(); temp_s5_2 = 1;"), ("if (control) {", "while (control) {"),
            ("var_s5 = var_s6 = 0.0f;", "var_s5 = 0.0f; var_s6 = 0.0f;"), ("temp_s5_2", "temp_s7"), ("f32 var_s6;", "int var_s6;"), ("poll();", "x->temp_s5_2;")],
    "GUARD": [("    temp_fs3 = second();", "    if (skip()) goto send_second;\n    temp_fs3 = second();"), ("    task();\nsend_second:", "    task(); send_second:"),
              ("    f32 temp_fs3;", "    f32 temp_fs3;\n    f32 var_fs3_2;"), ("send_first", "send_second"), ("    send(var_fs3);", "    send(var_fs3);\n    var_fs3_2 = 1;"),
              ("    temp_fs3 = second();", "    switch (control) {\n    temp_fs3 = second();"), ("send_second:", "case 0: send_second:"), ("goto send_first", "goto send_second"),
              ("task();\nsend_first:", "task();\ndefault:\nsend_first:"), ("    send(temp_fs3);", "    send(temp_fs3);\n    var_fs3_2 = third();\n    send(var_fs3_2);"),
              ("if (control) goto send_second;", "if (control) goto send_second; goto send_second;"), ("float", "f32"), ("send_second:\n", "send_second:: \n"), ("    f32 temp_fs3;", "    f32 temp_fs3;\n    f32 temp_fs3_2;")],
    "ACROSS": [("0x34", "0x38"), ("0x3C", "0x40"), ("send(temp_fs4);", "send(temp_fs4 + temp_fs1);"), ("send(temp_fs1);", "hold(&temp_fs1);"), ("1024.0f", "2.0f"), (" - (", " + ("),
              ("*((f32 *) (output + 0x34)) * 1024.0f", "*((f32 *) (output + 0x34))"), ("0x34", "0x034"), ("0x3C", "0x3c"), ("result = read_again(mode);", "result = other(mode);"),
              ("temp_fs4 =", "temp_fs4 ="), ("temp_fs4", "temp_fs5"), ("temp_fs1", "temp_fs2"), ("f32 temp_fs1;", "int temp_fs1;"), ("0x34", "0x3C"), ("else {", "else { x();")],
    "CLAMP": [("return value * x;", "consume(&value);"), ("return value * x;", "goto join;"), ("    return value;", "join: return value;"), ("value = x / y;", "value = x * y;"),
              ("-1.0f", "-2.0f"), ("else if", "if"), ("value > 1.0f", "value > 2.0f"), ("float value, rest;", "float value, rest; volatile float z;"), ("float value, rest;", "double value, rest;"),
              ("value * x", "value * value"), ("value = x / y;", "value = value / y;"), ("if (enabled) {", "if (enabled) { bar(); "), ("    value = x + y;", "    value = x + y;\n    other(value);"),
              ("float value", "f32 value"), ("value", "val"), ("return value;", "return value * rest;"), ("value = x + y;", "x = value;"), ("return value * x;", "p->f = value; return x;"),
              ("= x / y", "= (x / y)"), ("-1.0f) value", "-1.0f)  value")],
}
ROW_EDITS = [
    lambda r: r[:-1], lambda r: [x.replace("0x34", "0x38") for x in r], lambda r: [x.replace("jal read_again", "jal other") for x in r], lambda r: [x.replace("$f28", "$f0") for x in r],
    lambda r: [x.replace("mul.s", "add.s") for x in r], lambda r: [x.replace("0x3c", "08") for x in r], lambda r: [x.replace("0x34", "0X34") for x in r], lambda r: r[1:],
    lambda r: [x.replace("$f28", "$f20") for x in r], lambda r: [x.replace("$f28", "$f22") for x in r], lambda r: ["nop"] * 12 + r, lambda r: r + r,
    lambda r: [x.replace("0x34", "52") for x in r], lambda r: [x.replace("lwc1 $f2, 0x34($s1)", "lwc1 $f2, 0x3c($s1)") for x in r],
]


def pick(rng):
    k = rng.choice(["SWITCH", "SWITCH", "ACC", "ACC", "GUARD", "GUARD", "ACROSS", "ACROSS", "CLAMP", "CLAMP"])
    src = {"SWITCH": SWITCH, "ACC": ACC, "GUARD": GUARD, "ACROSS": ACROSS, "CLAMP": CLAMP}[k]
    src = common.mutate(rng, src, EDITS[k], rounds=(0, 0, 1, 1, 2))
    if rng.random() < .02:
        src = src.replace("}", "", 1)
    name = {"ACROSS": "match"}.get(k, "f")
    if k == "ACROSS":
        rows = list(CALL_ROWS)
        for _ in range(rng.choice((0, 0, 0, 1, 2))):
            rows = rng.choice(ROW_EDITS)(rows)
        asm = listing(rows) if rng.random() < .93 else "\n".join(rows)
    elif k == "CLAMP":
        asm = rng.choice([CLAMP_ASM, CLAMP_ASM, CLAMP_ASM, "mul.s $f4, $f2, $f0", "div.s $f4, $f2, $f0", "div.s $f4\nc.lt.s $f2", ""])
    else:
        asm = rng.choice(["", "", "", CLAMP_ASM, listing(CALL_ROWS)])
    return src, (name if rng.random() < .96 else "g"), asm


def variants_args(rng):
    src, name, asm = pick(rng)
    return [src, name] if asm == "" and rng.random() < .5 else [src, name, asm]


def clamp_args(rng):
    src, name, asm = pick(rng)
    return [src, name, asm]


FUNCTIONS = {"mips_float_local_reuse.variants": variants_args, "mips_float_local_reuse.clamp_lifetimes": clamp_args}
