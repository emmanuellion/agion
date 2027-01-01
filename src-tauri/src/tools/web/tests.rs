#[test]
fn a_proxy_in_the_environment_is_detected() {
    let env = |set: &'static [(&'static str, &'static str)]| {
        move |name: &str| {
            set.iter()
                .find(|(key, _)| *key == name)
                .map(|(_, value)| value.to_string())
        }
    };
    assert!(!super::proxy_configured(env(&[])));
    assert!(!super::proxy_configured(env(&[
        ("HTTPS_PROXY", " "),
        ("NO_PROXY", "x")
    ])));
    assert!(super::proxy_configured(env(&[(
        "https_proxy",
        "http://10.0.0.1:3128"
    )])));
    assert!(super::proxy_configured(env(&[(
        "ALL_PROXY",
        "socks5://10.0.0.1"
    )])));
}

#[test]
fn the_search_goes_through_every_service_that_is_ready() {
    let mut tools = crate::config::ToolsConfig::default();
    assert_eq!(relay(&tools), ["duckduckgo", "bing"]);
    tools.tavily_api_key = "clé".into();
    assert_eq!(relay(&tools), ["duckduckgo", "tavily", "bing"]);
    // Chosen without its key: it says what is missing, then the others answer.
    tools.web_provider = "brave".into();
    assert_eq!(relay(&tools), ["brave", "tavily", "duckduckgo", "bing"]);
    // One's own SearXNG: nothing goes to a service that was not set up.
    tools.web_provider = "searxng".into();
    assert_eq!(relay(&tools), ["searxng", "tavily"]);
}

#[test]
fn reads_the_bing_feed() {
    let rss = "<rss><channel><title>Bing : x</title><link>http://www.bing.com/</link>\
        <item><title>Cr&#234;pes &amp; galettes</title><link>https://a.fr/?x=1&amp;y=2</link><description>La &lt;b&gt;recette&lt;/b&gt;</description></item>\
        <item><title>Sans lien</title></item></channel></rss>";
    let found = parse_bing(rss);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0]["title"], "Crêpes & galettes");
    assert_eq!(found[0]["url"], "https://a.fr/?x=1&y=2");
}

/// The parts of a page put end to end give the whole page back.
#[test]
fn a_long_page_is_read_to_its_end() {
    let text: String = (0..400).map(|n| format!("ligne é {n}\n")).collect();
    let (mut read, mut offset) = (String::new(), 0);
    loop {
        let (part, next) = slice_text(&text, offset, 500).unwrap();
        assert!(next.is_none() || part.ends_with('\n'));
        read.push_str(&part);
        let Some(next) = next else { break };
        offset = next;
    }
    assert_eq!(read, text);
    assert!(slice_text(&text, text.len(), 500).is_err());
    assert_eq!(slice_text("", 0, 500).unwrap(), (String::new(), None));
}

#[test]
fn links_are_absolute_and_listed_once() {
    let base = Url::parse("https://a.fr/doc/").unwrap();
    let links = page_links(
        "<nav><a href='../aide'>Aide</a></nav><a href='page#x'>Page</a><a href='page'>Encore</a><a href='mailto:a@b.c'>Mail</a><a href='#haut'>Haut</a>",
        &base,
    );
    assert_eq!(
        links,
        [
            json!({"text": "Aide", "url": "https://a.fr/aide"}),
            json!({"text": "Page", "url": "https://a.fr/doc/page"})
        ]
    );
}

#[tokio::test]
async fn an_api_call_never_reaches_the_local_network() {
    let dir = tempfile::tempdir().unwrap();
    let ctx = crate::tools::test_context(dir.path());
    for url in [
        "http://192.168.1.1/api",
        "http://127.0.0.1:9/",
        "file:///etc/hosts",
    ] {
        assert!(
            request(&ctx, &json!({"url": url, "method": "POST"}))
                .await
                .is_err(),
            "{url}"
        );
    }
}

#[test]
fn spots_the_duckduckgo_challenge_page() {
    assert!(super::is_anti_bot("<div class=\"anomaly-modal__title\">"));
    assert!(!super::is_anti_bot("<a class=\"result__a\" href=\"x\">"));
}

use super::*;

