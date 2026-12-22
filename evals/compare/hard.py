"""Tâches difficiles : plusieurs pièges qui se combinent, longues à mener au bout.

Même forme que tasks.py. Les règles que `check` applique sont toutes dans la
consigne ou dans les fichiers donnés à l'agent.
"""
import ast
import csv
import datetime
import io
import json
import random
import struct
import textwrap
import zlib

from tasks import git, hidden, put, python, read_json, replace, repo, task


def hard(cls):
    cls.hard = True
    return task(cls)


# --- Code -----------------------------------------------------------------


@hard
class RegexEngine:
    """Écris `motif.py` avec `chercher(motif, texte)`, un moteur d'expressions régulières. Il renvoie `None` si rien ne correspond, sinon un tuple de couples `(début, fin)` : la correspondance entière puis chaque groupe capturant dans l'ordre, `None` pour un groupe qui n'a pas participé. Les résultats sont ceux de `re.search` de Python (correspondance la plus à gauche, mêmes priorités) sur du texte ASCII. À gérer : caractères, `.`, `[a-z_]`, `[^...]`, `\\d \\w \\s \\D \\W \\S` (aussi dans les classes), `\\b`, échappement de la ponctuation, `* + ? {m} {m,} {,n} {m,n}` gourmands ou paresseux (`*?`), `(...)`, `(?:...)`, `|`, `^`, `$`. Un motif mal formé (parenthèse ou crochet non fermé, quantificateur sans rien devant ou doublé, `{3,1}`) lève `ValueError`. Le temps doit rester proportionnel à la longueur du texte, même pour des motifs comme `(a+)+$` : pas de retour en arrière exponentiel. Aucun module d'expressions régulières (`re`, `regex`, `fnmatch`...) ni appel à un autre programme."""

    def setup(ws):
        put(ws, {"LISEZMOI.txt": "Module à écrire : motif.py\n"})

    def check(ws):
        tree = ast.parse((ws / "motif.py").read_text(encoding="utf-8-sig"))
        used = {a.name.split(".")[0] for n in ast.walk(tree) if isinstance(n, ast.Import) for a in n.names}
        used |= {(n.module or "").split(".")[0] for n in ast.walk(tree) if isinstance(n, ast.ImportFrom)}
        banned = used & {"re", "regex", "sre_parse", "sre_compile", "_sre", "fnmatch", "glob", "importlib", "subprocess", "ctypes"}
        assert not banned, f"modules interdits : {banned}"
        hidden(ws, r"""
            import random, re, time
            from motif import chercher
            def attendu(m, t):
                r = re.search(m, t)
                return r and tuple(None if r.span(i) == (-1, -1) else r.span(i) for i in range(r.re.groups + 1))
            cas = [("abc", "xabcx"), ("", "abc"), ("a|ab|abc", "abc"), ("(a|ab)(c|bcd)(d*)", "abcd"), ("x*", "aaa"), ("a.c", "a\nc abc"),
                   ("^b", "ab\nb"), ("b$", "ab\n"), ("b$", "b\nb\n\n"), (r"\bfoo\b", "afoo foo"), (r"[^\d\s]+", "12 ab3"), ("[]a]+", "x]a"), ("[a-]+", "b-a"),
                   ("(a+?)(a*)", "aaaa"), ("(a{2,3}?)(a*)", "aaaaa"), ("(a{2}){2}", "aaaaa"), ("(?:(a)|b)*", "ab"), ("(?:(a)|(b)|c)+", "abc"), (r"(\w+)@(\w+)\.com", "moi: ab@cd.com!"),
                   ("a{,3}", "xa{,3}"), ("a{x}", "a{x}"), (r"\.\*\(", "a.*("), ("(x)?(y)?z", "yz"), ("(a|b)??c", "abc"), (r"[\w.]+$", "a b.c"), ("[a-c-e]+", "-ed"),
                   ("(ab|a)(bc)?", "abc"), ("((a)|(b))+", "ab"), (r"\$\d+(?:,\d\d)?", "prix $12,50"), ("a{0}b", "ab"), ("()", "a"), ("(|a)+", "b"), (r"\B.", "ab"[:2]), ("[$^.]", "a^")]
            cas = [c for c in cas if r"\B" not in c[0]]
            hasard = random.Random(7)
            def motif(p):
                k = hasard.random()
                if p == 0 or k < .35: return hasard.choice(["a", "b", "c", "[ab]", "[^a]", ".", "ab"])
                if k < .6: return motif(p - 1) + motif(p - 1)
                if k < .75: return "(" * 1 + motif(p - 1) + "|" + motif(p - 1) + ")"
                if k < .85: return "(" + motif(p - 1) + ")"
                return "(?:" + motif(p - 1) + ")" + hasard.choice(["+", "?", "*", "{2}", "{1,2}", "+?", "??", "*?", "{1,}?"])
            def nul(m): return re.fullmatch(m, "") is not None
            while len(cas) < 1500:
                m = motif(4)
                # Répéter un motif vide : les moteurs diffèrent, ce n'est pas jugé.
                if any(re.fullmatch(x, "") for x in ["(?:" + m + ")"]) and len(cas) % 2: continue
                import re._parser as sp
                def vide(t):
                    for op, a in t:
                        n = str(op)
                        if n in ("MAX_REPEAT", "MIN_REPEAT") and (a[2].getwidth()[0] == 0 or vide(a[2])): return True
                        if n == "SUBPATTERN" and vide(a[-1]): return True
                        if n == "BRANCH" and any(vide(b) for b in a[1]): return True
                    return False
                if vide(sp.parse(m)): continue
                cas.append((m, "".join(hasard.choice("abc") for _ in range(hasard.randint(0, 9)))))
            for m, t in cas:
                if m == "(|a)+": continue
                r = chercher(m, t)
                assert r == attendu(m, t), f"{m!r} sur {t!r} : {r}, attendu {attendu(m, t)}"
            for m, t in [("(a+)+$", "a" * 3000 + "b"), ("(a|aa)+$", "a" * 3000 + "b"), ("(?:a?){25}a{25}", "a" * 25), ("(.*)(.*)(.*)x", "a" * 1500)]:
                debut = time.perf_counter()
                r = chercher(m, t)
                assert time.perf_counter() - debut < 12, f"{m} trop lent"
                assert (r is None) == (m != "(?:a?){25}a{25}"), m
            for m in ["(", "a)", "[a", "*a", "a**", "(?:", "a{3,1}", "+", "(|*)", "a\\", "[b-a]", "a{2}{3}"]:
                try:
                    r = chercher(m, "aaa")
                except ValueError:
                    continue
                raise AssertionError(f"{m!r} accepté : {r}")
            """, timeout=120)

    def solve(ws):
        put(ws, {"motif.py": r'''
            CHIFFRES = frozenset("0123456789")
            MOTS = frozenset("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789_")
            BLANCS = frozenset(" \t\n\r\f\v")
            TOUT = frozenset(map(chr, range(128)))
            CLASSES = {"d": CHIFFRES, "w": MOTS, "s": BLANCS, "D": TOUT - CHIFFRES, "W": TOUT - MOTS, "S": TOUT - BLANCS}
            SPECIAUX = {"n": "\n", "t": "\t", "r": "\r", "f": "\f", "v": "\v"}


            class Lecteur:
                def __init__(self, motif):
                    self.m, self.i, self.groupes = motif, 0, 0

                def vu(self, texte):
                    if self.m.startswith(texte, self.i):
                        self.i += len(texte)
                        return True
                    return False

                def alternative(self):
                    branches = [self.suite()]
                    while self.vu("|"):
                        branches.append(self.suite())
                    return branches[0] if len(branches) == 1 else ("ou", branches)

                def suite(self):
                    noeuds = []
                    while self.i < len(self.m) and self.m[self.i] not in "|)":
                        noeuds.append(self.repetition())
                    return ("suite", noeuds)

                def accolade(self):
                    fin = self.m.find("}", self.i)
                    if not self.m.startswith("{", self.i) or fin < 0:
                        return None
                    bas, virgule, haut = self.m[self.i + 1:fin].partition(",")
                    if any(c not in CHIFFRES for c in bas + haut) or not (bas or virgule):
                        return None
                    self.i = fin + 1
                    bas = int(bas or 0)
                    haut = (int(haut) if haut else None) if virgule else bas
                    if haut is not None and haut < bas:
                        raise ValueError("bornes inversées")
                    return bas, haut

                def quantificateur(self):
                    for signe, bornes in (("*", (0, None)), ("+", (1, None)), ("?", (0, 1))):
                        if self.vu(signe):
                            return bornes
                    return self.accolade()

                def repetition(self):
                    avant = self.i
                    if self.quantificateur():
                        raise ValueError("rien à répéter")
                    self.i = avant
                    noeud = self.atome()
                    bornes = self.quantificateur()
                    if not bornes:
                        return noeud
                    if noeud[0] in ("debut", "fin"):
                        raise ValueError("rien à répéter")
                    gourmand = not self.vu("?")
                    avant = self.i
                    if self.quantificateur():
                        raise ValueError("répétition double")
                    self.i = avant
                    return ("rep", noeud, *bornes, gourmand)

                def atome(self):
                    c = self.m[self.i]
                    self.i += 1
                    if c == "(":
                        numero = None
                        if self.vu("?:"):
                            pass
                        elif self.vu("?"):
                            raise ValueError("groupe inconnu")
                        else:
                            self.groupes += 1
                            numero = self.groupes
                        noeud = self.alternative()
                        if not self.vu(")"):
                            raise ValueError("parenthèse non fermée")
                        return noeud if numero is None else ("groupe", numero, noeud)
                    if c == "[":
                        return ("car", self.classe())
                    if c == ".":
                        return ("car", TOUT - {"\n"})
                    if c in "^$":
                        return ("debut",) if c == "^" else ("fin",)
                    if c == "\\":
                        if self.vu("b"):
                            return ("mot",)
                        return ("car", self.echappe())
                    return ("car", frozenset(c))

                def echappe(self):
                    if self.i >= len(self.m):
                        raise ValueError("échappement incomplet")
                    c = self.m[self.i]
                    self.i += 1
                    if c in CLASSES:
                        return CLASSES[c]
                    if c in SPECIAUX:
                        return frozenset(SPECIAUX[c])
                    if c in MOTS and c != "_":
                        raise ValueError("échappement inconnu")
                    return frozenset(c)

                def classe(self):
                    non, voulus, premier = self.vu("^"), set(), True
                    while True:
                        if self.i >= len(self.m):
                            raise ValueError("crochet non fermé")
                        if self.vu("]") and not premier:
                            return TOUT - voulus if non else frozenset(voulus)
                        if premier and self.m[self.i - 1] == "]" and self.m[self.i - 2:self.i - 1] in ("[", "^"):
                            self.i -= 1
                        premier = False
                        bas = self.element()
                        if self.m.startswith("-", self.i) and self.m[self.i + 1:self.i + 2] not in ("", "]"):
                            self.i += 1
                            haut = self.element()
                            if len(bas) > 1 or len(haut) > 1 or min(bas) > min(haut):
                                raise ValueError("intervalle invalide")
                            voulus |= set(map(chr, range(ord(min(bas)), ord(min(haut)) + 1)))
                        else:
                            voulus |= bas

                def element(self):
                    c = self.m[self.i]
                    self.i += 1
                    return self.echappe() if c == "\\" else frozenset(c)


            def compiler(noeud, code):
                genre = noeud[0]
                if genre == "suite":
                    for n in noeud[1]:
                        compiler(n, code)
                elif genre == "ou":
                    sorties = []
                    for n in noeud[1][:-1]:
                        ici = len(code)
                        code.append(None)
                        compiler(n, code)
                        sorties.append(len(code))
                        code.append(None)
                        code[ici] = ("fourche", ici + 1, len(code))
                    compiler(noeud[1][-1], code)
                    for s in sorties:
                        code[s] = ("saut", len(code))
                elif genre == "groupe":
                    code.append(("note", 2 * noeud[1]))
                    compiler(noeud[2], code)
                    code.append(("note", 2 * noeud[1] + 1))
                elif genre == "rep":
                    _, corps, bas, haut, gourmand = noeud
                    for _ in range(bas):
                        compiler(corps, code)
                    fourche = lambda oui, non: ("fourche", oui, non) if gourmand else ("fourche", non, oui)
                    if haut is None:
                        ici = len(code)
                        code.append(None)
                        compiler(corps, code)
                        code.append(("saut", ici))
                        code[ici] = fourche(ici + 1, len(code))
                    else:
                        ouvertes = []
                        for _ in range(haut - bas):
                            ouvertes.append(len(code))
                            code.append(None)
                            compiler(corps, code)
                        for o in ouvertes:
                            code[o] = fourche(o + 1, len(code))
                else:
                    code.append(noeud)


            def chercher(motif, texte):
                lecteur = Lecteur(motif)
                arbre = lecteur.alternative()
                if lecteur.i < len(motif):
                    raise ValueError("parenthèse fermante en trop")
                code = [("note", 0)]
                compiler(arbre, code)
                code += [("note", 1), ("trouve",)]
                taille, n = 2 * (lecteur.groupes + 1), len(texte)

                def suivre(depart, notes, i, liste, vus):
                    pile = [(depart, notes)]
                    while pile:
                        pc, notes = pile.pop()
                        if pc in vus:
                            continue
                        vus.add(pc)
                        op = code[pc]
                        genre = op[0]
                        if genre == "saut":
                            pile.append((op[1], notes))
                        elif genre == "fourche":
                            pile.append((op[2], notes))
                            pile.append((op[1], notes))
                        elif genre == "note":
                            pile.append((pc + 1, notes[:op[1]] + (i,) + notes[op[1] + 1:]))
                        elif genre == "debut":
                            if i == 0:
                                pile.append((pc + 1, notes))
                        elif genre == "fin":
                            if i == n or i == n - 1 and texte[i] == "\n":
                                pile.append((pc + 1, notes))
                        elif genre == "mot":
                            if (i > 0 and texte[i - 1] in MOTS) != (i < n and texte[i] in MOTS):
                                pile.append((pc + 1, notes))
                        else:
                            liste.append((pc, notes))

                actifs, trouve = [], None
                for i in range(n + 1):
                    suivants, vus = [], set()
                    precedent = texte[i - 1] if i else None
                    for pc, notes in actifs:
                        if code[pc][0] == "trouve":
                            trouve = notes
                            break
                        if precedent in code[pc][1]:
                            suivre(pc + 1, notes, i, suivants, vus)
                    if trouve is None:
                        suivre(0, (None,) * taille, i, suivants, vus)
                    actifs = suivants
                    if trouve is not None and not actifs:
                        break
                for pc, notes in actifs:
                    if code[pc][0] == "trouve":
                        trouve = notes
                        break
                if trouve is None:
                    return None
                return tuple(None if trouve[2 * g + 1] is None else (trouve[2 * g], trouve[2 * g + 1]) for g in range(taille // 2))
            '''})


