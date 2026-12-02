"""Generators for loop_subscript_base_pointer (tests/module_diff.py): a table builder's invariant `(p + (e))[i]` base in a loop."""
from modgen.common import mutate

PASS = '''void f(u16 *tab, u32 *t, u32 *l, u32 k, u32 tb, u32 step)
{
  u32 a;
  u32 y;
  do {
    u16 ent;
    a = t[k];
    ent = tab[a & 7];
    y = a >> tb;
    a = (ent >> 4) & 7;
    do {
      (tab + ((ent >> 7) + step))[y] = l[k];
      y += 1 << (l[k] - tb);
    } while ((y >> a) == 0);
    k++;
  } while (k < 9);
}
'''

EDITS = [("      y += 1", "      step++;\n      y += 1"), ("      y += 1", "      ent = 1;\n      y += 1"), ("(ent >> 7) + step", "ent"), ("(ent >> 7) + step", "(ent >> 7) + (step + (y))"),
         ("(tab + ((ent >> 7) + step))[y] = l[k];", "(tab + ((ent >> 7) + step))[y] = l[k];\n      x = (tab + ((ent >> 7) + step))[y + 1];"),
         ("    } while ((y >> a) == 0);", "    } while ((y >> a) == 0);\n    (tab + (k))[1] = 0;"), ("u16 *tab", "u16 *tab, u8 *tab2"), ("u16 *tab", "tab_t *tab"),
         ("u16 *tab", "unsigned short *tab"), ("u16 *tab", "u16 tab"), ("    do {\n      (tab", "    while (k < 3) {\n      (tab"),
         ("    } while ((y >> a) == 0);", "    }"), ("    do {\n      (tab", "    do\n      (tab"), ("  u32 a;\n", "  u32 a, b;\n"), ("  u32 y;\n", "  u32 y = 0;\n"),
         ("    a = t[k];\n", "    a = t[k];\n    step = a;\n"), ("    y = a >> tb;\n", "    y = a >> tb;\n    ent = y;\n"), ("(tab + ((ent", "(  tab+ ((ent"), ("[y] = l[k];", "[y] = l[k]; (tab + ((ent >> 7) + step))[y] = 2;"),
         ("  do {\n    u16 ent;", "  for (;;) {\n    u16 ent;"), ("  } while (k < 9);", "  }"), ("    k++;", "    k++;\n    sb = 0;"), ("u16 ent;", "u16 *sb;\n    u16 ent;"),
         ("void f(", "void g(")]


def args(rng):
    return [mutate(rng, PASS, EDITS, (0, 0, 1, 1, 2, 3)), rng.choice(["f"] * 20 + ["g"])]


FUNCTIONS = {"loop_subscript_base_pointer.variants": args}
