"""Generators for call_arg_late_update (tests/module_diff.py): the module's own sources (staged call arguments, a strip drawer)
mutated."""
from modgen.common import mutate, test_constants

C = test_constants("call_arg_late_update")
SOURCE, STRIPS = C["SOURCE"], C["STRIPS"]
EDITS = [("emit(table[index], temp);\n  }\n  while", "emit(table[count], temp);\n  }\n  while"),
         ("  emit(table[index], temp);\n  temp = bump();", "  emit(table[index], temp);\n  count = temp;\n  temp = bump();"),
         ("    y0 = y;\n    y += step * rows;\n", "    y0 = y;\n    rows += 1;\n    y += step * rows;\n"),
         ("    y += step * rows;\n", "    y += step * rows;\n    y += 1;\n"), ("y += step * rows;", "++y;"), ("y += step * rows;", "y <<= rows - 1;"),
         ("y += step * rows;", "y -= step;"), ("y += step * rows;", "y = y + rows;"), ("y += step * rows;", "y *= 3;"),
         ("draw(x0, y0, x1, y, rows << 6);", "draw(x0, y0, x1, y * 2, rows << 6);"), ("draw(x0, y0, x1, y, rows << 6);", "draw(x0, y0, y0, y, rows << 6);"),
         ("draw(x0, y0, x1, y, rows << 6);", "draw(y0, y0, x1, y, rows << 6);"), ("temp = cut(step);\n    step += 0xC0;", "temp = cut(step);\n    step += 0xC0;\n    count++;"),
         ("++count;", "count--;"), ("    ++count;\n", "    {\n    ++count;\n    }\n"), ("temp = cut(step);", "temp = step + 1;"),
         ("temp = cut(step);", "temp = bump();"), ("temp = cut(step);", "temp = (s32) step;"), ("temp = cut(step);", "temp = step * 3;"),
         ("emit(table[index], temp);", "emit(temp, temp);"), ("emit(table[index], temp);", "emit(table[index], temp, step);"),
         ("emit(table[index], temp);", "emit(table[index], (temp));"), ("emit(table[index], temp);", "if (temp) emit(table[index], temp);"),
         ("  s32 temp;\n", "  s32 temp;\n  volatile s32 v;\n"), ("  s32 count;\n", "  s32 count;\n  s32 *p;\n  p = &count;\n"),
         ("step += 0xC0;", "step = step * 2 + count;"), ("step += 0xC0;", "step <<= 2;"), ("mix", "mux"), ("    h -= rows;", "    goto top;"),
         ("inline static u16 cut", "static inline u16 cut"), ("return (u16) arg0;", "return g_count++;")]


def variants(rng):
    base = rng.choice([SOURCE, STRIPS])
    src = mutate(rng, base, EDITS, rounds=(0, 1, 1, 2, 3))
    fn = "mix" if base is SOURCE else "strips"
    return [src, fn if rng.random() < .96 else "nope"]


FUNCTIONS = {"call_arg_late_update.variants": variants}