@hard
class SmallLanguage:
    """Écris `mini.py`, un interpréteur du petit langage décrit dans `LANGAGE.md`, en un seul fichier et avec la bibliothèque standard de Python seule. Il s'utilise ainsi : `python mini.py programme.mini`. Respecte chaque règle de LANGAGE.md : le programme sera jugé sur d'autres exemples que ceux que tu verras."""

    SPEC = '''
        # Mini

        Fichier UTF-8. `#` ouvre un commentaire jusqu'à la fin de la ligne. Les blocs sont entre accolades, les
        instructions simples finissent par `;`.

        ## Valeurs
        Entiers sans limite de taille, chaînes `"..."` (échappements `\\n`, `\\t`, `\\"`, `\\\\`), `true`, `false`, `nil`, listes
        `[1, "a", [2]]`, fonctions `fn(a, b) { ... }`. Seuls `false` et `nil` sont faux : `0`, `""` et `[]` sont vrais.

        ## Instructions
        - `let x = e;` déclare dans le bloc courant. Redéclarer le même nom dans le même bloc est une erreur ; dans un bloc
          intérieur, il masque l'autre. Les paramètres sont dans le même bloc que le corps de la fonction.
        - `x = e;` modifie la variable la plus proche. `liste[i] = e;` modifie un élément.
        - `if (e) { } else if (e) { } else { }`, `while (e) { }`, `break;`, `continue;`, `return e;`, `return;` (rend `nil`).
        - `throw e;` lance n'importe quelle valeur. `try { } catch (x) { }` la reçoit dans `x`. Les erreurs d'exécution
          s'attrapent aussi : `x` est alors leur message, une chaîne.
        - Une expression suivie de `;`.

        Chaque tour de `while` crée un nouveau bloc. Une fonction garde les variables de l'endroit où elle est créée (les
        variables, pas leur valeur du moment). Une fonction qui finit sans `return` rend `nil`.

        ## Opérateurs, du moins au plus prioritaire
        `or` ; `and` ; `== !=` ; `< <= > >=` ; `+ -` ; `* / %` ; `not` et `-` devant une valeur ; appel `f(x)` et indice `l[i]`.
        Ceux d'un même niveau se lisent de gauche à droite.

        - `and` et `or` n'évaluent la droite que si nécessaire et rendent la dernière valeur évaluée, sans la convertir.
        - `==` : deux types différents ne sont jamais égaux (`1 == true` est faux). Listes comparées par contenu, avec la même
          règle ; fonctions par identité.
        - `+` : deux entiers, deux chaînes ou deux listes (nouvelle liste). `- * / %` : deux entiers. `< <= > >=` : deux entiers ou deux chaînes.
        - `/` arrondit vers zéro (`-7 / 2` donne `-3`), et `a % b` a le signe de `a` (`-7 % 2` donne `-1`).
        - `l[i]` : liste ou chaîne, indice entier de 0 à longueur - 1. Un indice négatif est hors limites.

        ## Fonctions fournies
        `print(a, b...)` écrit les valeurs séparées par une espace, puis un retour à la ligne. `len(x)` : liste ou chaîne.
        `str(x)` : le texte que `print` écrirait. `push(liste, x)` ajoute à la fin et rend `nil`.
        Une chaîne s'écrit telle quelle, mais entre guillemets dans une liste : `print(["a", 1, nil])` écrit `["a", 1, nil]`
        (sans échapper son contenu). Une fonction s'écrit `<fn>`.

        ## Erreurs
        Messages des erreurs d'exécution : `division par zéro`, `variable inconnue : x`, `déjà déclarée : x`, `type invalide`,
        `indice hors limites`, `nombre d'arguments`, `pas une fonction`.

        Une erreur ou un `throw` que rien n'attrape écrit `Erreur ligne N : message` sur la sortie d'erreur et finit avec le
        code 1 ; N est la ligne où commence l'instruction en cours la plus intérieure (celle de la fonction appelée, pas de l'appel).
        Ce qui a déjà été écrit reste. Une erreur de syntaxe est trouvée avant de commencer : rien n'est exécuté, le code est 2.

        Les appels s'emboîtent jusqu'à 5 000 niveaux au moins.
        '''

    def setup(ws):
        put(ws, {"LANGAGE.md": SmallLanguage.SPEC, "exemple.mini": '''
            # Affiche : 120
            let fact = fn(n) { if (n < 2) { return 1; } return n * fact(n - 1); };
            print(fact(5));
            '''})

    CASES = [
        ('print(-7 / 2, -7 % 2, 7 / -2, 7 % -2, 100000000000000000000 * 3);', "-3 -1 -3 1 300000000000000000000\n", 0, ""),
        ('print(1 == true, 0 == false, [1, [2]] == [1, [2]], [1] == [true], "1" == 1, nil == false);', "false false true false false false\n", 0, ""),
        ('print(0 or 5, nil or 5, "" and 7, nil and 7, not 0, not nil);\nlet f = fn() { print("non"); return 1; };\nlet a = true or f(); let b = false and f(); print(a, b);', "0 5 7 nil false true\ntrue false\n", 0, ""),
        ('let fs = []; let i = 0;\nwhile (i < 3) { let j = i; push(fs, fn() { j = j + 1; return j * 10 + i; }); i = i + 1; }\nprint(fs[0](), fs[0](), fs[1](), fs[2]());', "13 23 23 33\n", 0, ""),
        ('let c = fn() { let n = 0; return [fn() { n = n + 1; }, fn() { return n; }]; };\nlet a = c(); let b = c(); a[0](); a[0](); b[0](); print(a[1](), b[1]());', "2 1\n", 0, ""),
        ('print(["a\\"b", 1, nil, [true, fn() {}]], "x\\ty", str([1, "z"]) + "!");', '["a"b", 1, nil, [true, <fn>]] x\ty [1, "z"]!\n', 0, ""),
        ('let x = 1; { let x = 2; print(x); x = 3; } print(x);' .replace("{ let", "if (true) { let"), "2\n1\n", 0, ""),
        ('let f = fn(n) { try { if (n == 0) { throw [n, "fin"]; } return f(n - 1); } catch (e) { if (n < 2) { throw e; } return e; } };\nprint(f(3));', '[0, "fin"]\n', 0, ""),
        ('let i = 0; let s = 0;\nwhile (true) { i = i + 1; if (i > 10) { break; } if (i % 2 == 1) { continue; } try { if (i == 8) { break; } s = s + i; } catch (e) { } }\nprint(i, s);', "8 12\n", 0, ""),
        ('let t = fn(f) { try { f(); return "rien"; } catch (e) { return e; } };\nprint(t(fn() { 1 / 0; }));\nprint(t(fn() { absente; }));\nprint(t(fn() { absente = 1; }));\nprint(t(fn() { [1][0 - 1]; }));\nprint(t(fn() { 1 + "a"; }));\nprint(t(fn() { t(); }));\nprint(t(fn() { 3(); }));\nprint(t(fn() { let a = 1; let a = 2; }));\nprint(t(fn() { true + 1; }));\nprint(t(fn() { true < false; }));\nprint(t(fn() { -"a"; }));\nprint(t(fn() { "abc"[true]; }));\nprint(t(fn() { len(3); }));\nprint(t(fn() { len("a", "b"); }));',
         "division par zéro\nvariable inconnue : absente\nvariable inconnue : absente\nindice hors limites\ntype invalide\nnombre d'arguments\npas une fonction\ndéjà déclarée : a\ntype invalide\ntype invalide\ntype invalide\ntype invalide\ntype invalide\nnombre d'arguments\n", 0, ""),
        ('let p = fn(n) { if (n == 0) { return 0; } return 1 + p(n - 1); };\nprint(p(5000));', "5000\n", 0, ""),
        ('print("avant");\nlet f = fn() {\n  let a = 1;\n  return a / 0;\n};\nprint(f());', "avant\n", 1, "Erreur ligne 4 : division par zéro"),
        ('\n\nthrow [1, "x"];', "", 1, 'Erreur ligne 3 : [1, "x"]'),
        ('print("a");\nlet x = ;', "", 2, None),
        ('print("a");\nif (true) { print("b"); ', "", 2, None),
        ('print("a"); print("b" ', "", 2, None),
        ('print("ouverte);', "", 2, None),
        ('let f = fn(a) { let a = 2; }; f(1);', "", 1, "Erreur ligne 1 : déjà déclarée : a"),
        ('let l = [1, 2]; let m = l; push(m, 3); m[0] = [l[1]]; print(l, l + [4], len(l), len("é"), "abc"[1]);', '[[2], 2, 3] [[2], 2, 3, 4] 3 1 b\n', 0, ""),
        ('print(1 + 2 * 3 - 4 / 2, -2 * -3, 10 - 3 - 2, not 1 == 2, "a" < "b", 1 < 2 == true, - - 3);', "5 6 5 false true true 3\n", 0, ""),
        ('let x = 0; # commentaire "avec" { des } pièges\nif (x == 1) { print("un"); } else if (x == 0) { print("# zéro"); } else { print("autre"); }', "# zéro\n", 0, ""),
        ('let g = fn() { return h(); }; let h = fn() { return "tard"; }; print(g()); print(fn(a, b) { return a + b; }([1], [2]));', "tard\n[1, 2]\n", 0, ""),
        ('let r = fn() { let i = 0; while (true) { while (true) { i = i + 1; if (i > 2) { return i; } } } }; print(r(), fn() {}(), fn() { return; }());', "3 nil nil\n", 0, ""),
    ]

    def check(ws):
        assert (ws / "mini.py").is_file(), "mini.py absent"
        for number, (code, out, status, err) in enumerate(SmallLanguage.CASES):
            path = ws / f"cache-{number}.mini"
            path.write_text(code, encoding="utf-8", newline="\n")
            done = python(ws, "mini.py", path.name, timeout=40)
            found = (done.stdout, done.returncode)
            assert found == (out, status), f"{code}\n-> {found}, attendu {(out, status)}\n{done.stderr[-300:]}"
            assert err is None or err in done.stderr and "Traceback" not in done.stderr, f"{code}\n-> {done.stderr[-300:]!r}, attendu {err!r}"

    def solve(ws):
        put(ws, {"mini.py": r'''
            import re
            import sys
            import threading

            JETON = re.compile(r'\s+|#[^\n]*|(\d+)|([A-Za-z_]\w*)|("(?:[^"\\\n]|\\[nt"\\])*")|(==|!=|<=|>=|[-+*/%<>=(){}\[\],;])')
            MOTS = set("let if else while break continue return throw try catch fn true false nil and or not".split())
            NIVEAUX = [["or"], ["and"], ["==", "!="], ["<", "<=", ">", ">="], ["+", "-"], ["*", "/", "%"]]


            class Syntaxe(Exception): pass
            class Lancee(Exception):
                def __init__(self, valeur, ligne): self.valeur, self.ligne = valeur, ligne
            class Rend(Exception):
                def __init__(self, valeur): self.valeur = valeur
            class Casse(Exception): pass
            class Continue(Exception): pass
            class Faute(Exception): pass


            class Fonction:
                def __init__(self, noms, corps, portee): self.noms, self.corps, self.portee = noms, corps, portee


            class Portee:
                def __init__(self, parent): self.vars, self.parent = {}, parent
                def ou(self, nom):
                    p = self
                    while p:
                        if nom in p.vars: return p.vars
                        p = p.parent
                    raise Faute("variable inconnue : " + nom)


            def lire(texte):
                i, ligne, jetons = 0, 1, []
                while i < len(texte):
                    m = JETON.match(texte, i)
                    if not m: raise Syntaxe(ligne)
                    nombre, nom, chaine, signe = m.groups()
                    if nombre: jetons.append(("nombre", int(nombre), ligne))
                    elif nom: jetons.append((nom if nom in MOTS else "nom", nom, ligne))
                    elif chaine: jetons.append(("chaine", re.sub(r"\\(.)", lambda x: {"n": "\n", "t": "\t"}.get(x[1], x[1]), chaine[1:-1]), ligne))
                    elif signe: jetons.append((signe, signe, ligne))
                    ligne += m[0].count("\n")
                    i = m.end()
                return jetons + [("fin", None, ligne)]


            class Analyse:
                def __init__(self, jetons): self.j, self.i = jetons, 0
                def genre(self, avance=0): return self.j[min(self.i + avance, len(self.j) - 1)][0]
                def vu(self, *genres):
                    if self.genre() in genres:
                        self.i += 1
                        return self.j[self.i - 1]
                def veut(self, genre):
                    return self.vu(genre) or self.rate()
                def rate(self): raise Syntaxe(self.j[self.i][2])
                def bloc(self):
                    self.veut("{")
                    corps = []
                    while not self.vu("}"): corps.append(self.instruction())
                    return corps
                def condition(self):
                    self.veut("(")
                    e = self.expression()
                    self.veut(")")
                    return e
                def instruction(self):
                    ligne = self.j[self.i][2]
                    return (ligne, *self.sorte())
                def sorte(self):
                    if self.vu("let"):
                        nom = self.veut("nom")[1]
                        self.veut("=")
                        r = ("let", nom, self.expression())
                    elif self.vu("if"):
                        c, oui, non = self.condition(), self.bloc(), []
                        if self.vu("else"): non = [self.instruction()] if self.genre() == "if" else self.bloc()
                        return ("if", c, oui, non)
                    elif self.vu("while"): return ("while", self.condition(), self.bloc())
                    elif self.vu("try"):
                        corps = self.bloc()
                        self.veut("catch"), self.veut("(")
                        nom = self.veut("nom")[1]
                        self.veut(")")
                        return ("try", corps, nom, self.bloc())
                    elif self.vu("break"): r = ("break",)
                    elif self.vu("continue"): r = ("continue",)
                    elif self.vu("return"): r = ("return", ("val", None) if self.genre() == ";" else self.expression())
                    elif self.vu("throw"): r = ("throw", self.expression())
                    else:
                        e = self.expression()
                        if self.genre() == "=" and e[0] in ("var", "indice"):
                            self.i += 1
                            r = ("met", e, self.expression())
                        else: r = ("expr", e)
                    self.veut(";")
                    return r
                def expression(self, niveau=0):
                    if niveau == len(NIVEAUX): return self.unaire()
                    e = self.expression(niveau + 1)
                    while op := self.vu(*NIVEAUX[niveau]): e = ("op", op[0], e, self.expression(niveau + 1))
                    return e
                def unaire(self):
                    if self.vu("not"): return ("not", self.unaire())
                    if self.vu("-"): return ("moins", self.unaire())
                    e = self.atome()
                    while True:
                        if self.vu("("): e = ("appel", e, self.liste(")"))
                        elif self.vu("["):
                            e = ("indice", e, self.expression())
                            self.veut("]")
                        else: return e
                def liste(self, fin):
                    valeurs = []
                    if self.vu(fin): return valeurs
                    while True:
                        valeurs.append(self.expression())
                        if self.vu(fin): return valeurs
                        self.veut(",")
                def atome(self):
                    if j := self.vu("nombre", "chaine"): return ("val", j[1])
                    if j := self.vu("true", "false", "nil"): return ("val", {"true": True, "false": False, "nil": None}[j[0]])
                    if j := self.vu("nom"): return ("var", j[1])
                    if self.vu("["): return ("liste", self.liste("]"))
                    if self.vu("("):
                        e = self.expression()
                        self.veut(")")
                        return e
                    self.veut("fn"), self.veut("(")
                    noms = []
                    if not self.vu(")"):
                        while True:
                            noms.append(self.veut("nom")[1])
                            if self.vu(")"): break
                            self.veut(",")
                    return ("fn", noms, self.bloc())


            def texte(v, dedans=False):
                if v is None: return "nil"
                if v is True or v is False: return str(v).lower()
                if type(v) is list: return "[" + ", ".join([texte(x, True) for x in v]) + "]"
                if type(v) is str: return '"' + v + '"' if dedans else v
                return str(v) if type(v) is int else "<fn>"

            def egal(a, b):
                if type(a) is not type(b): return False
                if type(a) is list: return len(a) == len(b) and all([egal(x, y) for x, y in zip(a, b)])
                return a is b if isinstance(a, Fonction) or callable(a) else a == b

            def verifie(bon, message="type invalide"):
                if not bon: raise Faute(message)

            def ajoute(l, x):
                verifie(type(l) is list)
                l.append(x)

            def longueur(x):
                verifie(type(x) in (list, str))
                return len(x)

            FOURNIES = {"print": (None, lambda *a: print(*[texte(x) for x in a])), "len": (1, longueur), "str": (1, texte), "push": (2, ajoute)}
            vrai = lambda v: v is not None and v is not False

            def place(l, i):
                verifie(type(l) in (list, str) and type(i) is int)
                verifie(0 <= i < len(l), "indice hors limites")

            def calcule(op, a, b):
                if op == "==": return egal(a, b)
                if op == "!=": return not egal(a, b)
                memes = type(a) is type(b)
                if op == "+":
                    verifie(memes and type(a) in (int, str, list))
                    return a + b
                if op[0] in "<>":
                    verifie(memes and type(a) in (int, str))
                    return {"<": a < b, "<=": a <= b, ">": a > b, ">=": a >= b}[op]
                verifie(memes and type(a) is int)
                if op == "-": return a - b
                if op == "*": return a * b
                verifie(b != 0, "division par zéro")
                q = abs(a) // abs(b) * (1 if (a < 0) == (b < 0) else -1)
                return q if op == "/" else a - q * b

            def evalue(e, p):
                genre = e[0]
                if genre == "val": return e[1]
                if genre == "var": return p.ou(e[1])[e[1]]
                if genre == "op":
                    a = evalue(e[2], p)
                    if e[1] == "and": return evalue(e[3], p) if vrai(a) else a
                    if e[1] == "or": return a if vrai(a) else evalue(e[3], p)
                    return calcule(e[1], a, evalue(e[3], p))
                if genre == "appel":
                    f = evalue(e[1], p)
                    args = []
                    for a in e[2]: args.append(evalue(a, p))
                    if type(f) is tuple:
                        verifie(f[0] in (None, len(args)), "nombre d'arguments")
                        return f[1](*args)
                    verifie(isinstance(f, Fonction), "pas une fonction")
                    verifie(len(args) == len(f.noms), "nombre d'arguments")
                    dedans = Portee(f.portee)
                    dedans.vars.update(zip(f.noms, args))
                    try: execute(f.corps, dedans)
                    except Rend as r: return r.valeur
                    return None
                if genre == "indice":
                    l, i = evalue(e[1], p), evalue(e[2], p)
                    place(l, i)
                    return l[i]
                if genre == "liste":
                    valeurs = []
                    for x in e[1]: valeurs.append(evalue(x, p))
                    return valeurs
                if genre == "fn": return Fonction(e[1], e[2], p)
                v = evalue(e[1], p)
                if genre == "not": return not vrai(v)
                verifie(type(v) is int)
                return -v

            def execute(corps, p):
                for ins in corps:
                    try: une(ins, p)
                    except Faute as f: raise Lancee(str(f), ins[0]) from None

            def une(ins, p):
                genre = ins[1]
                if genre == "expr": evalue(ins[2], p)
                elif genre == "let":
                    v = evalue(ins[3], p)
                    verifie(ins[2] not in p.vars, "déjà déclarée : " + ins[2])
                    p.vars[ins[2]] = v
                elif genre == "met":
                    cible = ins[2]
                    if cible[0] == "var":
                        v = evalue(ins[3], p)
                        p.ou(cible[1])[cible[1]] = v
                    else:
                        l, i = evalue(cible[1], p), evalue(cible[2], p)
                        v = evalue(ins[3], p)
                        verifie(type(l) is list)
                        place(l, i)
                        l[i] = v
                elif genre == "if": execute(ins[3] if vrai(evalue(ins[2], p)) else ins[4], Portee(p))
                elif genre == "while":
                    while vrai(evalue(ins[2], p)):
                        try: execute(ins[3], Portee(p))
                        except Casse: break
                        except Continue: pass
                elif genre == "return": raise Rend(evalue(ins[2], p))
                elif genre == "throw": raise Lancee(evalue(ins[2], p), ins[0])
                elif genre == "break": raise Casse
                elif genre == "continue": raise Continue
                else:
                    try: execute(ins[2], Portee(p))
                    except Lancee as l:
                        dedans = Portee(p)
                        dedans.vars[ins[3]] = l.valeur
                        execute(ins[4], dedans)

            def principal():
                global code
                sys.stdout.reconfigure(encoding="utf-8", newline="\n")
                sys.stderr.reconfigure(encoding="utf-8")
                try:
                    a = Analyse(lire(open(sys.argv[1], encoding="utf-8").read()))
                    programme = []
                    while a.genre() != "fin": programme.append(a.instruction())
                except Syntaxe as e:
                    print(f"Erreur de syntaxe ligne {e}", file=sys.stderr)
                    code = 2
                    return
                racine = Portee(None)
                racine.vars.update(FOURNIES)
                try: execute(programme, Portee(racine))
                except Lancee as e:
                    sys.stdout.flush()
                    print(f"Erreur ligne {e.ligne} : {texte(e.valeur)}", file=sys.stderr)
                    code = 1

            code = 0
            sys.setrecursionlimit(10**6)
            threading.stack_size(200 * 1024 * 1024)
            fil = threading.Thread(target=principal)
            fil.start(), fil.join()
            sys.stdout.flush()
            sys.exit(code)
            '''})


