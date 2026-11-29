"""Generators for small_data_global_local (tests/module_diff.py): a function that reads a small extern global once (plain or
through a `*(T *)&G` cast) among earlier statements it may be hoisted past, with a `lui` held away from the load."""

TYPES = ["s32", "u32", "s16", "u8", "int", "f32", "Obj *", "void *", "unsigned char", "f64"]
FLAGS = [["-G8", "-mips2", "-O2"], ["-G", "8", "-O2"], ["-G4"], ["-G0"], ["-O2"], "-G8 -mips3", ["-G2"], ["-G16"]]
SYMS = ["D_800B9ECC", "D_8000949C", "gCount", "sVal"]
BEFORE = ["  obj->a = 1;", "  obj->b = 2;", "  foo(x);", "  x = y + 1;", "  if (y) {{ x = 2; }}", "  lbl:", "  s32 q;", "  s32 q = 3;", "  y = sizeof(s32);", "  CALL(1);",
          "  (*cb)(1);", "  while (x) {{ y++; }}", "  obj->c = x;", "  return;"]
READS = ["  obj->f = {s};", "  x = {s};", "  y = *({t} *)&{s};", "  x = *(s16 *)&{s} + *(s16 *)&{s};", "  foo({s}, {s});", "  {s} = 1;", "  p = &{s};",
         "  x = {s} + 1;", "  obj->f = *(u8 *)&{s};", "  obj->f = *(Obj **)&{s};", "  x = {s}.f;", "  if ({s}) {{ x = 1; }}", "  z = *(s32 *)&{s};"]


def args(rng):
    s = rng.choice(SYMS)
    ty = rng.choice(TYPES)
    lines = [rng.choice(BEFORE) for _ in range(rng.choice([0, 1, 2, 3, 6, 8]))]
    reads = [rng.choice(READS).format(s=s, t=rng.choice(["s32", "u8", "s16"])) for _ in range(rng.choice([1, 1, 1, 1, 2]))]
    lines += reads
    lines += [rng.choice(BEFORE) for _ in range(rng.choice([0, 1, 2]))]
    if rng.random() < .5:
        lines.insert(0, rng.choice(["  s32 x;", "  s32 y;", "  Obj *obj;"]))
        if rng.random() < .5:
            lines.insert(1, "  s32 temp_" + s + ";")
    decls = [f"extern {ty} {s};"] if rng.random() < .95 else []
    if rng.random() < .1:
        decls.append(f"extern {rng.choice(TYPES)} {rng.choice(SYMS)};")
    src = "\n".join(decls) + "\nvoid fn(s32 a) {\n" + "\n".join(lines).replace("{{", "{").replace("}}", "}") + "\n}\n"
    if rng.random() < .1:
        src += "void other(void) {\n  x = " + s + ";\n}\n"
    if rng.random() < .1:
        src = "#define CALL(x) foo(x)\n" + src
    if rng.random() < .1:
        src += "\n"
    asm = [f"lui $v0, %hi({s})", "addiu $a0, $a0, 1", f"lw $v1, %lo({s})($v0)"] if rng.random() < .8 else [f"lui $at, %hi({s})", f"lw $v0, %lo({s})($at)"]
    header = rng.choice(["", "", "", f"extern s32 {s};", "#define CALL(x) foo(x)"])
    return [src, rng.choice(["fn"] * 20 + ["other"]), header, "\n".join(asm) if rng.random() < .96 else "", rng.choice(FLAGS)]


FUNCTIONS = {"small_data_global_local.variants": args}
