"""Generators for loop_else_break: `for`/`while`/`for (;;) { if (c) break; }`, m2c's `continue; break;` loops, goto loops, and shared counters."""
import random


def stmt(rng, depth=0):
    r = rng.random()
    if r < .3:
        return rng.choice(["show(arg0);", "g(i);", "h();", "p[i] = 0;", "x = y + 1;", "step();"])
    if r < .4:
        return rng.choice(["if (a()) return;", "if (c) { x = 1; }", "if (n > 3) break;", "if (n > 2) continue;", "if (c) goto done;", "other:", "break;", "continue;"])
    if r < .5 and depth < 2:
        return rng.choice([f"for (j = 0; j < 4; j++) {{ {stmt(rng, depth + 1)} }}", f"while (m) {{ m--; {stmt(rng, depth + 1)} }}",
                           f"do {{ m--; }} while (m);", "switch (x) { case 1: g(); break; default: break; }"])
    if r < .55:
        return rng.choice(["ROW88(p)", "COPY_BLOCK(a, b)", "STEP4()"])
    return rng.choice(["flag = temp < (u32) n;", "low = i & 0xFFFF;", "do { t = i & 1; } while (0);", "temp = low + 1;"])


def body(rng, ind):
    return ("\n" + ind).join(stmt(rng) for _ in range(rng.randint(1, 4)))


def loop(rng, ind="    "):
    kind = rng.choice(["for", "for", "while", "forever", "m2c", "goto", "while1", "nobrace"])
    b = body(rng, ind + "    ")
    if kind == "for":
        step = rng.choice(["i++", "i += 1", "++i", "i = i + 2", ""])
        init = rng.choice(["i = 0", "i = 0", "", "i = 0, j = 1"])
        cond = rng.choice(["i < n", "i < n", "", "(u32) i < n", "f(i;)"])
        return f"{ind}for ({init}; {cond}; {step}) {{\n{ind}    {b}\n{ind}}}"
    if kind == "while":
        return f"{ind}while ({rng.choice(['more()', 'i < n', 'a && b'])}) {{\n{ind}    {b}\n{ind}}}"
    if kind == "while1":
        return f"{ind}while (1) {{\n{ind}    if (done()) break;\n{ind}    {b}\n{ind}}}"
    if kind == "nobrace":
        return f"{ind}while (more()) step();"
    if kind == "forever":
        first = rng.choice(["if (done()) break;", "if (i >= n) { break; }", "if (c) goto done;", "if (c) { x = 1; } else { break; }", "g();"])
        # `for (init;; step)`: the step goes to the arm's foot, unless a free `continue` would skip it
        head = rng.choice(["for (;;)"] * 5 + ["for (i = 0;; p += 4)", "for (;; i++)", "for (i = 0;; i += 2)", "for (i = 0;;)"])
        return f"{ind}{head} {{\n{ind}    {first}\n{ind}    {b}\n{ind}}}" + (f"\n{ind}done:" if "goto done" in first else "")
    if kind == "m2c":
        pre = rng.choice(["", "temp = i & 0xFFFF;\n" + ind + "    ", "do { flag = temp < n; } while (0);\n" + ind + "    ", "{ g(); }\n" + ind + "    "])
        tail = rng.choice(["continue;"] * 5 + ["g();"])
        return (f"{ind}for (;;) {{\n{ind}    {pre}if (flag) {{\n{ind}        {b}\n{ind}        i += 1;\n{ind}        {tail}\n{ind}    }}\n{ind}    break;\n{ind}}}")
    lab = rng.choice(["loop_1", "loop_7"])
    pre = rng.choice(["", f"low = i & 0xFFFF;\n{ind}", f"temp = low;\n{ind}g();\n{ind}", f"if (a()) return;\n{ind}", f"other:\n{ind}"])
    return (f"{lab}:\n{ind}{pre}if (low < (u32) n) {{\n{ind}    {b}\n{ind}    goto {lab};\n{ind}}}")


def args(rng):
    parts = []
    if rng.random() < .8:
        parts.append("    i = 0;")
    if rng.random() < .2:
        parts.append("    __base_D_80001000 = D_80001000;")
    if rng.random() < .15:
        parts.append("    var_s0 = 0;")
    for _ in range(rng.randint(1, 3)):
        parts.append(loop(rng))
    if rng.random() < .15:
        c = "if (check(arg0) == 0) {\n" + loop(rng, "        ") + "\n    } else {\n" + loop(rng, "        ") + "\n    }"
        parts.insert(rng.randint(0, len(parts)), "    var_s0 = 0;\n    " + c)
    if rng.random() < .1:
        parts.append("    if (n)\n" + loop(rng, "        ").replace("{", "", 0))
    decls = "    s32 i, j, m, x, y, n;\n    u32 low, temp;\n    s32 flag, c, t;\n    s32 *p;\n    s32 *__base_D_80001000;\n    s32 var_s0;\n"
    src = f"void f(s32 arg0, s32 arg1) {{\n{decls}\n" + "\n".join(parts) + "\n}\n"
    if rng.random() < .05:
        src = src.replace("i = 0;", "asm(\"nop\"); i = 0;", 1)
    if rng.random() < .05:
        src = src.replace("repair_step", "repair_step")
    return [src, "f" if rng.random() < .97 else "g"]


FUNCTIONS = {"loop_else_break.variants": args}