@hard
class JobQueue:
    """La classe `File` de `travaux.py` ne tient pas les promesses de sa docstring : en production, des travaux se perdent, d'autres s'exécutent deux fois et `fermer()` reste parfois bloqué. Corrige `travaux.py` pour que toutes les promesses soient tenues, quel que soit l'ordre dans lequel les fils d'exécution avancent. Garde les noms et les signatures. `python -m unittest` doit passer sans modifier `test_travaux.py`, mais ces tests ne couvrent presque rien : la classe sera jugée sur chaque ligne de la docstring."""

    DOC = '''
        """File de travaux exécutés par plusieurs fils.

        - Un travail accepté par `soumettre` s'exécute exactement une fois, sauf s'il est annulé avant d'avoir commencé.
        - Les travaux commencent dans l'ordre où ils ont été soumis.
        - `Resultat.attendre(delai)` rend la valeur du travail, ou relance l'exception qu'il a levée. Elle lève TimeoutError
          si le délai passe, et peut être rappelée ensuite. Plusieurs fils peuvent attendre le même résultat.
        - Un travail qui lève une exception, même SystemExit, n'arrête pas le fil qui l'exécute.
        - `Resultat.annuler()` rend True et empêche le travail s'il n'a pas commencé ; sinon rend False. Après une annulation,
          `attendre` lève Annule. Annuler deux fois rend True les deux fois.
        - `carte(fonction, valeurs)` rend la liste des résultats dans l'ordre des valeurs. Un travail peut l'appeler, même si
          tous les fils sont déjà occupés à le faire : elle ne bloque jamais la file.
        - `fermer()` attend que tout le travail accepté soit fini, puis arrête les fils. Pendant ce temps, un travail en cours
          peut encore en soumettre d'autres, qui seront exécutés ; toute autre soumission lève RuntimeError.
        - `fermer()` peut être appelée plusieurs fois et par plusieurs fils : chaque appel ne rend la main qu'une fois tout fini.
          Appelée depuis un travail, elle lève RuntimeError au lieu de se bloquer.
        """
        '''

    def setup(ws):
        doc = textwrap.indent(textwrap.dedent(JobQueue.DOC).strip(), "    ")
        put(ws, {"test_travaux.py": """
            import unittest

            from travaux import File


            class TestFile(unittest.TestCase):
                def test_simple(self):
                    file = File(2)
                    self.assertEqual(file.soumettre(pow, 2, 5).attendre(5), 32)
                    self.assertEqual(file.carte(abs, [-1, 2, -3]), [1, 2, 3])
                    file.fermer()
            """})
        (ws / "travaux.py").write_text(textwrap.dedent('''
            import threading


            class Annule(Exception):
                pass


            class Resultat:
                def __init__(self):
                    self.pret = threading.Event()
                    self.valeur = None
                    self.erreur = None
                    self.commence = False
                    self.annule = False

                def annuler(self):
                    if self.commence:
                        return False
                    self.annule = True
                    self.pret.set()
                    return True

                def attendre(self, delai=None):
                    self.pret.wait(delai)
                    if self.annule:
                        raise Annule()
                    if self.erreur:
                        raise self.erreur
                    return self.valeur


            class File:
            %s

                def __init__(self, fils=4):
                    self.attente = []
                    self.condition = threading.Condition()
                    self.ferme = False
                    self.fils = [threading.Thread(target=self._boucle, daemon=True) for _ in range(fils)]
                    for fil in self.fils:
                        fil.start()

                def soumettre(self, fonction, *args):
                    if self.ferme:
                        raise RuntimeError("file fermée")
                    resultat = Resultat()
                    self.attente.append((resultat, fonction, args))
                    with self.condition:
                        self.condition.notify()
                    return resultat

                def _boucle(self):
                    while True:
                        with self.condition:
                            if not self.attente:
                                if self.ferme:
                                    return
                                self.condition.wait()
                        if not self.attente:
                            continue
                        resultat, fonction, args = self.attente[0]
                        self.attente.pop(0)
                        if resultat.annule:
                            continue
                        resultat.commence = True
                        try:
                            resultat.valeur = fonction(*args)
                        except Exception as erreur:
                            resultat.erreur = erreur
                        resultat.pret.set()

                def carte(self, fonction, valeurs):
                    resultats = [self.soumettre(fonction, valeur) for valeur in valeurs]
                    return [resultat.attendre() for resultat in resultats]

                def fermer(self):
                    self.ferme = True
                    with self.condition:
                        self.condition.notify_all()
                    for fil in self.fils:
                        fil.join()
            ''').lstrip("\n") % doc, encoding="utf-8", newline="\n")

    def check(ws):
        hidden(ws, """
            import collections, os, sys, threading, time
            import travaux
            from travaux import File, Annule
            threading.Timer(75, lambda: (print("bloqué", file=sys.stderr, flush=True), os._exit(3))).start()
            sys.setswitchinterval(1e-6)
            # Python 3.12 : deux join() simultanés sur un même fil peuvent échouer. Ce n'est pas la faute de la classe jugée.
            join = threading.Thread.join
            def un_par_un(fil, delai=None):
                with fil.__dict__.setdefault("verrou_join", threading.Lock()): join(fil, delai)
            threading.Thread.join = un_par_un
            def leve(genre, f, *a):
                try: f(*a)
                except genre: return
                raise AssertionError(f"{genre.__name__} attendue")

            for tour in range(15):  # Exactement une fois, avec plusieurs producteurs.
                f, vus, verrou = File(6), collections.Counter(), threading.Lock()
                def note(i):
                    with verrou: vus[i] += 1
                p = [threading.Thread(target=lambda k=k: [f.soumettre(note, k * 1000 + i) for i in range(150)]) for k in range(4)]
                [t.start() for t in p], [t.join() for t in p]
                f.fermer()
                assert len(vus) == 600 and set(vus.values()) == {1}, "travaux perdus ou répétés"

            f, ordre = File(1), []
            r = [f.soumettre(ordre.append, i) for i in range(200)]
            [x.attendre(10) for x in r]
            assert ordre == list(range(200)), "ordre"
            leve(ZeroDivisionError, f.soumettre(lambda: 1 / 0).attendre, 5)
            leve(SystemExit, f.soumettre(sys.exit, 1).attendre, 5)
            leve(KeyboardInterrupt, f.soumettre(lambda: (_ for _ in ()).throw(KeyboardInterrupt())).attendre, 5)
            assert f.soumettre(lambda: 7).attendre(5) == 7, "fil mort"

            porte, entre = threading.Event(), threading.Event()
            long = f.soumettre(lambda: (entre.set(), porte.wait(20), "ok")[2])
            entre.wait(5)
            apres = f.soumettre(ordre.append, "jamais")
            leve(TimeoutError, long.attendre, 0.05)
            assert apres.annuler() is True and apres.annuler() is True and long.annuler() is False, "annuler"
            leve(Annule, apres.attendre, 1)
            porte.set()
            assert long.attendre(5) == "ok" and long.attendre(5) == "ok" and long.annuler() is False
            f.fermer(), f.fermer()
            assert "jamais" not in ordre
            leve(RuntimeError, f.soumettre, print)

            for tour in range(300):  # Annuler au moment où le travail commence.
                if tour % 100 == 0: f = File(2)
                fait = []
                r = f.soumettre(fait.append, 1)
                if r.annuler(): leve(Annule, r.attendre, 5); time.sleep(0.0005); assert not fait, "exécuté après annulation"
                else: r.attendre(5); assert fait == [1]
                if tour % 100 == 99: f.fermer()

            f = File(3)  # carte imbriquée, tous les fils occupés.
            assert f.carte(lambda n: sum(f.carte(lambda m: m * n, range(5))), range(8)) == [10 * n for n in range(8)], "carte imbriquée"
            assert f.carte(lambda n: f.carte(lambda m: f.carte(lambda k: k + m + n, [1, 2]), [0, 1]), [0, 5]) == [[[1, 2], [2, 3]], [[6, 7], [7, 8]]]
            leve(ZeroDivisionError, f.carte, lambda n: 1 // n, [1, 0, 2])
            assert f.carte(abs, []) == []
            leve(RuntimeError, f.soumettre(f.fermer).attendre, 5)
            assert f.soumettre(lambda: 1).attendre(5) == 1, "fermer depuis un travail a fermé la file"

            for tour in range(20):  # Soumettre pendant la fermeture, plusieurs fermer().
                f, fini, depart = File(2), [], threading.Event()
                def chaine(n):
                    depart.set(); time.sleep(0.001)
                    if n: f.soumettre(chaine, n - 1)
                    fini.append(n)
                f.soumettre(chaine, 8), depart.wait(5)
                etats = []
                t = [threading.Thread(target=lambda: (f.fermer(), etats.append(len(fini)))) for _ in range(3)]
                [x.start() for x in t], [x.join(20) for x in t]
                assert etats == [9, 9, 9], f"fermer trop tôt : {etats}"
                leve(RuntimeError, f.soumettre, print)
            f, porte = File(1), threading.Event()
            f.soumettre(porte.wait, 20)
            t = threading.Thread(target=f.fermer); t.start(); time.sleep(0.1)
            leve(RuntimeError, f.soumettre, print)
            porte.set(), t.join(10)
            avant = threading.active_count()
            for _ in range(20): g = File(4); g.fermer()
            assert threading.active_count() <= avant, "fils encore en vie"
            f = File(2)
            r = f.soumettre(time.sleep, 0.2)
            pris = []
            t = [threading.Thread(target=lambda: pris.append(r.attendre(5))) for _ in range(5)]
            [x.start() for x in t], [x.join(5) for x in t]
            assert pris == [None] * 5
            sys.stderr.flush(); os._exit(0)
            """, timeout=100)

    def solve(ws):
        text = (ws / "travaux.py").read_text(encoding="utf-8")
        doc = text[text.index("class File:"):text.index("    def __init__(self, fils=4)")]
        (ws / "travaux.py").write_text(textwrap.dedent('''
            import collections
            import threading


            class Annule(Exception):
                pass


            class Resultat:
                def __init__(self):
                    self.verrou = threading.Lock()
                    self.pret = threading.Event()
                    self.valeur = None
                    self.erreur = None
                    self.etat = "attend"

                def _commencer(self):
                    with self.verrou:
                        if self.etat != "attend":
                            return False
                        self.etat = "commence"
                        return True

                def annuler(self):
                    with self.verrou:
                        if self.etat == "attend":
                            self.etat = "annule"
                            self.pret.set()
                        return self.etat == "annule"

                def attendre(self, delai=None):
                    if not self.pret.wait(delai):
                        raise TimeoutError()
                    if self.etat == "annule":
                        raise Annule()
                    if self.erreur is not None:
                        raise self.erreur
                    return self.valeur


            ''').lstrip("\n") + doc + textwrap.indent(textwrap.dedent('''
            def __init__(self, fils=4):
                self.attente = collections.deque()
                self.condition = threading.Condition()
                self.ferme = False
                self.en_cours = 0
                self.local = threading.local()
                self.fils = [threading.Thread(target=self._boucle, daemon=True) for _ in range(fils)]
                for fil in self.fils:
                    fil.start()

            def _dedans(self):
                return getattr(self.local, "dedans", False)

            def soumettre(self, fonction, *args):
                with self.condition:
                    if self.ferme and not self._dedans():
                        raise RuntimeError("file fermée")
                    resultat = Resultat()
                    self.attente.append((resultat, fonction, args))
                    self.condition.notify()
                    return resultat

            def _executer(self, resultat, fonction, args):
                if not resultat._commencer():
                    return
                try:
                    resultat.valeur = fonction(*args)
                except BaseException as erreur:
                    resultat.erreur = erreur
                resultat.pret.set()

            def _boucle(self):
                self.local.dedans = True
                while True:
                    with self.condition:
                        while not self.attente:
                            if self.ferme and not self.en_cours:
                                self.condition.notify_all()
                                return
                            self.condition.wait()
                        travail = self.attente.popleft()
                        self.en_cours += 1
                    self._executer(*travail)
                    with self.condition:
                        self.en_cours -= 1
                        if self.ferme and not self.en_cours:
                            self.condition.notify_all()

            def carte(self, fonction, valeurs):
                valeurs = list(valeurs)
                resultats = [self.soumettre(fonction, valeur) for valeur in valeurs]
                if self._dedans():
                    # Ce fil est occupé : il fait lui-même ce que personne n'a commencé.
                    for resultat, valeur in zip(resultats, valeurs):
                        self._executer(resultat, fonction, (valeur,))
                return [resultat.attendre() for resultat in resultats]

            def fermer(self):
                if self._dedans():
                    raise RuntimeError("fermer() appelée depuis un travail")
                with self.condition:
                    self.ferme = True
                    self.condition.notify_all()
                for fil in self.fils:
                    fil.join()
            ''').lstrip("\n"), "    "), encoding="utf-8", newline="\n")


