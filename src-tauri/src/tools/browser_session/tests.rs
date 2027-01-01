use super::*;

const FORM: &str = r#"<!doctype html><meta charset="utf-8"><title>Essai</title>
<h1>Commande</h1>
<form onsubmit="event.preventDefault(); document.title='Envoyé'; out.innerText = 'Merci ' + nom.value + ', ' + taille.value + ', ' + (cgu.checked ? 'accepté' : 'refusé')">
  <label>Nom <input id="nom"></label>
  <label>Mot de passe <input type="password" id="mdp"></label>
  <label>Taille <select id="taille"><option value="s">Petite</option><option value="l">Grande</option></select></label>
  <label><input type="checkbox" id="cgu"> J'accepte</label>
  <button>Envoyer</button>
</form>
<p id="out"></p>
<button onclick="out.innerText = confirm('Payer ?') ? 'payé' : 'non payé'">Payer</button>
<a href="suite.html" target="_blank">Suite</a>
<a href="http://192.168.1.1/admin">Routeur</a>
<a href="secret">Ailleurs</a>
<button style="position:absolute;left:0;top:900px;width:90px;height:30px">Caché</button>
<div style="position:absolute;left:0;top:890px;width:200px;height:60px;z-index:2;background:#fff">Bandeau</div>"#;

/// The whole tool against a real browser, on local files.
#[tokio::test(flavor = "multi_thread")]
async fn drives_a_real_page() {
    if !super::super::browser::available() {
        return;
    }
    let dir = tempfile::tempdir().unwrap();
    let data = tempfile::tempdir().unwrap();
    let workspace = crate::security::canonicalize(dir.path()).unwrap();
    let elsewhere = tempfile::tempdir().unwrap();
    let secret = crate::security::canonicalize(elsewhere.path())
        .unwrap()
        .join("secret.html");
    std::fs::write(&secret, "SECRET").unwrap();
    let page = FORM.replace(
        "href=\"secret\"",
        &format!("href=\"{}\"", url::Url::from_file_path(&secret).unwrap()),
    );
    std::fs::write(workspace.join("a.html"), page).unwrap();
    std::fs::write(workspace.join("suite.html"), "<title>Suite</title>La suite").unwrap();
    let ctx = ToolContext {
        data_dir: data.path().to_path_buf(),
        ..crate::tools::test_context(&workspace)
    };
    let go = |args: Value| {
        let ctx = ctx.clone();
        async move { run(&ctx, &args).await }
    };
    let find = |page: &Value, name: &str| {
        page["elements"]
            .as_array()
            .unwrap()
            .iter()
            .find(|item| item["name"].as_str().unwrap().contains(name))
            .unwrap_or_else(|| panic!("{name} : {page}"))["ref"]
            .clone()
    };

    assert!(go(json!({"action": "read"}))
        .await
        .unwrap_err()
        .contains("open"));
    for refused in [
        "http://192.168.1.1/",
        "http://127.0.0.1:9/",
        "chrome://settings",
        "../secret.html",
    ] {
        assert!(
            go(json!({"action": "open", "url": refused})).await.is_err(),
            "{refused}"
        );
    }
    let page = go(json!({"action": "open", "url": "a.html"}))
        .await
        .unwrap();
    assert_eq!(page["title"], "Essai");
    assert!(page["text"].as_str().unwrap().contains("Commande"));

    let fields = json!([
        {"ref": find(&page, "Taille"), "value": "Grande"},
        {"ref": find(&page, "accepte"), "value": "true"},
        {"ref": find(&page, "Mot de passe"), "value": "tres-secret"},
        {"ref": find(&page, "Nom"), "value": "Zoé \"Z\""}
    ]);
    let sent = go(json!({"action": "fill", "fields": fields, "submit": true}))
        .await
        .unwrap();
    assert_eq!(sent["title"], "Envoyé", "{sent}");
    assert!(
        sent["text"]
            .as_str()
            .unwrap()
            .contains("Merci Zoé \"Z\", l, accepté"),
        "{sent}"
    );
    assert!(!sent.to_string().contains("tres-secret"));

    // Asking for approval names the button.
    let assessed = crate::tools::ToolRegistry::assess(
        &ctx,
        "browser_session",
        &json!({"action": "click", "ref": find(&page, "Payer")}),
    );
    assert_eq!(assessed.summary, "Cliquer sur « Payer »");
    // A confirmation is refused and told.
    let paid = go(json!({"action": "click", "ref": find(&page, "Payer")}))
        .await
        .unwrap();
    assert!(
        paid["text"].as_str().unwrap().contains("non payé"),
        "{paid}"
    );
    assert!(
        paid["notices"][0].as_str().unwrap().contains("Payer ?"),
        "{paid}"
    );
    let covered = go(json!({"action": "click", "ref": find(&page, "Caché")}))
        .await
        .unwrap_err();
    assert!(covered.contains("Bandeau"), "{covered}");
    assert!(go(json!({"action": "click", "ref": 999})).await.is_err());

    // The local network and files outside stay out of reach from a link too.
    for (link, host) in [("Routeur", "192.168.1.1"), ("Ailleurs", "secret.html")] {
        let page = go(json!({"action": "open", "url": "a.html"}))
            .await
            .unwrap();
        let blocked = go(json!({"action": "click", "ref": find(&page, link)}))
            .await
            .unwrap();
        assert!(!blocked.to_string().contains("SECRET"), "{blocked}");
        assert!(
            blocked["notices"].to_string().contains(host),
            "{link} : {blocked}"
        );
    }

    // A link to a new tab is followed there.
    let page = go(json!({"action": "open", "url": "a.html"}))
        .await
        .unwrap();
    let mut next = go(json!({"action": "click", "ref": find(&page, "Suite")}))
        .await
        .unwrap();
    for _ in 0..20 {
        if next["title"] == "Suite" {
            break;
        }
        next = go(json!({"action": "read"})).await.unwrap();
    }
    assert_eq!(next["title"], "Suite", "{next}");
    let shot = go(json!({"action": "screenshot"})).await.unwrap();
    assert!(std::fs::read(shot["path"].as_str().unwrap())
        .unwrap()
        .starts_with(b"\x89PNG"));
    // As after a crash: the browser still runs and holds the profile.
    std::mem::forget(slot().lock().unwrap().take());
    assert_eq!(
        go(json!({"action": "open", "url": "a.html"}))
            .await
            .unwrap()["title"],
        "Essai"
    );
    go(json!({"action": "close"})).await.unwrap();
    assert!(go(json!({"action": "read"})).await.is_err());
}