#[test]
fn extracts_text_and_skips_scripts() {
    let html = "<html><head><title>Test</title></head><body><h1>Titre</h1><script>alert(1)</script><p>Bonjour <b>monde</b></p></body></html>";
    let (title, _desc, text) = html_to_text(html);
    assert_eq!(title.trim(), "Test");
    assert!(text.contains("Bonjour monde"));
    assert!(!text.contains("alert"));
}

#[test]
fn parses_duckduckgo_results() {
    let html = r#"
        <div class="result">
          <a class="result__a" href="//duckduckgo.com/l/?uddg=https%3A%2F%2Fexample.com%2Fpage">Example</a>
          <a class="result__snippet">Un extrait</a>
        </div>
        <div class="result">
          <a class="result__a" href="https://rust-lang.org/">Rust</a>
          <span class="result__snippet">Langage</span>
        </div>"#;
    let results = parse_duckduckgo(html);
    assert_eq!(results.len(), 2);
    assert_eq!(results[0]["url"], "https://example.com/page");
    assert_eq!(results[1]["url"], "https://rust-lang.org/");
}

#[test]
fn rejects_private_ips() {
    assert!(!is_public_ip("127.0.0.1".parse().unwrap()));
    assert!(!is_public_ip("192.168.1.1".parse().unwrap()));
    assert!(!is_public_ip("100.64.0.1".parse().unwrap()));
    assert!(!is_public_ip("fe80::1".parse().unwrap()));
    assert!(is_public_ip("1.1.1.1".parse().unwrap()));
    assert!(is_public_ip("2606:4700:4700::1111".parse().unwrap()));
}

#[tokio::test]
async fn refuses_private_and_local_urls() {
    assert!(check_public_url(&Url::parse("http://127.0.0.1/").unwrap())
        .await
        .is_err());
    assert!(
        check_public_url(&Url::parse("http://localhost:8080/").unwrap())
            .await
            .is_err()
    );
    assert!(
        check_public_url(&Url::parse("http://192.168.1.10/").unwrap())
            .await
            .is_err()
    );
    assert!(check_public_url(&Url::parse("file:///etc/passwd").unwrap())
        .await
        .is_err());
}

#[tokio::test]
async fn public_resolver_drops_local_addresses() {
    use reqwest::dns::Resolve;
    let name: reqwest::dns::Name = "localhost".parse().unwrap();
    assert!(PublicResolver.resolve(name).await.is_err());
}