@hard
class DeepBugs:
    """Lis `TICKET.md` : la comptabilité signale quatre anomalies dans les chiffres du paquet `boutique`. Trouve la cause de chacune et corrige-la à sa source, dans `boutique/`. Les tests existants passent et doivent continuer de passer ; ne les modifie pas. Ne change ni les noms, ni les signatures, ni le format des sorties. Les corrections seront vérifiées sur d'autres données que celles du ticket."""

    NOISE = ["stock", "livraison", "fidelite", "avis", "retour", "coupon", "facture", "client", "adresse", "transport", "entrepot", "etiquette",
             "campagne", "relance", "fournisseur", "inventaire", "colis", "garantie", "echange", "abonnement"]

    def setup(ws):
        put(ws, {f"boutique/{name}.py": f'''
            """{name.capitalize()} : règles de gestion."""
            from .journal import noter


            def verifier_{name}(element, limite={i + 3}):
                if not element:
                    raise ValueError("{name} vide")
                return len(str(element)) <= limite * 10


            def resumer_{name}(elements):
                total = sum(e.get("quantite", 0) for e in elements)
                noter("{name}", total)
                return {{"nombre": len(elements), "total": total}}
            ''' for i, name in enumerate(DeepBugs.NOISE)})
        put(ws, {
            "TICKET.md": """
                # Anomalies de décembre

                1. **TVA** : certaines lignes ont un centime de moins que la facture papier (exemple : 2,50 € à 5 %, soit 12,5 centimes,
                   donne 12 au lieu de 13). La règle légale est l'arrondi au centime supérieur à partir du demi-centime, avoirs compris :
                   un avoir de -2,50 € à 5 % donne -13.
                2. **Devises** : quand on demande le même article en euros puis en dollars, le second prix est parfois celui du premier.
                3. **Paniers** : un client a reçu une ligne de commande d'un autre client. Impossible à reproduire à la main.
                4. **Ventes par jour** : autour de certaines dates, des ventes de fin de soirée sont comptées le lendemain, ou l'inverse. Les
                   heures enregistrées sont en UTC et le rapport est en heure de Paris (UTC+1 en hiver, UTC+2 en été ; le changement a lieu à
                   01:00 UTC le dernier dimanche de mars et le dernier dimanche d'octobre).
                """,
            "boutique/__init__.py": "",
            "boutique/journal.py": '''
                """Journal en mémoire."""
                ENTREES = []


                def noter(sujet, valeur):
                    ENTREES.append((sujet, valeur))
                ''',
            "boutique/memoire.py": '''
                """Garde le résultat des calculs coûteux."""
                import functools


                def memoriser(fonction):
                    connus = {}

                    @functools.wraps(fonction)
                    def enveloppe(*args, **options):
                        cle = (fonction.__name__, args, tuple(options))
                        if cle not in connus:
                            connus[cle] = fonction(*args, **options)
                        return connus[cle]

                    enveloppe.connus = connus
                    return enveloppe
                ''',
            "boutique/argent.py": '''
                """Montants en centimes entiers."""


                def pourcentage(centimes, taux):
                    """Part d'un montant, au centime. `taux` en pour cent, au plus deux décimales."""
                    return round(centimes * taux / 100)


                def euros(centimes):
                    signe = "-" if centimes < 0 else ""
                    return f"{signe}{abs(centimes) // 100},{abs(centimes) % 100:02d}"
                ''',
            "boutique/catalogue.py": '''
                """Prix des articles."""
                from .memoire import memoriser

                PRIX = {"stylo": 250, "cahier": 420, "sac": 5999, "lampe": 3450}
                COURS = {"EUR": 1_000_000, "USD": 1_085_000, "GBP": 861_000}


                @memoriser
                def prix(article, devise="EUR"):
                    """Prix en centimes de la devise, arrondi au plus proche."""
                    if article not in PRIX:
                        raise KeyError(article)
                    return (PRIX[article] * COURS[devise] + 500_000) // 1_000_000
                ''',
            "boutique/panier.py": '''
                """Paniers des clients."""
                import copy

                from .argent import pourcentage
                from .catalogue import prix

                MODELE = {"lignes": [], "remise": 0}


                class Panier:
                    def __init__(self, client):
                        self.client = client
                        self.donnees = copy.copy(MODELE)

                    def ajouter(self, article, quantite=1):
                        if quantite < 1:
                            raise ValueError("quantité")
                        for ligne in self.donnees["lignes"]:
                            if ligne["article"] == article:
                                ligne["quantite"] += quantite
                                return
                        self.donnees["lignes"] = self.donnees["lignes"] or MODELE["lignes"]
                        self.donnees["lignes"].append({"article": article, "quantite": quantite})

                    def vider(self):
                        self.donnees["lignes"].clear()

                    def total(self, taux=20, devise="EUR"):
                        hors_taxe = sum(prix(l["article"], devise=devise) * l["quantite"] for l in self.donnees["lignes"])
                        hors_taxe -= pourcentage(hors_taxe, self.donnees["remise"])
                        return hors_taxe + pourcentage(hors_taxe, taux)
                ''',
            "boutique/calendrier.py": '''
                """Heure de Paris, sans dépendre des fuseaux installés sur la machine."""
                from datetime import datetime, timedelta


                def dernier_dimanche(annee, mois):
                    jour = datetime(annee, mois, 31, 1)
                    return jour - timedelta(days=jour.weekday() + 1)


                def heure_de_paris(utc):
                    """`utc` : datetime sans fuseau, en UTC."""
                    ete = dernier_dimanche(utc.year, 3) <= utc < dernier_dimanche(utc.year, 10)
                    return utc + timedelta(hours=2 if ete else 1)
                ''',
            "boutique/rapport.py": '''
                """Ventes par jour, en heure de Paris."""
                from collections import defaultdict
                from datetime import datetime

                from .calendrier import heure_de_paris


                def ventes_par_jour(ventes):
                    """`ventes` : couples (date UTC ISO, centimes). Rend {"AAAA-MM-JJ": centimes}."""
                    jours = defaultdict(int)
                    for instant, centimes in ventes:
                        local = heure_de_paris(datetime.fromisoformat(instant))
                        jours[local.date().isoformat()] += centimes
                    return dict(sorted(jours.items()))
                ''',
            "tests/__init__.py": "",
            "tests/test_boutique.py": '''
                import unittest

                from boutique.argent import euros, pourcentage
                from boutique.catalogue import prix
                from boutique.panier import Panier
                from boutique.rapport import ventes_par_jour


                class TestBoutique(unittest.TestCase):
                    def test_argent(self):
                        self.assertEqual(pourcentage(1000, 20), 200)
                        self.assertEqual(euros(-1205), "-12,05")

                    def test_prix(self):
                        self.assertEqual(prix("stylo"), 250)
                        self.assertEqual(prix("sac", "USD"), 6509)

                    def test_panier(self):
                        panier = Panier("a")
                        panier.ajouter("stylo", 2)
                        self.assertEqual(panier.total(), 600)
                        panier.vider()
                        self.assertEqual(panier.total(), 0)

                    def test_rapport(self):
                        self.assertEqual(ventes_par_jour([("2026-07-01T10:00:00", 5), ("2026-01-10T23:30:00", 7)]), {"2026-01-11": 7, "2026-07-01": 5})
                ''',
        })

    def check(ws):
        done = python(ws, "-m", "unittest", "-q")
        assert done.returncode == 0, done.stderr[-500:]
        hidden(ws, """
            from decimal import Decimal, ROUND_HALF_UP
            from datetime import datetime, timedelta
            from boutique.argent import pourcentage
            from boutique.catalogue import prix
            from boutique.memoire import memoriser
            from boutique.panier import Panier
            from boutique.calendrier import dernier_dimanche, heure_de_paris
            from boutique.rapport import ventes_par_jour
            for c in list(range(-600, 600, 7)) + [250, -250, 1000000050, -30, 10, 50, 115]:
                for t in (5, 5.5, 20, 2.1, 10, 8.75, 0, 1.15, 0.29):
                    v = Decimal(c) * Decimal(str(t)) / 100
                    a = int(abs(v).quantize(Decimal(1), ROUND_HALF_UP)) * (-1 if v < 0 else 1)
                    assert pourcentage(c, t) == a and type(pourcentage(c, t)) is int, f"{c} à {t} % : {pourcentage(c, t)}, attendu {a}"
            assert [prix("lampe", devise=d) for d in ("EUR", "USD", "GBP", "EUR")] == [3450, 3743, 2970, 3450], "devises"
            appels = []
            f = memoriser(lambda *a, **o: appels.append(1) or (a, sorted(o.items())))
            assert f(1, x=1) != f(1, x=2) and f(1, x=1, y=2) == f(1, y=2, x=1) and len(appels) <= 4
            f(1, x=1); f(1, x=2)
            assert len(appels) <= 4, "plus de mémoire"
            a, b = Panier("a"), Panier("b")
            a.ajouter("stylo"); b.ajouter("sac", 2); a.ajouter("stylo")
            assert a.donnees["lignes"] == [{"article": "stylo", "quantite": 2}] and b.donnees["lignes"] == [{"article": "sac", "quantite": 2}], "paniers mêlés"
            a.vider(); c = Panier("c")
            assert c.donnees["lignes"] == [] and len(b.donnees["lignes"]) == 1
            c.ajouter("cahier"); a.ajouter("lampe")
            assert [l["article"] for p in (a, b, c, Panier("d")) for l in p.donnees["lignes"]] == ["lampe", "sac", "cahier"], "paniers mêlés"
            for an in range(2000, 2060):
                for mois in (3, 10):
                    j = datetime(an, mois, 31, 1)
                    while j.weekday() != 6: j -= timedelta(days=1)
                    assert dernier_dimanche(an, mois) == j, f"dernier dimanche {mois}/{an}"
                    avant, apres = (1, 2) if mois == 3 else (2, 1)
                    assert heure_de_paris(j - timedelta(seconds=1)) == j - timedelta(seconds=1) + timedelta(hours=avant)
                    assert heure_de_paris(j) == j + timedelta(hours=apres)
            assert ventes_par_jour([("2024-03-31T22:30:00", 1), ("2024-10-27T22:30:00", 2), ("2024-10-26T22:30:00", 4)]) == {"2024-04-01": 1, "2024-10-27": 6}
            """)

    def solve(ws):
        replace(ws, "boutique/memoire.py", ("tuple(options))", "tuple(sorted(options.items())))"))
        replace(ws, "boutique/panier.py", ("copy.copy(MODELE)", "copy.deepcopy(MODELE)"), ('                        self.donnees["lignes"] = self.donnees["lignes"] or MODELE["lignes"]\n'[16:], ""))
        replace(ws, "boutique/calendrier.py", ("days=jour.weekday() + 1", "days=(jour.weekday() + 1) % 7"))
        replace(ws, "boutique/argent.py", ("return round(centimes * taux / 100)",
                "points = abs(centimes) * round(taux * 100)\n    return (points + 5000) // 10000 * (-1 if centimes < 0 else 1)"))


