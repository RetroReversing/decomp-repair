"""Generators for wide_return_prototype: `long long f(s32);` prototypes with calls kept in declared variables of several types, dropped, or in expressions."""
NAME = "func_80001234"
PROTOS = ["volatile long long {f}(s32);", "extern s64 {f}(void);", "unsigned long long {f}(s32 a, s32 b);", "long  long {f}();", "u64 {f}(s32);",
          "extern volatile s64 {f}(s32);", "s32 {f}(s32);", "signed long long {f}(void);", "  long long {f}(s32)  ;"]
VARTYPES = ["u32", "s32", "s16", "u8", "s64", "f32", "double", "unsigned int", "u16", "long long", "int", "void *", "register s32", "unsigned  char"]
CALLS = ["{v} = {f}(1);", "{f}(2);", "x = {f}(3) + 1;", "{v} = (u32) {f}(4);", "if ({f}(5)) {{ }}", "{v} = (s64) {f}(6);", "bar({f}(7));", "other({v}, 1);", "{v} = {f}2(8);",
         "g.{f}(9);", "{{ {f}(1); }}", "{v} = *{f}(1);"]


def variants(rng):
    fs = rng.sample(["func_80082", "getInput", "read_pad"], 2)
    protos = [rng.choice(PROTOS).format(f=f) + "\n" for f in fs]
    v = ["a", "b", "temp_v0"]
    decls = []
    for n in v:
        if rng.random() < .9:
            decls.append(f"    {rng.choice(VARTYPES)} {n};\n")
    lines = []
    for _ in range(rng.randint(1, 5)):
        lines.append("    " + rng.choice(CALLS).format(f=rng.choice(fs), v=rng.choice(v)) + "\n")
    glob = f"u32 g_{rng.choice(v)};\n" if rng.random() < .3 else ""
    head = rng.choice(["void %s(void) {", "s32 %s(s32 x)\n{"]) % NAME
    return [glob + "".join(protos) + head + "\n" + "".join(decls) + "".join(lines) + "}\n", NAME if rng.random() < .96 else "other"]


FUNCTIONS = {"wide_return_prototype.variants": variants}
