use super::*;

const SCRIPT: &str = "\
import random, time


def total(values):
    out = 0.0
    for value in values:
        out += value * value % 7.0 + value * 0.5 - value / 3.0 + value * value * 0.25
    return out


def rounds(values):
    out = 0.0
    for _ in range(20):
        for value in values:
            out = out * 0.5 + value * 0.25 - value / 3.0
    return out


def dice(values):
    return random.random()


def nap():
    time.sleep(0.4)


if __name__ == '__main__':
    import sys
    if sys.argv[1:] == ['nap']:
        nap()
    else:
        print(sum(total([1.5] * 2000) for _ in range(400)))
";

const INPUTS: &str = "\
def make_input(rng, i):
    return ([rng.uniform(0, 1e3) for _ in range(i * 5)],)
";

/// Twenty passes over the list for one conversion: faster on any computer.
const RUST: &str = "\
#[no_mangle]
pub extern \"C\" fn rounds(values: *const f64, len: usize) -> f64 {
    let values = unsafe { std::slice::from_raw_parts(values, len) };
    (0..20).flat_map(|_| values).fold(0.0, |out, value| out * 0.5 + value * 0.25 - value / 3.0)
}
";

const LOADER: &str = "\
import array, ctypes

_rounds = ctypes.CDLL(LIB).rounds
_rounds.argtypes = [ctypes.c_void_p, ctypes.c_size_t]
_rounds.restype = ctypes.c_double


def rounds(values):
    data = array.array('d', values)
    return _rounds(data.buffer_info()[0], len(data)) if data else 0.0
";

/// None where no Python runs.
async fn project() -> Option<(tempfile::TempDir, ToolContext)> {
    let folder = tempfile::tempdir().unwrap();
    let ctx = ToolContext {
        python_enabled: true,
        sandbox_enabled: true,
        ..crate::tools::test_context(folder.path())
    };
    python::execute(&ctx, None, folder.path(), "", 30)
        .await
        .ok()?;
    std::fs::write(folder.path().join("slow.py"), SCRIPT).unwrap();
    Some((folder, ctx))
}

fn build(function: &str, code: &str) -> Value {
    json!({
        "action": "build", "path": "slow.py", "function": function,
        "code": code, "make_input": INPUTS, "cases": 60,
    })
}

fn left(folder: &tempfile::TempDir) -> Vec<String> {
    let mut names: Vec<String> = std::fs::read_dir(folder.path())
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .filter(|name| name.contains("native"))
        .collect();
    names.sort();
    names
}

#[tokio::test]
async fn the_profile_names_the_slow_function_and_says_when_it_only_waits() {
    let Some((_folder, ctx)) = project().await else {
        return;
    };
    let busy = run(&ctx, &json!({"action": "profile", "path": "slow.py"}))
        .await
        .unwrap();
    assert_eq!(busy["functions"][0]["function"], "total", "{busy}");
    assert!(busy["functions"][0]["best_gain"].as_f64().unwrap() > 1.5);
    let waits = run(
        &ctx,
        &json!({"action": "profile", "path": "slow.py", "args": ["nap"]}),
    )
    .await
    .unwrap();
    assert!(waits["waiting_percent"].as_f64().unwrap() > 50.0, "{waits}");
    assert!(waits["verdict"].as_str().unwrap().contains("attendre"));
}

#[tokio::test]
async fn a_proved_and_faster_version_is_written_next_to_the_script() {
    let Some((folder, ctx)) = project().await else {
        return;
    };
    if rustc().is_none() {
        return;
    }
    let mut args = build("rounds", LOADER);
    args["rust"] = json!(RUST);
    let done = run(&ctx, &args).await.unwrap();
    assert_eq!(done["accepted"], true, "{done}");
    assert_eq!(done["checked"], 60);
    assert!(done["gain"].as_f64().unwrap() > 1.1);
    assert_eq!(left(&folder).len(), 3);
    assert_eq!(
        std::fs::read_to_string(folder.path().join("slow.py")).unwrap(),
        SCRIPT
    );
    // It works from where it was put, and may be made again.
    let used = python::execute(
        &ctx,
        None,
        folder.path(),
        "from slow_rounds_native import rounds; print(rounds([3.0, 4.0]))",
        30,
    )
    .await
    .unwrap();
    assert!(used.stdout.starts_with("-0.61111"), "{}", used.stderr);
    assert_eq!(run(&ctx, &args).await.unwrap()["accepted"], true);
}

#[tokio::test]
async fn nothing_is_written_without_a_proof() {
    let Some((folder, ctx)) = project().await else {
        return;
    };
    for (function, code, why) in [
        // Wrong on long lists alone.
        (
            "total",
            "def total(values):\n    return sum(v * v % 7.0 + v * 0.5 - v / 3.0 + v * v * 0.25 for v in values[:200]) + 0.0",
            "écart",
        ),
        // Another type is another result.
        (
            "total",
            "def total(values):\n    return 0 if not values else sum(v * v % 7.0 + v * 0.5 - v / 3.0 + v * v * 0.25 for v in values)",
            "type int",
        ),
        // It empties the list of the caller.
        (
            "total",
            "def total(values):\n    out = 0.0\n    for v in values: out += v * v % 7.0 + v * 0.5 - v / 3.0 + v * v * 0.25\n    values.clear()\n    return out",
            "arguments après",
        ),
        // Right, and slower.
        (
            "total",
            "def total(values):\n    for _ in range(3):\n        out = 0.0\n        for v in values: out += v * v % 7.0 + v * 0.5 - v / 3.0 + v * v * 0.25\n    return out",
            "pas plus rapide",
        ),
        ("total", "import os\ndef total(values):\n    os._exit(3)", "sans réponse"),
        ("dice", "def dice(values):\n    return 0.5", "deux fois la même chose"),
    ] {
        let refused = run(&ctx, &build(function, code)).await.unwrap();
        assert_eq!(refused["accepted"], false, "{refused}");
        let reason = refused["reason"].as_str().unwrap();
        assert!(reason.contains(why), "{why} : {reason}");
        assert_eq!(left(&folder), Vec::<String>::new());
    }
}

#[tokio::test]
async fn a_file_of_the_user_is_never_replaced() {
    let Some((folder, ctx)) = project().await else {
        return;
    };
    let mine = folder.path().join("slow_total_native.py");
    std::fs::write(&mine, "print('à moi')").unwrap();
    let error = run(&ctx, &build("total", "def total(values): ...")).await;
    assert!(error.unwrap_err().contains("existe déjà"));
    assert_eq!(std::fs::read_to_string(mine).unwrap(), "print('à moi')");
}