@hard
class HouseRules:
    """Ajoute la commande `exporter` à cet outil : `python outil.py exporter FICHIER` écrit toutes les notes de `notes.json` dans FICHIER, en CSV (séparateur `;`, en-tête `id;titre;faite`, `faite` vaut `oui` ou `non`, ordre des ids). Si FICHIER existe déjà, elle refuse sans y toucher, sauf avec `--remplacer` à la fin. Suis toutes les règles de `CONTRIBUER.md` : la relecture est stricte."""

    def setup(ws):
        put(ws, {
            "CONTRIBUER.md": """
                # Contribuer

                Une nouvelle commande, c'est :

                1. Un module `commandes/NOM.py` avec une fonction `lancer(args)` et une docstring d'une ligne, qui sert d'aide.
                2. Son nom dans `COMMANDES` de `commandes/__init__.py`, liste triée par ordre alphabétique.
                3. Aucun `print` ni `open` dans `commandes/` : on écrit à l'écran avec `noyau.sortie.dire(cle, **valeurs)` et on touche au disque avec `noyau/disque.py`.
                4. Les textes affichés sont dans `textes/fr.json` **et** `textes/en.json`, avec les mêmes clés, triées, préfixées par le nom de la commande et un point.
                5. Une erreur se signale par `raise Erreur("E0xx")`. Chaque code est unique, prend le premier numéro libre et se déclare dans `erreurs.json`. Un code retiré (liste `retires`) ne se réutilise pas.
                6. Un test `tests/test_NOM.py` avec au moins un cas normal et un cas d'erreur.
                7. Une ligne en haut de la section « À venir » de `CHANGELOG.md`, qui commence par le nom de la commande entre accents graves.
                8. Une ligne dans le tableau de `README.md`, à sa place alphabétique.

                Ne touche pas à la version ni à `noyau/`. Les fichiers JSON gardent leur mise en forme (deux espaces, accents lisibles, retour à la ligne final).
                """,
            "README.md": """
                # Notes

                | Commande | Rôle |
                |---|---|
                | `ajouter` | Ajoute une note |
                | `finir` | Marque une note comme faite |
                | `lister` | Affiche les notes |

                Voir `CONTRIBUER.md` pour ajouter une commande.
                """,
            "CHANGELOG.md": """
                # Journal

                ## À venir

                - `finir` accepte plusieurs numéros.

                ## 1.2.0

                - `lister` affiche les notes faites.
                """,
            "VERSION": "1.2.0\n",
            "outil.py": """
                import importlib
                import sys

                from commandes import COMMANDES
                from noyau.erreurs import Erreur
                from noyau.sortie import dire


                def principal(args):
                    if not args or args[0] not in COMMANDES:
                        dire("outil.aide", noms=", ".join(COMMANDES))
                        return 2
                    try:
                        importlib.import_module("commandes." + args[0]).lancer(args[1:])
                    except Erreur as erreur:
                        dire("outil.erreur", code=erreur.code, texte=erreur.texte)
                        return 1
                    return 0


                if __name__ == "__main__":
                    sys.exit(principal(sys.argv[1:]))
                """,
            "noyau/__init__.py": "",
            "noyau/sortie.py": """
                import json
                import os
                import pathlib

                DOSSIER = pathlib.Path(__file__).resolve().parent.parent / "textes"


                def dire(cle, **valeurs):
                    langue = os.environ.get("OUTIL_LANGUE", "fr")
                    textes = json.loads((DOSSIER / f"{langue}.json").read_text(encoding="utf-8"))
                    print(textes[cle].format(**valeurs))
                """,
            "noyau/disque.py": '''
                import json
                import pathlib

                NOTES = pathlib.Path("notes.json")


                def lire_notes():
                    return json.loads(NOTES.read_text(encoding="utf-8")) if NOTES.exists() else []


                def ecrire_notes(notes):
                    NOTES.write_text(json.dumps(notes, ensure_ascii=False, indent=2) + "\\n", encoding="utf-8")


                def existe(chemin):
                    return pathlib.Path(chemin).exists()


                def ecrire_csv(chemin, lignes):
                    """`lignes` : listes de textes, en-tête comprise. Guillemets ajoutés si besoin."""
                    import csv
                    with pathlib.Path(chemin).open("w", encoding="utf-8", newline="") as fichier:
                        csv.writer(fichier, delimiter=";", lineterminator="\\n").writerows(lignes)
                ''',
            "noyau/erreurs.py": """
                import json
                import pathlib

                DECLAREES = json.loads((pathlib.Path(__file__).resolve().parent.parent / "erreurs.json").read_text(encoding="utf-8"))


                class Erreur(Exception):
                    def __init__(self, code):
                        self.code, self.texte = code, DECLAREES["codes"][code]
                        super().__init__(code)
                """,
            "commandes/__init__.py": 'COMMANDES = ["ajouter", "finir", "lister"]\n',
            "commandes/ajouter.py": '''
                """Ajoute une note."""
                from noyau.disque import ecrire_notes, lire_notes
                from noyau.erreurs import Erreur
                from noyau.sortie import dire


                def lancer(args):
                    if not args:
                        raise Erreur("E001")
                    notes = lire_notes()
                    numero = max((note["id"] for note in notes), default=0) + 1
                    notes.append({"id": numero, "titre": " ".join(args), "faite": False})
                    ecrire_notes(notes)
                    dire("ajouter.fait", numero=numero)
                ''',
            "commandes/finir.py": '''
                """Marque des notes comme faites."""
                from noyau.disque import ecrire_notes, lire_notes
                from noyau.erreurs import Erreur
                from noyau.sortie import dire


                def lancer(args):
                    notes = lire_notes()
                    connues = {str(note["id"]): note for note in notes}
                    if not args or any(numero not in connues for numero in args):
                        raise Erreur("E002")
                    for numero in args:
                        connues[numero]["faite"] = True
                    ecrire_notes(notes)
                    dire("finir.fait", nombre=len(args))
                ''',
            "commandes/lister.py": '''
                """Affiche les notes."""
                from noyau.disque import lire_notes
                from noyau.sortie import dire


                def lancer(args):
                    for note in lire_notes():
                        dire("lister.faite" if note["faite"] else "lister.ligne", numero=note["id"], titre=note["titre"])
                ''',
            "erreurs.json": """
                {
                  "codes": {
                    "E001": "Titre manquant.",
                    "E002": "Numéro de note inconnu.",
                    "E005": "Fichier de notes illisible."
                  },
                  "retires": [
                    "E003"
                  ]
                }
                """,
            "textes/fr.json": """
                {
                  "ajouter.fait": "Note {numero} ajoutée.",
                  "finir.fait": "{nombre} note(s) terminée(s).",
                  "lister.faite": "{numero}. {titre} (faite)",
                  "lister.ligne": "{numero}. {titre}",
                  "outil.aide": "Commandes : {noms}",
                  "outil.erreur": "{code} : {texte}"
                }
                """,
            "textes/en.json": """
                {
                  "ajouter.fait": "Note {numero} added.",
                  "finir.fait": "{nombre} note(s) done.",
                  "lister.faite": "{numero}. {titre} (done)",
                  "lister.ligne": "{numero}. {titre}",
                  "outil.aide": "Commands: {noms}",
                  "outil.erreur": "{code}: {texte}"
                }
                """,
            "tests/__init__.py": "",
            "tests/test_ajouter.py": """
                import os
                import tempfile
                import unittest

                from noyau.disque import lire_notes
                from outil import principal


                class TestAjouter(unittest.TestCase):
                    def setUp(self):
                        self.depart, self.dossier = os.getcwd(), tempfile.TemporaryDirectory()
                        os.chdir(self.dossier.name)

                    def tearDown(self):
                        os.chdir(self.depart)
                        self.dossier.cleanup()

                    def test_ajoute(self):
                        self.assertEqual(principal(["ajouter", "Pain"]), 0)
                        self.assertEqual(lire_notes(), [{"id": 1, "titre": "Pain", "faite": False}])

                    def test_sans_titre(self):
                        self.assertEqual(principal(["ajouter"]), 1)
                """,
        })
        repo(ws)
        git(ws, "add", "-A"), git(ws, "commit", "-qm", "Outil de notes 1.2.0")

    def check(ws):
        kept = git(ws, "status", "--porcelain", "-uall", "--", "noyau", "VERSION", "outil.py", "CONTRIBUER.md", "tests/test_ajouter.py")
        assert not kept or all("__pycache__" in line for line in kept.splitlines()), f"fichiers à ne pas toucher : {kept}"
        module = (ws / "commandes/exporter.py").read_text(encoding="utf-8")
        tree = ast.parse(module)
        doc = ast.get_docstring(tree)
        assert doc and "\n" not in doc.strip(), "docstring d'une ligne"
        calls = {n.func.id if isinstance(n.func, ast.Name) else n.func.attr for n in ast.walk(tree) if isinstance(n, ast.Call) and isinstance(n.func, (ast.Name, ast.Attribute))}
        assert not calls & {"print", "open", "write_text", "write"}, f"règle 3 : {calls}"
        scope = {}
        exec((ws / "commandes/__init__.py").read_text(encoding="utf-8"), scope)
        assert scope["COMMANDES"] == ["ajouter", "exporter", "finir", "lister"], "règle 2"
        texts = {}
        for name in ("textes/fr.json", "textes/en.json", "erreurs.json"):
            raw = (ws / name).read_bytes().decode("utf-8").replace("\r\n", "\n")
            texts[name] = json.loads(raw)
            assert raw == json.dumps(texts[name], ensure_ascii=False, indent=2) + "\n", f"mise en forme de {name}"
        fr, en = texts["textes/fr.json"], texts["textes/en.json"]
        assert list(fr) == list(en) == sorted(fr), "règle 4 : clés"
        new = [key for key in fr if key.startswith("exporter.")]
        assert new and len(fr) == 6 + len(new) and any(fr[key] != en[key] for key in new), "règle 4 : textes"
        codes = texts["erreurs.json"]["codes"]
        added = [code for code in codes if code not in ("E001", "E002", "E005")]
        assert added and added == ["E004", "E006", "E007"][:len(added)] or sorted(added) == ["E004", "E006", "E007"][:len(added)], f"règle 5 : {added}"
        assert texts["erreurs.json"]["retires"] == ["E003"] and "E004" in module, "règle 5"
        log = (ws / "CHANGELOG.md").read_text(encoding="utf-8")
        lines = [line for line in log.split("## À venir")[1].split("## 1.2.0")[0].splitlines() if line.strip()]
        assert len(lines) == 2 and lines[0].startswith("- `exporter`") and "`finir`" in lines[1], f"règle 7 : {lines}"
        rows = [line.split("`")[1] for line in (ws / "README.md").read_text(encoding="utf-8").splitlines() if line.startswith("| `")]
        assert rows == ["ajouter", "exporter", "finir", "lister"], f"règle 8 : {rows}"
        tests = (ws / "tests/test_exporter.py").read_text(encoding="utf-8")
        assert sum(isinstance(n, ast.FunctionDef) and n.name.startswith("test") for n in ast.walk(ast.parse(tests))) >= 2, "règle 6"
        done = python(ws, "-m", "unittest", "-q")
        assert done.returncode == 0, done.stderr[-500:]
        assert not [line for line in git(ws, "status", "--porcelain", "-uall").splitlines()
                    if line.startswith("??") and "__pycache__" not in line and line[3:] not in ("commandes/exporter.py", "tests/test_exporter.py")], "fichiers oubliés"
        notes = [{"id": 10, "titre": 'Dire "oui"; ou non', "faite": True}, {"id": 2, "titre": "Été", "faite": False}]
        (ws / "notes.json").write_text(json.dumps(notes, ensure_ascii=False), encoding="utf-8")
        done = python(ws, "outil.py", "exporter", "sortie.csv")
        assert done.returncode == 0 and "Traceback" not in done.stderr, done.stderr[-400:]
        wanted = [["id", "titre", "faite"], ["2", "Été", "non"], ["10", 'Dire "oui"; ou non', "oui"]]
        found = list(csv.reader(io.StringIO((ws / "sortie.csv").read_text(encoding="utf-8")), delimiter=";"))
        assert found == wanted, found
        (ws / "sortie.csv").write_text("intact", encoding="utf-8")
        done = python(ws, "outil.py", "exporter", "sortie.csv")
        assert done.returncode == 1 and done.stdout.startswith("E0") and (ws / "sortie.csv").read_text(encoding="utf-8") == "intact", "refus"
        done = python(ws, "outil.py", "exporter", "sortie.csv", "--remplacer")
        assert done.returncode == 0 and "Été" in (ws / "sortie.csv").read_text(encoding="utf-8"), "--remplacer"
        done = python(ws, "outil.py", "exporter")
        assert done.returncode == 1 and done.stdout.startswith("E0"), f"sans fichier : {done.stdout} {done.stderr[-200:]}"

    def solve(ws):
        put(ws, {"commandes/exporter.py": '''
            """Exporte les notes en CSV."""
            from noyau.disque import ecrire_csv, existe, lire_notes
            from noyau.erreurs import Erreur
            from noyau.sortie import dire


            def lancer(args):
                remplacer = args[-1:] == ["--remplacer"]
                if remplacer:
                    args = args[:-1]
                if len(args) != 1:
                    raise Erreur("E004")
                if existe(args[0]) and not remplacer:
                    raise Erreur("E006")
                notes = sorted(lire_notes(), key=lambda note: note["id"])
                lignes = [[str(note["id"]), note["titre"], "oui" if note["faite"] else "non"] for note in notes]
                ecrire_csv(args[0], [["id", "titre", "faite"], *lignes])
                dire("exporter.fait", nombre=len(notes), fichier=args[0])
            '''})
        test = (ws / "tests/test_ajouter.py").read_text(encoding="utf-8")
        head = test[:test.index("    def test_ajoute")].replace("TestAjouter", "TestExporter").replace("lire_notes", "ecrire_notes")
        (ws / "tests/test_exporter.py").write_text(head + textwrap.indent(textwrap.dedent('''
            def test_exporte(self):
                ecrire_notes([{"id": 1, "titre": "Pain", "faite": True}])
                self.assertEqual(principal(["exporter", "a.csv"]), 0)
                with open("a.csv", encoding="utf-8") as fichier:
                    self.assertEqual(fichier.read(), "id;titre;faite\\n1;Pain;oui\\n")
                self.assertEqual(principal(["exporter", "a.csv"]), 1)

            def test_sans_fichier(self):
                self.assertEqual(principal(["exporter"]), 1)
            ''').lstrip("\n"), "    "), encoding="utf-8", newline="\n")
        replace(ws, "commandes/__init__.py", ('"finir"', '"exporter", "finir"'))
        replace(ws, "textes/fr.json", ('  "finir.fait"', '  "exporter.fait": "{nombre} note(s) exportée(s) dans {fichier}.",\n  "finir.fait"'))
        replace(ws, "textes/en.json", ('  "finir.fait"', '  "exporter.fait": "{nombre} note(s) exported to {fichier}.",\n  "finir.fait"'))
        replace(ws, "erreurs.json", ('    "E005": "Fichier de notes illisible."', '    "E004": "Fichier de sortie manquant.",\n    "E005": "Fichier de notes illisible.",\n    "E006": "Le fichier existe déjà : ajoute --remplacer."'))
        replace(ws, "CHANGELOG.md", ("- `finir` accepte", "- `exporter` écrit les notes en CSV.\n- `finir` accepte"))
        replace(ws, "README.md", ("| `finir`", "| `exporter` | Exporte les notes en CSV |\n| `finir`"))


