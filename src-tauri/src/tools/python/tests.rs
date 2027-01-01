use super::*;

fn ctx(dir: &Path) -> ToolContext {
    ToolContext {
        python_enabled: true,
        ..crate::tools::test_context(dir)
    }
}

#[tokio::test]
async fn runs_a_simple_script() {
    if base_python().await.is_err() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("agion-python-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = run(
        &ctx(&dir),
        &json!({"code": "print(6 * 7)", "purpose": "test"}),
    )
    .await
    .unwrap();
    assert_eq!(out["exit_code"], 0);
    assert_eq!(out["stdout"].as_str().unwrap().trim(), "42");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
#[ignore = "requires network access to install the Office packages"]
async fn installs_and_creates_office_files() {
    let dir = std::env::temp_dir().join(format!("agion-python-setup-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let out = setup(&ctx(&dir)).await.expect("python setup");
    assert!(out["already_ready"].is_boolean());
    assert!(out["versions"].as_str().unwrap_or("").contains("openpyxl"));

    let script = r#"from docx import Document
from openpyxl import Workbook
from pptx import Presentation

Document().save("test.docx")
wb = Workbook()
wb.active["A1"] = "bonjour"
wb.save("test.xlsx")
Presentation().save("test.pptx")
print("office-ok")
"#;
    let generated = run(
        &ctx(&dir),
        &json!({"code": script, "purpose": "test office"}),
    )
    .await
    .unwrap();
    assert_eq!(generated["exit_code"], 0, "{}", generated["stderr"]);
    assert_eq!(generated["stdout"].as_str().unwrap().trim(), "office-ok");
    assert!(dir.join("test.docx").exists());
    assert!(dir.join("test.xlsx").exists());
    assert!(dir.join("test.pptx").exists());
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn uses_bundled_runtime_when_staged() {
    let resource = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("resources");
    if !resource.join("python/AGION_PYTHON_READY").exists() {
        return;
    }
    if cfg!(target_os = "macos") && !resource.join("python/bin/python3").exists() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("agion-python-bundled-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut c = ctx(&dir);
    c.resource_dir = resource;
    let (python, _, environment) = interpreter(&c).await.unwrap();
    assert_eq!(environment, "bundled");
    assert!(python.exists());
    let out = run(
        &c,
        &json!({"code": "import docx, openpyxl, pptx, fitz, mammoth; print('bundled-ok')"}),
    )
    .await
    .unwrap();
    assert_eq!(out["exit_code"], 0, "{}", out["stderr"]);
    assert_eq!(out["stdout"].as_str().unwrap().trim(), "bundled-ok");
    std::fs::remove_dir_all(dir).unwrap();
}

#[cfg(target_os = "macos")]
#[tokio::test]
async fn runs_python_inside_the_macos_sandbox() {
    if base_python().await.is_err() || !crate::sandbox::available() {
        return;
    }
    let dir = std::env::temp_dir().join(format!("agion-python-sandbox-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut c = ctx(&dir);
    c.sandbox_enabled = true;
    let out = run(&c, &json!({"code": "print('sandbox-ok')"}))
        .await
        .unwrap();
    assert_eq!(out["exit_code"], 0, "{}", out["stderr"]);
    assert_eq!(out["stdout"].as_str().unwrap().trim(), "sandbox-ok");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn refuses_when_disabled() {
    let dir = std::env::temp_dir().join(format!("agion-python-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let mut c = ctx(&dir);
    c.python_enabled = false;
    assert!(run(&c, &json!({"code": "print(1)"})).await.is_err());
    std::fs::remove_dir_all(dir).unwrap();
}
