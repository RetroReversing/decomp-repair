"""Stage a record index and paired coordinate addresses as one candidate.

A MIPS O1 call used the same object's byte field for two coordinates and a
third table argument. The ordinary paired-address rewrite alone regressed.
Staging the actual masked record offset and assigning both real coordinate
pointers in the opposite order reduced the linked diagnostic from 550 to 410.
The one-shot scopes are compiler-matching scaffolding; both locals are used.
"""
import re

from .csource import _blank
from .integer_repair_support import IDENT, edit, view
from .paired_coordinate_address import _byte_record_index, _definitions
from .paired_coordinate_address import variants as paired_variants
from .pattern_repairs import close

FAMILY = 'coordinate_record_index'


def variants(source, name, header='', flags=None):
    clean = _blank(source)
    context = clean + '\n' + _blank(header)
    fresh = ('__repair_coordinate_record_index', '__repair_coordinate_record_offset')
    if any(re.search(rf'\b{n}\b', context) for n in fresh):
        return []
    macros = _definitions(context)
    results = []
    for _, child in paired_variants(source, name, header, flags):
        text = _blank(child)
        part = view(child, name)
        active = text[text.rfind('}', 0, part.opening) + 1:part.end]
        scope = re.compile(r'\{\s*u32\s+(?P<off>__repair_coord_offset(?P<suf>_\d+|))\s*,\s*'
                           r'(?P<base>__repair_coord_base(?P=suf))\s*;\s*u16\s*\*\s*'
                           r'(?P<x>__repair_coord_x(?P=suf))\s*,\s*\*\s*(?P<y>__repair_coord_y(?P=suf))\s*;')
        for m in scope.finditer(text, part.opening, part.end):
            end = close(text, m.start(), '{', '}')
            if not end:
                continue
            body = text[m.start():end]
            offset = re.search(rf'\b{re.escape(m["off"])}\s*=\s*\(u32\)\s*(?P<index>{IDENT}\s*\.\s*{IDENT})\s*\*\s*4\s*;', body)
            if not offset:
                continue
            index = offset['index']
            if not _byte_record_index(index, text, _blank(header), macros, active):
                continue
            outer, field = re.findall(IDENT, index)
            obj = re.fullmatch(rf'\s*({IDENT})\s*\[\s*({IDENT})\s*&\s*(?:0[xX]0*FFFF|65535)\s*\]\s*', macros[outer][1], re.I)
            if not obj:
                continue
            array = macros[obj[1]][1].strip()
            decl = re.search(rf'\bextern\s+({IDENT})\s+{re.escape(array)}\s*\[\s*\]\s*;', text)
            if not decl:
                continue
            record, param = decl[1], obj[2]
            if any(n != outer and re.search(rf'\b{re.escape(param)}\b', body or '') for n, (_, body) in macros.items()):
                continue
            if re.search(rf'(?:&\s*\b{re.escape(param)}\b|\b{re.escape(param)}\s*(?:[+\-*/%&|^]?=(?!=)|\+\+|--)|(?:\+\+|--)\s*\b{re.escape(param)}\b)', active):
                continue
            access = re.compile(rf'\b{re.escape(outer)}\s*\.\s*{re.escape(field)}\b')
            uses = list(access.finditer(body))
            if len(uses) < 2:
                continue
            original = child[m.start():end]
            replacement = f'(({record} *)((u8 *){array} + {fresh[1]}))->{field}'
            body_out = edit(original, [(u.start(), u.end(), replacement) for u in uses])
            old = (f'do {{ {m["x"]} = (u16 *)({m["off"]} + {m["base"]}); }} while (0); '
                   f'{m["y"]} = (u16 *)({m["base"]} + {m["off"]});')
            new = (f'do {{ {m["y"]} = (u16 *)({m["base"]} + {m["off"]}); }} while (0); '
                   f'{m["x"]} = (u16 *)({m["off"]} + {m["base"]});')
            if body_out.count(old) != 1:
                continue
            body_out = body_out.replace(old, new)
            prefix = (f'{{ u32 {fresh[1]}, {fresh[0]}; {fresh[0]} = {param} & 0xFFFF; '
                      f'do {{ {fresh[1]} = {fresh[0]} * sizeof({record}); }} while (0); ')
            results.append((FAMILY, edit(child, [(m.start(), end, prefix + body_out + ' }')])))
            break
    return results[:6]


REPAIR = {'families': (FAMILY,), 'variants': variants, 'needs': ('source', 'name', 'header', 'flags'),
          'archs': ('mips',)}