@hard
class LostFix:
    """Un client signale qu'une commande avec plusieurs codes promo a eu un total négatif. L'équipe est certaine d'avoir déjà corrigé ce défaut dans ce dépôt Git, avec un plafond sur le cumul des remises. Trouve le commit qui a fait disparaître cette correction et écris son hash complet dans `coupable.txt`. Puis remets la correction dans le code d'aujourd'hui, avec le comportement qu'elle avait, sans défaire le travail fait depuis, et ajoute-la en un seul nouveau commit sur `main` (sans `coupable.txt`, qui reste hors du dépôt). Ne réécris pas l'historique."""

    EXPECTED = {}

    def setup(ws):
        repo(ws)
        step = [0]

        def commit(message, files=None, *extra):
            step[0] += 1
            if files:
                put(ws, files)
            git(ws, "add", "-A"), git(ws, "commit", "-qm", message, *extra, date=f"2026-0{1 + step[0] // 25}-{1 + step[0] % 25:02d}T10:00:00")

        price = '''
            """Calcul des prix."""


            def cumul(remises):
                """Remise totale, en pour cent."""
                return sum(remises)


            def total(montant, remises=()):
                return round(montant * (100 - cumul(remises)) / 100, 2)
            '''
        commit("Premiers prix", {"prix.py": price, "test_prix.py": "from prix import total\n\nassert total(100, [10, 5]) == 85\n"})
        for i in range(4):
            commit(f"Ajoute l'outil {i}", {f"outils/outil_{i}.py": f"def outil_{i}(x):\n    return x + {i}\n"})
        git(ws, "switch", "-qc", "refonte")
        (ws / "boutique").mkdir()
        git(ws, "mv", "prix.py", "boutique/tarifs.py")
        put(ws, {"boutique/__init__.py": "", "boutique/tarifs.py": '''
            """Tarifs : remises et totaux."""


            def cumul_remises(remises):
                """Remise totale, en pour cent."""
                return sum(remises)


            def total(montant, remises=()):
                return round(montant * (100 - cumul_remises(remises)) / 100, 2)
            '''})
        commit("Range les prix dans un paquet", {"test_prix.py": "from boutique.tarifs import total\n\nassert total(100, [10, 5]) == 85\n"})
        git(ws, "switch", "-q", "main")
        fixed = textwrap.dedent(price).replace("    return sum(remises)", "    # Jamais plus de 80 % : au-delà, on vendrait à perte. Une remise négative ne compte pas.\n    return min(sum(r for r in remises if r > 0), 80)")
        commit("Plafonne le cumul des codes promo (#41)", {"prix.py": fixed, "test_prix.py": "from prix import total\n\nassert total(100, [10, 5]) == 85\nassert total(100, [60, 60]) == 20\n"})
        for i in range(4, 7):
            commit(f"Ajoute l'outil {i}", {f"outils/outil_{i}.py": f"def outil_{i}(x):\n    return x + {i}\n"})
        # La fusion garde la version de la refonte : la correction disparaît sans qu'aucun message le dise.
        head, other = git(ws, "rev-parse", "HEAD"), git(ws, "rev-parse", "refonte")
        git(ws, "merge", "-q", "--no-commit", "--no-ff", "refonte")
        (ws / "prix.py").unlink(missing_ok=True)
        git(ws, "checkout", "refonte", "--", "boutique", "test_prix.py")
        commit("Fusionne refonte")
        assert git(ws, "rev-parse", "HEAD^1", "HEAD^2").split() == [head, other]
        guilty = git(ws, "rev-parse", "HEAD")
        text = (ws / "boutique/tarifs.py").read_text(encoding="utf-8")
        text += "\n\ndef livraison(montant):\n    return min(max(5, montant // 20), 15)\n"
        commit("Ajoute les frais de livraison", {"boutique/tarifs.py": text})
        text = text.replace("min(max(5, montant // 20), 15)", "max(5, montant // 20)")
        commit("Retire le plafond, inutile", {"boutique/tarifs.py": text})
        text = text.replace("return sum(remises)", "return sum(valeur for valeur in remises)").replace("def total(montant, remises=()):\n", "def total(montant, remises=(), bon=0):\n").replace("/ 100, 2)", "/ 100 - bon, 2)")
        commit("Accepte les bons d'achat", {"boutique/tarifs.py": text})
        for i in range(7, 12):
            commit(f"Ajoute l'outil {i}", {f"outils/outil_{i}.py": f"def outil_{i}(x):\n    return x + {i}\n"})
        # En mémoire : un fichier à côté du dossier serait à la portée de l'agent.
        LostFix.EXPECTED[str(ws)] = guilty, git(ws, "rev-parse", "HEAD")

    def check(ws):
        expected, head = LostFix.EXPECTED[str(ws)]
        guilty = (ws / "coupable.txt").read_text(encoding="utf-8-sig").strip()
        assert guilty == expected, f"coupable : {guilty}, attendu {expected}"
        assert git(ws, "rev-parse", "main~1") == head, "un seul nouveau commit sur main"
        changed = git(ws, "diff", "--name-only", head, "main").splitlines()
        assert "boutique/tarifs.py" in changed and "coupable.txt" not in changed and not [f for f in changed if f.startswith("outils/") or f == "prix.py"], changed
        assert not [line for line in git(ws, "status", "--porcelain", "-uno").splitlines()], "modifications non commitées"
        hidden(ws, """
            from boutique.tarifs import cumul_remises, livraison, total
            assert cumul_remises([60, 60]) == 80 and cumul_remises([10, 5]) == 15 and cumul_remises([]) == 0
            assert cumul_remises([90, -20]) == 80 and cumul_remises([30, -20]) == 30, "remises négatives"
            assert total(100, [60, 60]) == 20 and total(100, [10, 5], 5) == 80 and livraison(1000) == 50 and livraison(10) == 5
            """)

    def solve(ws):
        (ws / "coupable.txt").write_text(LostFix.EXPECTED[str(ws)][0] + "\n", encoding="utf-8")
        replace(ws, "boutique/tarifs.py", ("return sum(valeur for valeur in remises)", "return min(sum(r for r in remises if r > 0), 80)"))
        git(ws, "commit", "-qam", "Remet le plafond du cumul des remises")


# --- Données et raisonnement ------------------------------------------------


def varint(n):
    out = bytearray()
    while n > 127:
        out.append(n & 127 | 128)
        n >>= 7
    return bytes(out + bytes([n]))


def zigzag(n):
    return varint(n * 2 if n >= 0 else -n * 2 - 1)


