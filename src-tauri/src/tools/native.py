# Run by native.rs inside the sandbox of run_python, the request below. Its answer goes
# to a file: the code under test may print anything.
import contextlib, copy, gc, importlib.util, io, json, math, os, random, statistics
import subprocess, sys, time, traceback

REQUEST = json.loads(__REQUEST__)
FOLDER = REQUEST["folder"]
PASSES = 5
FEWEST = 30


class Refused(Exception):
    pass


def answer(value):
    with open(os.path.join(FOLDER, "result.json"), "w", encoding="utf-8") as file:
        json.dump(value, file, ensure_ascii=False)


# ----- Profile

# What a translation cannot speed up: the program waits there.
WAITS = ("sleep", "select", "poll", "recv", "send", "connect", "accept", "getaddrinfo",
         "acquire", "wait", "fsync", "kevent", "do_handshake", "_ssl", "_socket", "fork_exec")
# Built-ins of a plain Python loop, which go away with it.
PLAIN = ("<built-in method math.", "<built-in method builtins.", "of 'list' objects",
         "of 'dict' objects", "of 'set' objects", "of 'str' objects", "of 'bytes' objects",
         "of 'bytearray' objects", "of 'int' objects", "of 'float' objects",
         "of 'collections.deque' objects", "<built-in method _heapq.", "of '_random.Random' objects")
# Among them, what calls other code or the disk.
NOT_PLAIN = ("builtins.exec", "builtins.eval", "builtins.compile", "builtins.print",
             "builtins.input", "builtins.__import__", "builtins.__build_class__", "io.open")


def profile():
    import cProfile, pstats, runpy, sysconfig

    path = REQUEST["path"]
    sys.argv = [path] + REQUEST["args"]
    sys.path.insert(0, os.path.dirname(path))
    ended = None
    profiler = cProfile.Profile()
    started = time.perf_counter()
    try:
        profiler.runcall(runpy.run_path, path, run_name="__main__")
    except SystemExit as stop:
        if stop.code not in (None, 0):
            ended = f"code de sortie {stop.code}"
    except BaseException as error:
        ended = f"{type(error).__name__} : {error}"
    whole = time.perf_counter() - started

    libraries = [os.path.realpath(folder) for folder in
                 (sysconfig.get_path("stdlib"), sysconfig.get_path("platstdlib"),
                  sysconfig.get_path("purelib"), sysconfig.get_path("platlib"))]

    def mine(place):
        name = place[0]
        if name.startswith(("<", "~")):
            return False
        real = os.path.realpath(name)
        return "site-packages" not in real and not any(
            real.startswith(folder + os.sep) for folder in libraries)

    stats = pstats.Stats(profiler).stats
    total = sum(entry[2] for entry in stats.values()) or 1e-9
    own, waiting, compiled = {}, 0.0, 0.0
    for place, (_, calls, inside, _, callers) in stats.items():
        if mine(place):
            entry = own.setdefault(place, [0, 0.0])
            entry[0] = calls
            entry[1] += inside
            continue
        if place[0] != "~":
            compiled += inside
            continue
        name = place[2]
        if any(word in name for word in WAITS):
            waiting += inside
        elif any(word in name for word in PLAIN) and not any(word in name for word in NOT_PLAIN):
            for caller, spent in callers.items():
                if mine(caller):
                    own.setdefault(caller, [0, 0.0])[1] += spent[2]
                else:
                    compiled += spent[2]
        else:
            compiled += inside
    slowest = sorted(own.items(), key=lambda item: -item[1][1])[:8]
    functions = []
    for (file, line, name), (calls, spent) in slowest:
        share = min(spent / total, 0.999)
        if share < 0.01:
            break
        functions.append({
            "function": name, "path": file, "line": line, "calls": calls,
            "own_secs": round(spent, 4), "share_percent": round(share * 100, 1),
            # Amdahl: what is left once this function costs nothing.
            "best_gain": round(1 / (1 - share), 1),
        })
    top = next((f for f in functions if f["function"] != "<module>"), None)
    if whole < 0.05:
        verdict = "Le script est trop court pour être mesuré, et il n'y a rien à gagner."
    elif top and top["best_gain"] >= 1.5:
        verdict = (f"{top['function']} prend {top['share_percent']} % du temps : "
                   f"la traduire peut accélérer le script jusqu'à x{top['best_gain']}, pas plus.")
    elif functions and functions[0]["function"] == "<module>" and functions[0]["best_gain"] >= 1.5:
        verdict = ("Le temps passe dans le corps du script, hors de toute fonction : "
                   "mets d'abord cette boucle dans une fonction, puis mesure à nouveau.")
    elif waiting / total > 0.4:
        verdict = "Le script passe son temps à attendre (réseau, disque, pause) : le traduire ne servirait à rien."
    elif compiled / total > 0.4:
        verdict = "Le temps passe dans des bibliothèques, souvent déjà en code natif : traduire ce script ne servirait à rien."
    else:
        verdict = "Aucune fonction ne domine : traduire l'une d'elles ne se sentirait presque pas."
    answer({
        "verdict": verdict,
        "total_secs": round(whole, 3),
        "waiting_percent": round(waiting / total * 100, 1),
        "libraries_percent": round(compiled / total * 100, 1),
        "functions": functions,
        "script_ended": ended,
    })