#[tokio::test]
#[ignore]
async fn live_search_and_fetch() {
    let dir = std::env::temp_dir().join(format!("agion-web-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let ctx = test_ctx(&dir);
    let results = search(
        &ctx,
        &json!({"query": "OVHcloud Olala mini LLM", "max_results": 3}),
    )
    .await
    .expect("recherche");
    let list = results["results"].as_array().unwrap();
    assert!(!list.is_empty(), "aucun résultat de recherche");
    let url = list[0]["url"].as_str().unwrap().to_string();
    let page = fetch(&ctx, &json!({"url": url, "max_chars": 2000}))
        .await
        .expect("lecture de page");
    assert!(!page["content"].as_str().unwrap_or("").trim().is_empty());
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn normalizes_whitespace() {
    assert_eq!(normalize_ws("  a \n b  "), "a b");
}

use crate::tools::test_context as test_ctx;

fn temp_dir() -> std::path::PathBuf {
    let dir = std::env::temp_dir().join(format!("agion-web-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

#[tokio::test]
async fn download_checks_the_target_before_any_request() {
    let dir = temp_dir();
    let mut ctx = test_ctx(&dir);
    std::fs::create_dir_all(dir.join("sub")).unwrap();
    std::fs::write(dir.join("old.txt"), "garde").unwrap();
    // Unroutable on purpose: reaching the network would show as a different error.
    let url = "http://192.0.2.1/f";

    let err = download(&ctx, &json!({"url": "pas une url", "path": "a.txt"}))
        .await
        .unwrap_err();
    assert!(err.starts_with("URL invalide"), "{err}");
    let err = download(&ctx, &json!({"url": url, "path": "sub"}))
        .await
        .unwrap_err();
    assert!(err.contains("est un dossier"), "{err}");
    let err = download(&ctx, &json!({"url": url, "path": "old.txt"}))
        .await
        .unwrap_err();
    assert!(err.contains("existe déjà"), "{err}");
    assert_eq!(
        std::fs::read_to_string(dir.join("old.txt")).unwrap(),
        "garde"
    );

    // A loopback URL without a background job is refused before any request.
    let err = download(
        &ctx,
        &json!({"url": "http://127.0.0.1:9/f", "path": "new.txt"}),
    )
    .await
    .unwrap_err();
    assert!(err.starts_with("adresse locale refusée"), "{err}");
    assert!(!dir.join("new.txt").exists());
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        2,
        "rien de plus que sub et old.txt"
    );

    ctx.tools.fetch_enabled = false;
    let err = download(&ctx, &json!({"url": url, "path": "a.txt"}))
        .await
        .unwrap_err();
    assert_eq!(err, "le téléchargement est désactivé dans les réglages");
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn fetch_checks_the_target_before_any_request() {
    let dir = temp_dir();
    let mut ctx = test_ctx(&dir);
    let err = fetch(&ctx, &json!({"url": "pas une url"}))
        .await
        .unwrap_err();
    assert!(err.starts_with("URL invalide"), "{err}");
    let err = fetch(&ctx, &json!({"url": "http://localhost:9/"}))
        .await
        .unwrap_err();
    assert!(err.starts_with("adresse locale refusée"), "{err}");
    let err = fetch(&ctx, &json!({"url": "file:///etc/passwd"}))
        .await
        .unwrap_err();
    assert_eq!(err, "seules les URL http(s) sont autorisées");
    ctx.tools.fetch_enabled = false;
    let err = fetch(&ctx, &json!({"url": "https://example.com"}))
        .await
        .unwrap_err();
    assert_eq!(
        err,
        "la lecture de pages web est désactivée dans les réglages"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[test]
fn fetch_refuses_binary_content_types() {
    assert!(reject_non_text("text/html; charset=utf-8").is_ok());
    assert!(reject_non_text("application/json").is_ok());
    assert!(reject_non_text("application/octet-stream").is_ok());
    assert!(reject_non_text("Application/PDF")
        .unwrap_err()
        .contains("PDF"));
    let err = reject_non_text("Image/PNG").unwrap_err();
    assert!(err.contains("non textuel (Image/PNG)"), "{err}");
    assert!(reject_non_text("video/mp4").is_err());
    assert!(reject_non_text("audio/mpeg").is_err());
}

#[test]
fn page_title_falls_back_to_the_host() {
    let url = Url::parse("https://example.com/a").unwrap();
    assert_eq!(page_title("  ", &url), "example.com");
    assert_eq!(page_title(" Un \n titre ", &url), "Un titre");
}

/// One raw HTTP answer from a loopback server, read with a plain client.
async fn raw_response(answer: &'static str) -> reqwest::Response {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move {
        let (mut socket, _) = listener.accept().await.unwrap();
        let mut buf = [0u8; 1024];
        let _ = socket.read(&mut buf).await;
        socket.write_all(answer.as_bytes()).await.unwrap();
    });
    reqwest::Client::builder()
        .no_proxy()
        .build()
        .unwrap()
        .get(format!("http://{addr}/"))
        .send()
        .await
        .unwrap()
}

#[tokio::test]
async fn save_atomically_writes_or_leaves_nothing() {
    let dir = temp_dir();
    let target = dir.join("f.bin");
    let ok = raw_response(
        "HTTP/1.1 200 OK\r\nContent-Length: 5\r\nContent-Type: image/png\r\n\r\nhello",
    )
    .await;
    assert_eq!(content_type_of(&ok), "image/png");
    assert_eq!(save_atomically(ok, &target).await.unwrap(), 5);
    assert_eq!(std::fs::read_to_string(&target).unwrap(), "hello");
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "pas de fichier partiel"
    );

    // The server promises 100 bytes and hangs up after 3.
    let cut = raw_response("HTTP/1.1 200 OK\r\nContent-Length: 100\r\n\r\nabc").await;
    let other = dir.join("g.bin");
    let err = save_atomically(cut, &other).await.unwrap_err();
    assert!(err.starts_with("téléchargement interrompu"), "{err}");
    assert!(!other.exists());
    assert_eq!(
        std::fs::read_dir(&dir).unwrap().count(),
        1,
        "pas de fichier partiel"
    );
    std::fs::remove_dir_all(dir).unwrap();
}

#[tokio::test]
async fn read_capped_keeps_the_whole_small_body() {
    let resp = raw_response("HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ntext").await;
    assert_eq!(content_type_of(&resp), "application/octet-stream");
    assert_eq!(read_capped(resp).await.unwrap(), (b"text".to_vec(), false));
}