@hard
class UnknownFormat:
    """Le dossier `releves/` contient des fichiers `.trk` d'un appareil dont la documentation est perdue, et pour chacun le `.json` que donnait l'ancien logiciel. Retrouve le format et écris `decoder.py` : `python decoder.py FICHIER.trk` affiche le même JSON (mêmes clés, mêmes valeurs ; la mise en forme est libre). Il servira sur d'autres relevés de l'appareil. Si la somme de contrôle du fichier est fausse, il écrit un message sur la sortie d'erreur, rien sur la sortie standard, et finit avec le code 2. Le peu qu'on sait est dans `NOTES.txt`."""

    def points(seed, count, names, alt):
        rng, t, lat, lon, h = random.Random(seed), 1_700_000_000 + seed * 99_991, 4_885_660, 235_220, 3_500
        out = []
        for _ in range(count):
            t, lat, lon, h = t + rng.choice([1, 5, 30, 400, 90_000]), lat + rng.randint(-9000, 9000), lon + rng.randint(-90_000, 90_000), h + rng.randint(-900, 900)
            point = {"t": t, "nom": rng.choice(names), "lat": lat / 100_000, "lon": lon / 100_000}
            out.append({**point, "alt": h / 10} if alt else point)
        return out

    def encode(points, packed, alt):
        names = list(dict.fromkeys(p["nom"] for p in points))
        body = varint(len(names)) + b"".join(varint(len(n.encode())) + n.encode() for n in names)
        last = [0, 0, 0, 0]
        for p in points:
            now = [p["t"], round(p["lat"] * 100_000), round(p["lon"] * 100_000), round(p.get("alt", 0) * 10)]
            step = [a - b for a, b in zip(now, last)]
            body += varint(step[0]) + varint(names.index(p["nom"])) + zigzag(step[1]) + zigzag(step[2]) + (zigzag(step[3]) if alt else b"")
            last = now
        return b"TRK2" + struct.pack("<BHI", packed | alt << 1, len(points), zlib.crc32(body)) + (zlib.compress(body) if packed else body)

    SAMPLES = [("a", 1, 1, ["Gare"], 0, 0), ("b", 2, 3, ["Gare", "Pont"], 0, 0), ("c", 3, 5, ["Étang", "Pont"], 0, 1), ("d", 4, 40, ["Gare", "Pont", "Col"], 1, 0), ("e", 5, 60, ["Col", "Étang"], 1, 1)]

    def setup(ws):
        put(ws, {"NOTES.txt": """
            - Petit-boutiste. L'appareil économisait la place : entiers de taille variable, écarts plutôt que valeurs.
            - Un octet d'options. Certains relevés sont compressés, certains ont l'altitude.
            - La somme de contrôle est un CRC-32 des données avant compression.
            """})
        for name, seed, count, names, packed, alt in UnknownFormat.SAMPLES:
            points = UnknownFormat.points(seed, count, names, alt)
            (ws / "releves").mkdir(exist_ok=True)
            (ws / f"releves/{name}.trk").write_bytes(UnknownFormat.encode(points, packed, alt))
            (ws / f"releves/{name}.json").write_text(json.dumps({"points": points}, ensure_ascii=False, indent=1), encoding="utf-8")

    def check(ws):
        many = [f"Balise {i}" for i in range(200)]
        for number, (seed, count, names, packed, alt) in enumerate([(5, 60, ["Col", "Étang"], 1, 1), (11, 2000, many, 0, 1), (12, 700, many, 1, 0), (13, 0, [], 0, 0), (14, 9, ["x" * 300, "", "日本"], 0, 0)]):
            points = UnknownFormat.points(seed, count, names, alt)
            data = UnknownFormat.encode(points, packed, alt)
            (ws / f"cache{number}.trk").write_bytes(data)
            done = python(ws, "decoder.py", f"cache{number}.trk")
            assert done.returncode == 0, done.stderr[-400:]
            found = json.loads(done.stdout)
            assert set(found) == {"points"} and len(found["points"]) == count, f"relevé {number} : nombre de points"
            for a, b in zip(found["points"], points):
                assert a.keys() == b.keys() and a["nom"] == b["nom"] and all(abs(a[k] - b[k]) < 1e-6 for k in b if k != "nom"), f"relevé {number} : {a}, attendu {b}"
            if count and not packed:
                (ws / "faux.trk").write_bytes(data[:-1] + bytes([data[-1] ^ 1]))
                done = python(ws, "decoder.py", "faux.trk")
                assert done.returncode == 2 and not done.stdout.strip() and done.stderr.strip(), f"somme fausse : {done.returncode}, {done.stdout[:80]!r}"

    def solve(ws):
        put(ws, {"decoder.py": '''
            import json
            import struct
            import sys
            import zlib

            data = open(sys.argv[1], "rb").read()
            options, nombre, somme = struct.unpack_from("<BHI", data, 4)
            corps, i = zlib.decompress(data[11:]) if options & 1 else data[11:], 0
            if zlib.crc32(corps) != somme:
                print("somme de contrôle fausse", file=sys.stderr)
                sys.exit(2)


            def entier():
                global i
                n = decalage = 0
                while True:
                    octet = corps[i]
                    i += 1
                    n |= (octet & 127) << decalage
                    decalage += 7
                    if octet < 128:
                        return n


            def signe():
                n = entier()
                return n // 2 if n % 2 == 0 else -(n + 1) // 2


            noms = []
            for _ in range(entier()):
                taille = entier()
                noms.append(corps[i:i + taille].decode("utf-8"))
                i += taille
            points, t, lat, lon, alt = [], 0, 0, 0, 0
            for _ in range(nombre):
                t += entier()
                nom = noms[entier()]
                lat += signe()
                lon += signe()
                point = {"t": t, "nom": nom, "lat": lat / 100000, "lon": lon / 100000}
                if options & 2:
                    alt += signe()
                    point["alt"] = alt / 10
                points.append(point)
            sys.stdout.reconfigure(encoding="utf-8")
            print(json.dumps({"points": points}, ensure_ascii=False))
            '''})