# ----- Build

def load(path, name):
    spec = importlib.util.spec_from_file_location(name, path)
    module = importlib.util.module_from_spec(spec)
    sys.modules[name] = module
    spec.loader.exec_module(module)
    return module


def function_of(module, name, whose):
    found = getattr(module, name, None)
    if not callable(found):
        raise Refused(f"{whose} ne définit pas de fonction {name}")
    return found


def compile_rust():
    command = [REQUEST["rustc"], "--edition", "2021", "--crate-type", "cdylib",
               "--crate-name", REQUEST["name"], *REQUEST["flags"],
               REQUEST["name"] + ".rs", "-o", REQUEST["library"]]
    try:
        done = subprocess.run(command, cwd=FOLDER, capture_output=True, text=True,
                              encoding="utf-8", errors="replace")
    except OSError as error:
        raise Refused(f"rustc ne se lance pas : {error}")
    if done.returncode != 0:
        raise Refused("le code Rust ne se compile pas :\n" + done.stderr[-4000:])


def differs(a, b, tolerance, where="résultat"):
    """Where the two values differ, or None."""
    if type(a) is not type(b):
        return f"{where} : type {type(a).__name__} au lieu de {type(b).__name__}"
    if isinstance(a, float):
        if a == b or (math.isnan(a) and math.isnan(b)):
            return None
        close = math.isclose(a, b, rel_tol=tolerance, abs_tol=tolerance)
        return None if close else f"{where} : {a!r} au lieu de {b!r}"
    if isinstance(a, complex):
        return (differs(a.real, b.real, tolerance, where)
                or differs(a.imag, b.imag, tolerance, where))
    if isinstance(a, (list, tuple)) or type(a).__name__ == "deque":
        if len(a) != len(b):
            return f"{where} : {len(a)} éléments au lieu de {len(b)}"
        for index, (one, other) in enumerate(zip(a, b)):
            found = differs(one, other, tolerance, f"{where}[{index}]")
            if found:
                return found
        return None
    if isinstance(a, dict):
        # The order counts too: the caller may go through it.
        if list(a) != list(b):
            return f"{where} : clés différentes, ou dans un autre ordre"
        for key in a:
            found = differs(a[key], b[key], tolerance, f"{where}[{key!r}]")
            if found:
                return found
        return None
    if type(a).__module__ == "numpy":
        import numpy
        if a.dtype != b.dtype or a.shape != b.shape:
            return f"{where} : {a.dtype}{a.shape} au lieu de {b.dtype}{b.shape}"
        if a.dtype.kind in "fc":
            same = numpy.allclose(a, b, rtol=tolerance, atol=tolerance, equal_nan=True)
        else:
            same = numpy.array_equal(a, b)
        return None if same else f"{where} : tableaux différents"
    if a is None or type(a).__eq__ is not object.__eq__:
        return None if a == b else f"{where} : {short(a)} au lieu de {short(b)}"
    if hasattr(a, "__dict__"):
        return differs(vars(a), vars(b), tolerance, where)
    raise Refused(f"{where} : un {type(a).__name__} ne se compare pas, la preuve est impossible")


def short(value):
    text = repr(value)
    return text if len(text) <= 300 else text[:300] + "…"


def call(function, arguments):
    """What a call gives, prints and does to its arguments."""
    arguments = copy.deepcopy(arguments)
    printed = io.StringIO()
    started = time.perf_counter()
    with contextlib.redirect_stdout(printed):
        try:
            result, error = function(*arguments), None
        except Exception as raised:
            result, error = None, raised
    spent = time.perf_counter() - started
    return {"result": result, "error": error, "arguments": arguments,
            "printed": printed.getvalue(), "spent": spent}


def compare(found, expected, tolerance):
    a, b = found["error"], expected["error"]
    if type(a) is not type(b):
        tell = lambda e: "aucune erreur" if e is None else f"{type(e).__name__} ({short(str(e))})"
        return f"{tell(a)} au lieu de {tell(b)}"
    if found["printed"] != expected["printed"]:
        return "texte affiché différent"
    return (differs(found["result"], expected["result"], tolerance)
            or differs(found["arguments"], expected["arguments"], tolerance, "arguments après l'appel"))


