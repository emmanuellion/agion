//! `query_data`: SQL over a CSV or SQLite file, read-only, with a chart on request.

use serde_json::{json, Value};
use std::time::Duration;

use super::{opt_str, str_arg, u64_or, ToolContext};

pub async fn query(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    let resolved = ctx.guard.resolve(&str_arg(args, "path")?)?;
    let shown = ctx.guard.pretty(&resolved.path);
    if !resolved.path.is_file() {
        return Err(format!("« {shown} » n'est pas un fichier"));
    }
    let chart = args.get("chart").filter(|chart| chart.is_object());
    if chart.is_some() && opt_str(args, "sql").is_none() {
        return Err("un graphique demande une requête sql".into());
    }
    let mut request = json!({
        "path": resolved.path.to_string_lossy(),
        "sql": opt_str(args, "sql"),
        "limit": u64_or(args, "limit", 50).clamp(1, 500),
    });
    if let Some(chart) = chart {
        let dir = super::image::new_preview_dir(ctx)?;
        request["chart"] = chart.clone();
        request["chart_file"] = json!(dir.join("graphique.png").to_string_lossy());
    }
    let mut result = super::python::own_script(
        ctx,
        include_str!("query_data.py"),
        &request,
        Duration::from_secs(60),
    )
    .await
    .map_err(|error| format!("« {shown} » : {error}"))?;
    result["path"] = json!(shown);
    if let Some(chart) = result
        .as_object_mut()
        .and_then(|result| result.remove("chart"))
    {
        result["previews"] = json!([{"path": chart, "label": "Graphique"}]);
        result["note"] = json!("Le graphique est montré à l'utilisateur. Pour le garder dans ses fichiers, copie-le avec run_python ou refais-le dans un document.");
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn ctx(dir: &std::path::Path) -> ToolContext {
        ToolContext {
            python_enabled: true,
            ..crate::tools::test_context(dir)
        }
    }

    #[tokio::test]
    async fn reads_a_french_csv_and_draws_it() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        std::fs::write(
            dir.path().join("ventes.csv"),
            "Ville;Code;Montant;Montant\r\nLyon;01000;1 234,50;1\r\nNîmes;30000;10,25;\r\n\"Aix; Sud\";13100;5,00;3\r\n",
        )
        .unwrap();
        let about = query(&ctx, &json!({"path": "ventes.csv"})).await.unwrap();
        let table = &about["tables"][0];
        assert_eq!(table["rows"], 3);
        let types: Vec<&str> = table["columns"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c["type"].as_str().unwrap())
            .collect();
        assert_eq!(types, ["TEXT", "TEXT", "REAL", "INTEGER"], "{table}");
        assert_eq!(table["columns"][3]["name"], "Montant_2");

        let sum = query(&ctx, &json!({"path": "ventes.csv", "sql": "SELECT Code, sum(Montant) AS total FROM data GROUP BY Ville ORDER BY total DESC", "limit": 1})).await.unwrap();
        assert_eq!(sum["rows"], json!([["01000", 1234.5]]));
        assert_eq!(sum["truncated"], true);

        // The bundled Python draws; a system one may lack Pillow.
        for kind in ["bar", "line"] {
            let drawn = query(&ctx, &json!({"path": "ventes.csv", "sql": "SELECT Ville, Montant FROM data", "chart": {"type": kind, "x": "Ville", "y": ["Montant"], "title": "Ventes"}})).await;
            match drawn {
                Ok(drawn) => {
                    let path = drawn["previews"][0]["path"].as_str().unwrap();
                    assert!(std::fs::read(path).unwrap().starts_with(b"\x89PNG"));
                }
                Err(error) => assert!(error.contains("No module named"), "{error}"),
            }
        }
        let error = query(&ctx, &json!({"path": "ventes.csv", "sql": "SELECT Ville FROM data", "chart": {"type": "bar", "x": "Ville", "y": ["absent"]}})).await.unwrap_err();
        assert!(
            error.contains("absent") || error.contains("No module named"),
            "{error}"
        );
    }

    #[tokio::test]
    async fn never_writes_to_a_database() {
        let dir = tempfile::tempdir().unwrap();
        let ctx = ctx(dir.path());
        let made = super::super::python::own_script(
            &ctx,
            "import json,sqlite3,sys\np=json.loads(sys.stdin.read())['p']\nb=sqlite3.connect(p)\nb.execute('create table t(a)')\nb.execute('insert into t values(1)')\nb.commit()\nb.close()\nprint('{}')",
            &json!({"p": dir.path().join("base.db").to_string_lossy()}),
            Duration::from_secs(30),
        )
        .await;
        made.unwrap();
        let before = std::fs::read(dir.path().join("base.db")).unwrap();
        for sql in [
            "DELETE FROM t",
            "DROP TABLE t",
            "PRAGMA journal_mode=WAL",
            "ATTACH DATABASE 'autre.db' AS x",
            "SELECT load_extension('x')",
            "VACUUM INTO 'copie.db'",
        ] {
            assert!(
                query(&ctx, &json!({"path": "base.db", "sql": sql}))
                    .await
                    .is_err(),
                "{sql}"
            );
        }
        assert_eq!(
            query(&ctx, &json!({"path": "base.db", "sql": "SELECT a FROM t"}))
                .await
                .unwrap()["rows"],
            json!([[1]])
        );
        assert_eq!(std::fs::read(dir.path().join("base.db")).unwrap(), before);
        assert!(!dir.path().join("autre.db").exists() && !dir.path().join("copie.db").exists());
    }
}