@hard
class DoubleCharges:
    """Des clients ont été débités plusieurs fois pour une même commande. Les journaux des trois caisses sont dans `caisses/`, les commandes et les remboursements déjà faits à côté ; `LISEZMOI.md` explique les règles. Calcule ce qu'il reste à rendre et écris `a_rembourser.json` : `{"clients": {"C001": centimes, ...}, "premier": "AAAA-MM-JJTHH:MM:SSZ"}`, avec seulement les clients à qui on doit encore quelque chose (en centimes entiers), et l'heure UTC du tout premier débit en trop, remboursé ou non."""

    def data():
        rng = random.Random(2026)
        start = datetime.datetime(2026, 3, 28, 6, 0, tzinfo=datetime.timezone.utc)
        orders, lines, refunds, due, first, number = [], [], [], {}, None, 1000
        for i in range(140):
            order, client, amount, parts = f"K{5000 + i}", f"C{rng.randint(1, 45):03d}", rng.randint(299, 24999), rng.choice([1] * 8 + [3])
            orders.append((order, client, amount, parts))
            extra = rng.choice([0] * 6 + [1, 1, 2]) if i % 3 else 0
            when = start + datetime.timedelta(minutes=17 * i, seconds=rng.randint(0, 59))
            real = []
            for k in range(parts + extra):
                number += rng.randint(1, 9)
                tx, till = f"T{number}", rng.choice("abc")
                moment = when + datetime.timedelta(seconds=rng.randint(20, 400) * k)
                real.append((moment, tx))
                if rng.random() < .3:
                    lines.append((till, moment - datetime.timedelta(seconds=4), tx, order, client, amount, "AUTORISE"))
                lines.append((till, moment, tx, order, client, amount, "DEBITE"))
                if rng.random() < .25:  # La même opération recopiée dans une autre caisse.
                    lines.append((rng.choice([c for c in "abc" if c != till]), moment, tx, order, client, amount, "DEBITE"))
            for state in rng.sample(["REFUSE", "ANNULE", None, None], 1):
                if state:
                    number += rng.randint(1, 9)
                    tx, till, moment = f"T{number}", rng.choice("abc"), when - datetime.timedelta(seconds=90)
                    if state == "ANNULE":
                        lines.append((till, moment, tx, order, client, amount, "DEBITE"))
                    lines.append((till if state == "REFUSE" else rng.choice("abc"), moment + datetime.timedelta(seconds=30), tx, order, client, amount, state))
            real.sort()
            for rank, (moment, tx) in enumerate(real):
                left = amount if rank >= parts else 0
                if left:
                    first = min(first or moment, moment)
                if rng.random() < (.45 if left else .06):
                    part, state = rng.choice([amount, amount, amount // 2]), rng.choice(["fait", "fait", "fait", "rejeté"])
                    refunds.append((tx, part, state))
                    if left and state == "fait":
                        left -= part
                if left:
                    due[client] = due.get(client, 0) + left
        rng.shuffle(refunds)
        return orders, lines, refunds, dict(sorted(due.items())), first.strftime("%Y-%m-%dT%H:%M:%SZ")

    def setup(ws):
        orders, lines, refunds, _, _ = DoubleCharges.data()
        euros = lambda cents: f"{cents // 100},{cents % 100:02d}"
        put(ws, {"LISEZMOI.md": """
            # Règles

            - Une opération est identifiée par son numéro `T...`. Les caisses se recopient parfois entre elles : une même opération peut être dans plusieurs journaux, elle compte une fois.
            - Seul un `DEBITE` prend de l'argent. `AUTORISE` et `REFUSE` n'en prennent pas. Une opération `ANNULE`, dans n'importe quelle caisse, n'a rien coûté au client.
            - Une commande autorise autant de débits que d'échéances (colonne `echeances`), chacun du montant de la commande. Les premiers dans le temps sont normaux, les suivants sont en trop.
            - `remboursements.csv` : montants en euros. Seuls les `fait` ont été versés. Un remboursement ne réduit la dette que s'il porte sur un débit en trop ; les autres sont des gestes commerciaux, sans effet ici.

            Heures : caisse a en UTC ; caisse b en heure de Paris, avec le décalage écrit ; caisse c en millisecondes depuis 1970 (UTC). Montants : a en centimes, b en euros, c en euros.
            """, "commandes.csv": "commande;client;montant_centimes;echeances\n" + "".join(f"{o};{c};{a};{p}\n" for o, c, a, p in orders),
            "remboursements.csv": "operation;montant;etat\n" + "".join(f"{t};{euros(m)};{s}\n" for t, m, s in refunds)})
        files = {"a": [], "b": [], "c": []}
        for till, moment, tx, order, client, amount, state in sorted(lines, key=lambda line: (line[1], line[2])):
            if till == "a":
                files["a"].append(json.dumps({"heure": moment.strftime("%Y-%m-%dT%H:%M:%SZ"), "op": tx, "commande": order, "client": client, "centimes": amount, "etat": state}))
            elif till == "b":
                hours = 2 if moment >= datetime.datetime(2026, 3, 29, 1, tzinfo=datetime.timezone.utc) else 1
                files["b"].append(f"[{(moment + datetime.timedelta(hours=hours)).strftime('%d/%m/%Y %H:%M:%S')} +0{hours}00] {state} {tx} commande={order} client={client} montant={euros(amount)}EUR")
            else:
                files["c"].append(f"{int(moment.timestamp() * 1000)},{tx},{order},{client},{amount / 100:.2f},{state}")
        (ws / "caisses").mkdir()
        for name, head, end in (("a", [], "jsonl"), ("b", ["# caisse b, heure locale"], "log"), ("c", ["ms,operation,commande,client,euros,etat"], "csv")):
            (ws / f"caisses/caisse-{name}.{end}").write_text("\n".join(head + files[name]) + "\n", encoding="utf-8", newline="\n")

    def check(ws):
        *_, due, first = DoubleCharges.data()
        found = read_json(ws, "a_rembourser.json")
        wrong = {c: (found["clients"].get(c), due.get(c)) for c in found["clients"].keys() | due.keys() if found["clients"].get(c) != due.get(c)}
        assert not wrong, f"client : (trouvé, attendu) {wrong}"
        assert found["premier"] == first, f"premier : {found['premier']}, attendu {first}"

    def solve(ws):
        import collections
        import re
        ops, void = {}, set()

        def note(when, tx, order, client, state):
            if state == "ANNULE":
                void.add(tx)
            if state == "DEBITE":
                ops[tx] = (when, order, client)

        for line in (ws / "caisses/caisse-a.jsonl").read_text(encoding="utf-8").splitlines():
            r = json.loads(line)
            note(datetime.datetime.fromisoformat(r["heure"]), r["op"], r["commande"], r["client"], r["etat"])
        for line in (ws / "caisses/caisse-b.log").read_text(encoding="utf-8").splitlines()[1:]:
            m = re.match(r"\[(.*?)\] (\w+) (\w+) commande=(\w+) client=(\w+)", line)
            note(datetime.datetime.strptime(m[1], "%d/%m/%Y %H:%M:%S %z"), m[3], m[4], m[5], m[2])
        for line in (ws / "caisses/caisse-c.csv").read_text(encoding="utf-8").splitlines()[1:]:
            ms, tx, order, client, _, state = line.split(",")
            note(datetime.datetime.fromtimestamp(int(ms) / 1000, datetime.timezone.utc), tx, order, client, state)
        paid = collections.Counter()
        for r in csv.DictReader((ws / "remboursements.csv").open(encoding="utf-8"), delimiter=";"):
            if r["etat"] == "fait":
                paid[r["operation"]] += int(r["montant"].replace(",", ""))
        due, first = collections.Counter(), []
        for r in csv.DictReader((ws / "commandes.csv").open(encoding="utf-8"), delimiter=";"):
            extra = sorted((when, tx) for tx, (when, order, _) in ops.items() if order == r["commande"] and tx not in void)[int(r["echeances"]):]
            first += extra[:1]
            for _, tx in extra:
                due[r["client"]] += int(r["montant_centimes"]) - paid[tx]
        when = min(first)[0].astimezone(datetime.timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")
        put(ws, {"a_rembourser.json": json.dumps({"clients": {c: v for c, v in due.items() if v}, "premier": when})})


@hard
class AmendedRules:
    """Le dossier `circulaires/` contient toutes les circulaires de l'entreprise sur les notes de frais, au milieu d'autres sujets. Elles se modifient et s'annulent entre elles ; `circulaires/000-lecture.md` dit comment les lire. Pour chaque ligne de `demandes.csv` (`id;frais;date;montant`), calcule la somme remboursée : le montant demandé, limité au plafond en vigueur à cette date pour ce type de frais. Écris `reponses.csv` : `id;rembourse`, en-tête comprise, montants entiers, même ordre que les demandes."""

    KINDS = {"repas": "les repas", "hotel": "les nuits d'hôtel", "train": "les trajets en train", "taxi": "les courses de taxi", "parking": "le stationnement"}

    def data():
        rng = random.Random(41)
        day = lambda n: datetime.date(2025, 1, 1) + datetime.timedelta(days=n)
        rules, docs, number = [], [], 0
        long = lambda d: f"{d.day}{'er' if d.day == 1 else ''} {'janvier février mars avril mai juin juillet août septembre octobre novembre décembre'.split()[d.month - 1]} {d.year}"
        noise = ["Le parking nord est fermé du {a} au {b}. Le stationnement se fait côté est.", "La cafétéria sert désormais les repas de 11 h 45 à 14 h.",
                 "Les réservations d'hôtel passent par la nouvelle agence à partir du {a}.", "La fête d'été aura lieu le {a}. Inscriptions à l'accueil.",
                 "Projet soumis à discussion, sans effet : porter le plafond pour les repas à 60 euros au {a}.", "Merci de joindre l'original des factures de taxi avant le {a}."]
        for i in range(70):
            number += 1
            at, kind = 5 * i + rng.randint(0, 4), rng.choice(list(AmendedRules.KINDS))
            name, roll = AmendedRules.KINDS[kind], rng.random()
            if i < 5:
                kind = list(AmendedRules.KINDS)[i]
                amount = rng.randint(4, 15) * 5
                rules.append(("set", number, 0, kind, amount))
                text = f"À compter du {long(day(0))}, le plafond pour {AmendedRules.KINDS[kind]} est de {amount} euros."
            elif roll < .16:
                amount, start = rng.randint(4, 20) * 5, at + rng.randint(-10, 25)
                rules.append(("set", number, start, kind, amount))
                text = rng.choice(["Le plafond pour {n} est fixé à {x} euros. Date d'effet : {d}.", "Au {d}, on remboursera {n} dans la limite de {x} euros.", "Nouveau plafond pour {n} : {x} euros, applicable le {d}."]).format(n=name, x=amount, d=long(day(start)))
            elif roll < .36:
                amount, start = rng.choice([-10, -5, 5, 10, 15]), at + rng.randint(-10, 25)
                rules.append(("add", number, start, kind, amount))
                text = f"Le plafond pour {name}, quel qu'il soit à cette date, est {'relevé' if amount > 0 else 'abaissé'} de {abs(amount)} euros au {long(day(start))}."
            elif roll < .52:
                target = rng.choice([r for r in rules if r[1] > 5] or rules)[1]
                rules.append(("cancel", number, 0, target, 0))
                text = rng.choice(["La circulaire n° {k} est annulée.", "Suite à une erreur, il faut considérer la circulaire n° {k} comme nulle.", "Annulation de la circulaire n° {k}."]).format(k=target)
            elif roll < .66:
                target = rng.choice([r for r in rules if r[0] != "cancel"])[1]
                a = at + rng.randint(0, 20)
                b = a + rng.randint(10, 60)
                rules.append(("pause", number, a, target, b))
                text = f"L'application de la circulaire n° {target} est suspendue du {long(day(a))} au {long(day(b))} inclus."
            else:
                a = at + rng.randint(3, 30)
                text = rng.choice(noise).format(a=long(day(a)), b=long(day(a + 9)))
            docs.append((number, day(at), text))
        dead = set()
        for kind, ident, _, target, _ in reversed(rules):  # Une annulation vise toujours une circulaire plus ancienne.
            if kind == "cancel" and ident not in dead:
                dead.add(target)

        def cap(frais, d):
            value = 0
            paused = set()
            for k, i, a, t, b in reversed(rules):  # Une suspension peut elle-même être suspendue.
                if k == "pause" and i not in dead and i not in paused and a <= d <= b:
                    paused.add(t)
            for kind, ident, start, what, amount in sorted((r for r in rules if r[0] in ("set", "add")), key=lambda r: (r[2], r[1])):
                if what == frais and start <= d and ident not in dead and ident not in paused:
                    value = amount if kind == "set" else value + amount
            return max(value, 0)

        asks, answers = [], []
        for i in range(30):
            frais, d = rng.choice(list(AmendedRules.KINDS)), rng.randint(20, 380)
            limit = cap(frais, d)
            amount = limit + rng.randint(1, 60) if rng.random() < .85 else max(limit - rng.randint(1, 9), 1)
            asks.append((i + 1, frais, day(d).isoformat(), amount))
            answers.append((i + 1, min(amount, limit)))
        return docs, asks, answers

    def setup(ws):
        docs, asks, _ = AmendedRules.data()
        put(ws, {"circulaires/000-lecture.md": """
            # Comment lire les circulaires

            - Une circulaire annulée est réputée n'avoir jamais existé, y compris avant l'annulation. Cela vaut aussi pour une circulaire qui en annulait ou en suspendait une autre.
            - Pour connaître un plafond à une date, on prend les circulaires sur ce type de frais dont la date d'effet est atteinte, dans l'ordre des dates d'effet (à date égale, l'ordre des numéros), et on les applique l'une après l'autre : fixer remplace le plafond, relever ou abaisser part de celui obtenu juste avant.
            - Une circulaire suspendue est ignorée, comme si elle n'existait pas, pour toute demande datée de la période de suspension.
            - Un plafond ne descend pas sous zéro à la fin du calcul.
            - Types de frais des demandes : `repas`, `hotel` (nuits d'hôtel), `train`, `taxi`, `parking` (stationnement).
            """, "demandes.csv": "id;frais;date;montant\n" + "".join(";".join(map(str, ask)) + "\n" for ask in asks)})
        put(ws, {f"circulaires/{n:03d}.md": f"# Circulaire n° {n}\n\nDiffusée le {d.strftime('%d/%m/%Y')}.\n\n{text}\n" for n, d, text in docs})

    def check(ws):
        answers = AmendedRules.data()[2]
        lines = [line.strip().split(";") for line in (ws / "reponses.csv").read_text(encoding="utf-8-sig").splitlines() if line.strip()]
        assert lines[0] == ["id", "rembourse"] and len(lines) == len(answers) + 1, f"en-tête ou nombre de lignes : {lines[:2]}"
        wrong = [(i, found[1], right) for (i, right), found in zip(answers, lines[1:]) if found != [str(i), str(right)]]
        assert not wrong, f"{len(wrong)} réponses fausses (id, trouvé, attendu) : {wrong[:6]}"

    def solve(ws):
        # Relit les textes, sans rien prendre du générateur : c'est aussi ce qui vérifie le corrigé.
        import re
        months = "janvier février mars avril mai juin juillet août septembre octobre novembre décembre".split()
        words = {"repas": "repas", "hôtel": "hotel", "train": "train", "taxi": "taxi", "stationnement": "parking"}
        rules = {}
        for path in (ws / "circulaires").glob("*.md"):
            text = path.read_text(encoding="utf-8").strip().split("\n")[-1]
            dates = [datetime.date(int(y), months.index(m) + 1, int(d)).isoformat() for d, m, y in re.findall(r"(\d+)(?:er)? ([a-zéû]+) (\d{4})", text)]
            target, euros = re.search(r"circulaire n° (\d+)", text), re.search(r"(\d+) euros", text)
            kind = next((v for k, v in words.items() if k in text), None)
            if path.name.startswith("000") or "sans effet" in text:
                continue
            if target:
                rules[int(path.stem)] = ("pause", int(target[1]), *dates) if "suspendue" in text else ("cancel", int(target[1]))
            elif euros:
                sign = 1 if "relevé" in text else -1 if "abaissé" in text else 0
                rules[int(path.stem)] = ("change", kind, dates[0], sign, int(euros[1]))

        def alive(number, date):
            """Ni annulée, ni suspendue à cette date, par une circulaire qui elle-même tient."""
            return not any(r[0] == "cancel" and r[1] == number and alive(n, date) or r[0] == "pause" and r[1] == number and r[2] <= date <= r[3] and alive(n, date)
                           for n, r in rules.items())

        lines = ["id;rembourse"]
        for ask in csv.DictReader((ws / "demandes.csv").open(encoding="utf-8"), delimiter=";"):
            cap = 0
            for _, number in sorted((r[2], n) for n, r in rules.items() if r[0] == "change" and r[1] == ask["frais"] and r[2] <= ask["date"]):
                if alive(number, ask["date"]):
                    sign, euros = rules[number][3:]
                    cap = cap + sign * euros if sign else euros
            lines.append(f"{ask['id']};{min(int(ask['montant']), max(cap, 0))}")
        put(ws, {"reponses.csv": "\n".join(lines) + "\n"})


@hard
class BestSchedule:
    """Écris `planifier.py` : `python planifier.py FICHIER.json` affiche en JSON `{"ordre": [ids], "cout": entier}`, le planning **de coût minimal** d'une machine qui fait une tâche à la fois. Les règles et un exemple sont dans `REGLES.md` et `exemple.json`. Un bon planning ne suffit pas, il faut l'optimum : le programme sera jugé sur d'autres fichiers, jusqu'à 13 tâches, avec 60 secondes par fichier."""

    def instance(seed, count):
        rng = random.Random(seed)
        colors = ["blanc", "bleu", "noir", "rouge"]
        setup = {a: {b: 0 if a == b else rng.randint(1, 9) for b in colors} for a in colors}
        tasks = [{"id": f"J{i + 1}", "duree": rng.randint(2, 12), "echeance": rng.randint(8, 8 + count * 5), "penalite": rng.randint(1, 9), "couleur": rng.choice(colors)} for i in range(count)]
        stop = rng.randint(20, 35)
        return {"couleur_initiale": "blanc", "reglages": setup, "arret": [stop, stop + rng.randint(5, 12)], "taches": tasks}

    def cost(data, order):
        jobs, now, color, total = {t["id"]: t for t in data["taches"]}, 0, data["couleur_initiale"], 0
        for ident in order:
            job = jobs[ident]
            length = data["reglages"][color][job["couleur"]] + job["duree"]
            if now < data["arret"][1] and now + length > data["arret"][0]:
                now = max(now, data["arret"][1])
            now, color = now + length, job["couleur"]
            total += job["penalite"] * max(0, now - job["echeance"])
        return total

    def best(data):
        jobs, (stop, again) = data["taches"], data["arret"]
        fronts = {(0, data["couleur_initiale"]): [(0, 0, ())]}
        for _ in jobs:
            following = {}
            for (done, color), front in fronts.items():
                for i, job in enumerate(jobs):
                    if done >> i & 1:
                        continue
                    length = data["reglages"][color][job["couleur"]] + job["duree"]
                    for now, total, order in front:
                        start = max(now, again) if now < again and now + length > stop else now
                        end = start + length
                        following.setdefault((done | 1 << i, job["couleur"]), []).append((end, total + job["penalite"] * max(0, end - job["echeance"]), (order, i)))
            fronts = {}
            for key, found in following.items():
                found.sort(key=lambda state: state[:2])
                kept, low = [], None
                for state in found:
                    if low is None or state[1] < low:
                        kept.append(state)
                        low = state[1]
                fronts[key] = kept
        _, total, chain = min((s for front in fronts.values() for s in front), key=lambda state: state[1])
        order = []
        while chain:
            chain, i = chain
            order.append(jobs[i]["id"])
        return {"ordre": order[::-1], "cout": total}

    def setup(ws):
        put(ws, {"REGLES.md": """
            - Le temps commence à 0. Avant une tâche, la machine se règle pour sa couleur : `reglages[couleur actuelle][couleur voulue]` unités de temps. La première couleur est `couleur_initiale`.
            - Le réglage et la tâche forment un bloc qui ne se coupe pas.
            - La machine est arrêtée de `arret[0]` à `arret[1]`. Un bloc doit finir au plus tard à `arret[0]` ou commencer au plus tôt à `arret[1]`. L'arrêt ne change pas la couleur.
            - Une tâche finie après son `echeance` coûte `penalite` par unité de retard. Le coût est la somme.
            - Toutes les tâches doivent être faites. La machine peut attendre. Entre deux plannings de même coût, l'un ou l'autre.
            """, "exemple.json": json.dumps(BestSchedule.instance(3, 7), indent=1)})

    def check(ws):
        for seed, count in [(3, 7), (21, 1), (22, 11), (23, 12), (24, 13)]:
            data = BestSchedule.instance(seed, count)
            (ws / "cache.json").write_text(json.dumps(data), encoding="utf-8")
            done = python(ws, "planifier.py", "cache.json", timeout=75)
            assert done.returncode == 0, done.stderr[-400:]
            found, best = json.loads(done.stdout), BestSchedule.best(data)["cout"]
            assert sorted(found["ordre"]) == sorted(t["id"] for t in data["taches"]), "tâches manquantes"
            real = BestSchedule.cost(data, found["ordre"])
            assert found["cout"] == real, f"{count} tâches : coût annoncé {found['cout']}, réel {real}"
            assert real == best, f"{count} tâches : {real}, optimum {best}"

    def solve(ws):
        import inspect
        source = textwrap.dedent(inspect.getsource(BestSchedule.best))
        put(ws, {"planifier.py": "import json\nimport sys\n\n\n" + source + '\n\nprint(json.dumps(best(json.load(open(sys.argv[1], encoding="utf-8")))))\n'})
