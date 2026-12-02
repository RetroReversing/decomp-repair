"""Generators for goto_loop_invariants (tests/module_diff.py): m2c backward-goto loops with staged locals, repeated products and masked byte arguments."""


def args(rng):
    name = rng.choice(["walk"] * 14 + ["A::walk"])
    emit_decl = rng.choice(["s32 emit(s32, s32, u8, s32);"] * 4 + ["s32 emit(s32, s32, u8, u8);", "s32 emit(s32, s32, u8, int);", "s32 emit(s32, s32, u8);", "void emit(u32, u32, u32, unsigned int);"])
    label = rng.choice(["again"] * 8 + ["default", "top", "done"])
    cond = rng.choice(["handle != -1", "handle != -1", "more", "i < 3", "a ? b : c"])
    stage1 = rng.choice(["high = (u32)(value & 0xffff) >> 7;", "high = value >> 7;", "high = foo(value);", "high = *p;", "high = value;", "high = (u32)word >> 7;"])
    stage2 = rng.choice(["low = value & 0x7f;", "low = word & 0x7f;", "low = value + high;", "low = (s32)index;", ""])
    mask1 = rng.choice(["high & 0xff", "high & 255", "high & 0xFF", "(high & 0xff)", "high", "high & 7"])
    mask2 = rng.choice(["low & 0xff", "low & 0xFF", "low", "low & 0x7f"])
    call1 = f"emit(1, (u8)index, *(&gAlt + value), {mask1});"
    call2 = f"emit(0x21, (u8)index, *(&gAlt + value), {mask2});"
    if rng.random() < .15:
        call2 = call2.replace("*(&gAlt + value)", "*(&gPlain + value)")
    if rng.random() < .1:
        call1 = f"do {{ {call1} }} while (0);"
    product = rng.choice(["value = index * 0x1a0;", "value = index * 416;", "value = index*0x1a0;", "off = index * 0x1a0;"])
    later = rng.choice(["handle = *(s32 *)((char *)&gNext + index * 0x1a0);", "handle = *(s32 *)((char *)&gNext + index*0x1a0);", "handle = next(index);", "handle = index * 0x1a0;"])
    brk = rng.choice([""] * 8 + ["if (x) break;", "if (x) continue;", "switch (x) { }", "return 1;"])
    tailgoto = rng.choice([f"if ({cond}) goto {label};"] * 8 + [f"if ({cond}) goto {label}; else x = 1;", f"goto {label};", f"if ({cond}) goto elsewhere;"])
    lines = [
        f"{emit_decl}", "s32 resolve(s32);", "extern u8 gActive, gPlain, gAlt;", "extern s32 gNext, gFlags, gOwner;", "",
        f"s32 {name}(s32 handle, s32 word) {{",
        "    s32 index, result = -1;", "    u32 high; u32 low = word;", "    s32 value = word;", "    s32 off;", "    s32 more;", "",
        "    if (gActive != 0) {", "        handle = resolve(handle);", "        if (handle != result) {",
        f"            {stage1}", f"            {stage2}", f"        {label}:", "            index = handle & 0xff;", f"            {product}",
        f"            {call1}", f"            {call2}", f"            {brk}", f"            {later}", "            result = 0;", f"            {tailgoto}",
        "        }", "    done:", "        unlock();", "    }", "    return result;", "}", ""]
    src = "\n".join(lines)
    if rng.random() < .1:
        src = src.replace("u32 high;", "u32 high = word;")
    if rng.random() < .05:
        src = src.replace("    s32 value = word;\n", "    s32 value = word;\n    s32 __repair_loop_stage;\n")
    if rng.random() < .08:
        src = src.replace("high & 0xff", "(high & 0xff)")
    if rng.random() < .05:
        src = src.replace("#", "") + "\n#define X 1\n"
    return [src, name if rng.random() < .96 else "g", rng.choice(["", "extern s32 q;"])]


FUNCTIONS = {"goto_loop_invariants.variants": args}
