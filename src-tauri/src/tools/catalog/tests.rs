use super::*;

#[test]
fn plan_counts_progress_and_rejects_two_active_steps() {
    let ctx = crate::tools::test_context(std::path::Path::new("."));
    let plan = update_plan(
        &ctx,
        &json!({"items": [
            {"text": "Lire", "status": "done"},
            {"text": "Écrire", "status": "in_progress"}
        ]}),
    )
    .unwrap();
    assert_eq!(plan["done"], 1);
    assert_eq!(plan["total"], 2);
    assert!(update_plan(
        &ctx,
        &json!({"items": [
            {"text": "a", "status": "in_progress"},
            {"text": "b", "status": "in_progress"}
        ]}),
    )
    .is_err());
}