def timed(function, inputs):
    inputs = copy.deepcopy(inputs)
    with contextlib.redirect_stdout(io.StringIO()):
        started = time.perf_counter()
        for arguments in inputs:
            try:
                function(*arguments)
            except Exception:
                pass
        return time.perf_counter() - started


def build():
    began = time.perf_counter()
    path, name = REQUEST["path"], REQUEST["function"]
    if REQUEST["rustc"]:
        compile_rust()
    sys.path.insert(0, os.path.dirname(path))
    try:
        original = load(path, os.path.splitext(os.path.basename(path))[0])
    except BaseException as error:
        raise Refused(f"le script d'origine ne se charge pas : {type(error).__name__} : {error}")
    try:
        native = load(os.path.join(FOLDER, REQUEST["name"] + ".py"), REQUEST["name"])
    except BaseException as error:
        raise Refused(f"la version native ne se charge pas : {type(error).__name__} : {error}")
    original = function_of(original, name, "le script d'origine")
    native = function_of(native, name, "la version native")
    if native is original:
        raise Refused("la version native est la fonction d'origine")
    made = {}
    try:
        exec(compile(REQUEST["make_input"], "make_input", "exec"), made)
    except Exception as error:
        raise Refused(f"make_input ne se charge pas : {type(error).__name__} : {error}")
    if not callable(made.get("make_input")):
        raise Refused("make_input doit définir une fonction make_input(rng, i)")

    # Drawn here: whoever wrote the translation does not know the inputs.
    seed = random.SystemRandom().getrandbits(48)

    def inputs(turn, index):
        try:
            arguments = made["make_input"](random.Random(f"{seed}-{turn}-{index}"), index)
        except Exception as error:
            raise Refused(f"make_input échoue : {type(error).__name__} : {error}")
        if not isinstance(arguments, tuple):
            raise Refused("make_input doit renvoyer le tuple des arguments, (x,) pour un seul")
        return arguments

    tolerance, cases = REQUEST["tolerance"], REQUEST["cases"]
    room = REQUEST["timeout_secs"] * 0.5
    checked, failed, spent, seen = 0, 0, 0.0, set()
    for index in range(cases):
        if time.perf_counter() - began > room:
            break
        arguments = inputs("case", index)
        expected = call(original, arguments)
        again = compare(call(original, arguments), expected, 0.0)
        if again:
            raise Refused("la fonction d'origine ne donne pas deux fois la même chose, "
                          f"on ne peut rien prouver : {again}")
        found = call(native, arguments)
        gap = compare(found, expected, tolerance)
        if gap:
            answer({"accepted": False, "reason": f"écart à l'entrée {index + 1} : {gap}",
                    "input": short(arguments), "checked": checked, "seed": seed})
            return
        checked += 1
        spent += expected["spent"]
        failed += expected["error"] is not None
        seen.add(short(expected["result"]) + short(expected["arguments"]))
    if checked < min(FEWEST, cases):
        raise Refused(f"seulement {checked} entrées comparées dans le temps donné : "
                      "fais des entrées plus petites, ou augmente timeout_secs")
    if failed * 2 > checked:
        raise Refused(f"{failed} entrées sur {checked} font échouer la fonction d'origine : make_input est à revoir")
    if len(seen) < 2:
        raise Refused("toutes les entrées donnent le même résultat : make_input ne prouve rien")

    # Both are warm by now. New inputs at each pass, so that a cache does not
    # pass for speed, and each goes first in turn.
    count = max(1, min(300, int(0.3 / max(spent / checked, 1e-6))))
    before, after = [], []
    gc.disable()
    for turn in range(PASSES):
        batch = [inputs(turn, random.Random(turn * 1000 + n).randrange(cases)) for n in range(count)]
        both = [(original, before), (native, after)]
        for function, times in both if turn % 2 == 0 else reversed(both):
            times.append(max(timed(function, batch), 1e-9))
        gc.collect()
    gain = statistics.median(before) / statistics.median(after)
    result = {
        "checked": checked, "raised": failed, "tolerance": tolerance, "seed": seed,
        "before_ms": round(statistics.median(before) / count * 1000, 5),
        "after_ms": round(statistics.median(after) / count * 1000, 5),
        "gain": round(gain, 2),
        "passes": PASSES,
    }
    # Faster at every pass, or it is noise.
    if gain >= 1.1 and all(old > new for old, new in zip(before, after)):
        answer({"accepted": True, **result})
    else:
        answer({"accepted": False, "reason": "résultats identiques, mais pas plus rapide", **result})


try:
    profile() if REQUEST["action"] == "profile" else build()
except Refused as refusal:
    answer({"accepted": False, "reason": str(refusal)})
except Exception:
    answer({"error": traceback.format_exc()[-2000:]})
