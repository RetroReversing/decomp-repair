"""Generators for search_loop_field_reload (tests/module_diff.py): an m2c-style `for (;;)` table search behind a count guard, with the local-field and byte-copy decoys."""
import re


def args(rng):
    kt, p, k, c = "kt", "p", "k", "c"
    ptr = rng.choice([f"{p} = (u8 *) ((*((u8 * volatile *) (&{kt}->pairs))) + ({k} * 2));", f"{p} = (u8 *) ({kt}->pairs + ({k} * 2));",
                      f"{p} = (u8 *) ({kt}->pairs + ({k} * 4));", f"{p} = (unsigned char *) ({kt}->pairs + ({k} * 2));"])
    rec = rng.choice([f"{kt} = (T *) ((idx * 8) + kern);", f"{kt} = (T *) ((idx * 8) + other);", f"{kt} = (T *) ((idx * 4) + kern);"])
    act = rng.choice(["width -= (s8) p[1];", "width += 1;", "width -= p[1] + p[0];", "break;", "w = p[1];"])
    test = rng.choice([f"if ({p}[0] == {c}) {{ {act} }} else if ({k} < {kt}->count) {{ continue; }} break;",
                       f"if ({p}[0] == ch) {{ {act} }} else if ({k} < {kt}->count) {{ continue; }} break;",
                       f"if ({p}[0] == {c}) {{ {act} }} else if ({k} < {kt}->size) {{ continue; }} break;",
                       f"if ({p}[1] == {c}) {{ {act} }} else if ({k} < {kt}->count) {{ continue; }}"])
    k_inc = rng.choice([f"{k}++;", f"{k}++;", f"{k} ++ ;", "j++;"])
    triple = f"{rec}\n            {ptr}\n            {k_inc}\n            "
    if rng.random() < .2:
        arm = rng.choice(["off = idx * 8;", "off = 4;"])
        arm2 = arm if rng.random() < .8 else "off = 5;"
        triple = f"if (flag) {{ {arm} }} else {{ {arm2} }}\n            " + triple if rng.random() < .5 else f"if (flag) {{ {arm} }} else {{ {arm} }}\n            {rec}\n            {ptr}\n            {k_inc}\n            "
    body = f"for (;;) {{\n            {triple}{test}\n        }}"
    guard = rng.choice([f"if (count != 0) {{\n        {k} = 0;\n        {body}\n    }}", f"if (a->count != 0) {{ {k} = 0; {body} }}", f"if (count != 1) {{ {k} = 0; {body} }}"])
    outer = rng.choice([f"    if (kern != 0) {{\n    {guard}\n    }}\n", f"    {guard}\n", f"    if (kern != 0) {{\n    {guard}\n    }}\n"])
    kern_decl = rng.choice(["    kern = font->kern;\n", "    kern = font->kern;\n", "    kern = g;\n", "    kern = font->kern;\n    kern = 0;\n", ""])
    narrow = rng.choice(["    c = ch;\n", "    c = ch;\n", "    c = other;\n", ""])
    decl = rng.choice(["    u8 ch;\n", "    unsigned char ch;\n", "    s32 ch;\n"])
    post = rng.choice(["", "    use(kern);\n", "    kern = 5;\n", "    h(c);\n"])
    src = f"void f(void)\n{{\n{decl}{kern_decl}{narrow}{outer}{post}}}\n"
    if rng.random() < .05:
        src = src.replace("{\n", "{\n    goto x;\n", 1)
    return [src, rng.choice(["f"] * 19 + ["other"])]


FUNCTIONS = {"search_loop_field_reload.variants": args}
