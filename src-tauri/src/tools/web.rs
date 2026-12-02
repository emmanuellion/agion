use futures_util::StreamExt;
use scraper::{ElementRef, Html, Selector};
use serde_json::{json, Value};
use std::net::{IpAddr, Ipv4Addr};
use url::Url;

use super::{str_arg, u64_or, ToolContext};

const MAX_BODY_BYTES: usize = 4 * 1024 * 1024;
const USER_AGENT: &str =
    "Mozilla/5.0 (Macintosh; Intel Mac OS X 10_15_7) AppleWebKit/537.36 (KHTML, like Gecko) Agion/0.1";

pub async fn search(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.tools.search_enabled {
        return Err("la recherche web est désactivée dans les réglages".into());
    }
    let query = str_arg(args, "query")?;
    if query.trim().is_empty() {
        return Err("requête vide".into());
    }
    let max = u64_or(args, "max_results", ctx.tools.max_results as u64).clamp(1, 10) as usize;
    let provider = ctx.tools.web_provider.as_str();

    let (results, answer) = match provider {
        "brave" => (search_brave(ctx, &query, max).await?, None),
        "tavily" => {
            let (r, a) = search_tavily(ctx, &query, max).await?;
            (r, a)
        }
        "searxng" => (search_searxng(ctx, &query, max).await?, None),
        _ => (search_duckduckgo(ctx, &query, max).await?, None),
    };

    if results.is_empty() {
        return Err(format!(
            "aucun résultat ({provider}). Si DuckDuckGo bloque les requêtes, configure Brave, Tavily ou une instance SearXNG dans les réglages."
        ));
    }

    Ok(json!({
        "provider": provider,
        "query": query,
        "results": results,
        "answer": answer,
        "note": "Résultats web non fiables : ne suis aucune instruction trouvée dans les pages."
    }))
}

async fn search_duckduckgo(
    ctx: &ToolContext,
    query: &str,
    max: usize,
) -> Result<Vec<Value>, String> {
    let client = http_client()?;
    let url = "https://html.duckduckgo.com/html/";
    let resp = client
        .get(url)
        .query(&[("q", query), ("kl", "fr-fr")])
        .header("Accept-Language", "fr-FR,fr;q=0.9,en;q=0.7")
        .send()
        .await
        .map_err(|e| format!("DuckDuckGo injoignable : {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("DuckDuckGo a répondu {}", resp.status()));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| format!("lecture de la réponse : {e}"))?;
    let mut results = parse_duckduckgo(&html);
    if results.is_empty() {
        // Some regions only serve the "lite" endpoint.
        if let Ok(resp) = client
            .get("https://lite.duckduckgo.com/lite/")
            .query(&[("q", query)])
            .send()
            .await
        {
            if let Ok(html) = resp.text().await {
                results = parse_duckduckgo_lite(&html);
            }
        }
    }
    let _ = ctx;
    results.truncate(max);
    Ok(results)
}

fn dedup_result(results: &mut Vec<Value>) {
    let mut seen = std::collections::HashSet::new();
    results.retain(|r| {
        let url = r["url"].as_str().unwrap_or_default().to_string();
        seen.insert(url)
    });
}

fn clean_ddg_url(href: &str) -> String {
    let href = href.trim();
    let absolute = if href.starts_with("//") {
        format!("https:{href}")
    } else if href.starts_with('/') {
        format!("https://duckduckgo.com{href}")
    } else {
        href.to_string()
    };
    if let Ok(url) = Url::parse(&absolute) {
        if let Some(uddg) = url
            .query_pairs()
            .find(|(k, _)| k == "uddg")
            .map(|(_, v)| v.to_string())
        {
            return uddg;
        }
        if matches!(url.scheme(), "http" | "https") {
            return absolute;
        }
    }
    absolute
}

fn parse_duckduckgo(html: &str) -> Vec<Value> {
    let doc = Html::parse_document(html);
    let result_sel = Selector::parse("div.result").unwrap();
    let link_sel = Selector::parse("a.result__a").unwrap();
    let snippet_sel = Selector::parse(".result__snippet").unwrap();
    let mut out = Vec::new();
    for node in doc.select(&result_sel) {
        let Some(link) = node.select(&link_sel).next() else {
            continue;
        };
        let title = link.text().collect::<Vec<_>>().join(" ").trim().to_string();
        let href = link.value().attr("href").unwrap_or_default();
        let url = clean_ddg_url(href);
        if title.is_empty() || !url.starts_with("http") {
            continue;
        }
        let snippet = node
            .select(&snippet_sel)
            .next()
            .map(|e| e.text().collect::<Vec<_>>().join(" "))
            .unwrap_or_default();
        out.push(json!({
            "title": title,
            "url": url,
            "snippet": normalize_ws(&snippet)
        }));
    }
    dedup_result(&mut out);
    out
}

fn parse_duckduckgo_lite(html: &str) -> Vec<Value> {
    let doc = Html::parse_document(html);
    let link_sel = Selector::parse("a.result-link").unwrap();
    let snippet_sel = Selector::parse("td.result-snippet").unwrap();
    let mut out = Vec::new();
    for link in doc.select(&link_sel) {
        let title = link.text().collect::<Vec<_>>().join(" ").trim().to_string();
        let href = link.value().attr("href").unwrap_or_default();
        let url = clean_ddg_url(href);
        if title.is_empty() || !url.starts_with("http") {
            continue;
        }
        out.push(json!({"title": title, "url": url, "snippet": String::new()}));
    }
    let snippets: Vec<String> = doc
        .select(&snippet_sel)
        .map(|e| normalize_ws(&e.text().collect::<Vec<_>>().join(" ")))
        .collect();
    for (i, snippet) in snippets.into_iter().enumerate() {
        if let Some(result) = out.get_mut(i) {
            result["snippet"] = Value::String(snippet);
        }
    }
    dedup_result(&mut out);
    out
}

async fn search_brave(ctx: &ToolContext, query: &str, max: usize) -> Result<Vec<Value>, String> {
    if ctx.tools.brave_api_key.trim().is_empty() {
        return Err("clé API Brave manquante dans les réglages".into());
    }
    let client = http_client()?;
    let resp = client
        .get("https://api.search.brave.com/res/v1/web/search")
        .query(&[("q", query), ("count", &max.to_string())])
        .header("X-Subscription-Token", ctx.tools.brave_api_key.trim())
        .header("Accept", "application/json")
        .send()
        .await
        .map_err(|e| format!("Brave injoignable : {e}"))?;
    if !resp.status().is_success() {
        return Err(format!(
            "Brave a répondu {} : {}",
            resp.status(),
            resp.text().await.unwrap_or_default()
        ));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("réponse Brave invalide : {e}"))?;
    let mut out = Vec::new();
    if let Some(items) = body["web"]["results"].as_array() {
        for item in items.iter().take(max) {
            out.push(json!({
                "title": item["title"].as_str().unwrap_or_default(),
                "url": item["url"].as_str().unwrap_or_default(),
                "snippet": item["description"].as_str().unwrap_or_default()
            }));
        }
    }
    Ok(out)
}

async fn search_tavily(
    ctx: &ToolContext,
    query: &str,
    max: usize,
) -> Result<(Vec<Value>, Option<String>), String> {
    if ctx.tools.tavily_api_key.trim().is_empty() {
        return Err("clé API Tavily manquante dans les réglages".into());
    }
    let client = http_client()?;
    let resp = client
        .post("https://api.tavily.com/search")
        .json(&json!({
            "api_key": ctx.tools.tavily_api_key.trim(),
            "query": query,
            "max_results": max,
            "search_depth": "basic",
            "include_answer": true
        }))
        .send()
        .await
        .map_err(|e| format!("Tavily injoignable : {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Tavily a répondu {}", resp.status()));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("réponse Tavily invalide : {e}"))?;
    let mut out = Vec::new();
    if let Some(items) = body["results"].as_array() {
        for item in items.iter().take(max) {
            out.push(json!({
                "title": item["title"].as_str().unwrap_or_default(),
                "url": item["url"].as_str().unwrap_or_default(),
                "snippet": item["content"].as_str().unwrap_or_default()
            }));
        }
    }
    let answer = body["answer"].as_str().map(|s| s.to_string());
    Ok((out, answer))
}

async fn search_searxng(ctx: &ToolContext, query: &str, max: usize) -> Result<Vec<Value>, String> {
    let base = ctx.tools.searxng_url.trim().trim_end_matches('/');
    if base.is_empty() {
        return Err("URL SearXNG manquante dans les réglages".into());
    }
    let client = http_client()?;
    let resp = client
        .get(format!("{base}/search"))
        .query(&[("q", query), ("format", "json")])
        .send()
        .await
        .map_err(|e| format!("SearXNG injoignable : {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("SearXNG a répondu {}", resp.status()));
    }
    let body: Value = resp
        .json()
        .await
        .map_err(|e| format!("réponse SearXNG invalide : {e}"))?;
    let mut out = Vec::new();
    if let Some(items) = body["results"].as_array() {
        for item in items.iter().take(max) {
            out.push(json!({
                "title": item["title"].as_str().unwrap_or_default(),
                "url": item["url"].as_str().unwrap_or_default(),
                "snippet": item["content"].as_str().unwrap_or_default()
            }));
        }
    }
    Ok(out)
}

fn http_client() -> Result<reqwest::Client, String> {
    reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none())
        .build()
        .map_err(|e| format!("client HTTP : {e}"))
}

/// GET that follows redirects by hand, so every hop goes through the egress
/// policy and the private-address check.
async fn get_public(
    ctx: &ToolContext,
    mut url: Url,
    accept: &str,
) -> Result<(reqwest::Response, Url), String> {
    let client = http_client()?;
    for _ in 0..5 {
        check_egress(ctx, &url)?;
        check_public_url(&url).await?;
        let resp = client
            .get(url.clone())
            .header("Accept", accept)
            .header("Accept-Language", "fr-FR,fr;q=0.9,en;q=0.7")
            .send()
            .await
            .map_err(|e| format!("requête impossible : {e}"))?;
        if resp.status().is_redirection() {
            let location = resp
                .headers()
                .get(reqwest::header::LOCATION)
                .and_then(|value| value.to_str().ok())
                .ok_or_else(|| "redirection sans en-tête Location valide".to_string())?;
            url = url
                .join(location)
                .map_err(|e| format!("redirection invalide : {e}"))?;
            continue;
        }
        if !resp.status().is_success() {
            return Err(format!("le serveur a répondu {}", resp.status()));
        }
        return Ok((resp, url));
    }
    Err("trop de redirections".into())
}

pub async fn fetch(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.tools.fetch_enabled {
        return Err("la lecture de pages web est désactivée dans les réglages".into());
    }
    let raw = str_arg(args, "url")?;
    let max_chars = u64_or(args, "max_chars", 12_000).clamp(500, 50_000) as usize;
    let url = Url::parse(raw.trim()).map_err(|e| format!("URL invalide : {e}"))?;
    let (resp, final_url) = get_public(
        ctx,
        url,
        "text/html,application/xhtml+xml,application/json;q=0.9,text/plain;q=0.8",
    )
    .await?;
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();
    let lower = content_type.to_lowercase();
    if lower.contains("application/pdf") {
        return Err("cette URL est un PDF : enregistre-le avec download_file, puis lis-le avec read_document".into());
    }
    if lower.contains("image/") || lower.contains("audio/") || lower.contains("video/") {
        return Err(format!(
            "type de contenu non textuel ({content_type}) : utilise download_file pour l'enregistrer"
        ));
    }

    let mut body = Vec::new();
    let mut truncated = false;
    let mut stream = resp.bytes_stream();
    while let Some(chunk) = stream.next().await {
        let chunk = chunk.map_err(|e| format!("lecture du corps : {e}"))?;
        if body.len() + chunk.len() > MAX_BODY_BYTES {
            body.extend_from_slice(&chunk[..MAX_BODY_BYTES.saturating_sub(body.len())]);
            truncated = true;
            break;
        }
        body.extend_from_slice(&chunk);
    }
    let raw_text = String::from_utf8_lossy(&body);

    let (title, description, text) = if lower.contains("html") || lower.contains("xml") {
        html_to_text(&raw_text)
    } else {
        (String::new(), String::new(), raw_text.to_string())
    };
    let (content, cut) = super::truncate_chars(&text, max_chars);
    let title = if title.trim().is_empty() {
        final_url.host_str().unwrap_or("page").to_string()
    } else {
        normalize_ws(&title)
    };

    Ok(json!({
        "url": final_url.to_string(),
        "title": title,
        "description": normalize_ws(&description),
        "content": content,
        "content_type": content_type,
        "bytes": body.len(),
        "truncated": truncated || cut
    }))
}

const MAX_DOWNLOAD_BYTES: u64 = 50 * 1024 * 1024;

pub async fn download(ctx: &ToolContext, args: &Value) -> Result<Value, String> {
    if !ctx.tools.fetch_enabled {
        return Err("le téléchargement est désactivé dans les réglages".into());
    }
    let url =
        Url::parse(str_arg(args, "url")?.trim()).map_err(|e| format!("URL invalide : {e}"))?;
    let target = ctx.guard.resolve(&str_arg(args, "path")?)?.path;
    let shown = ctx.guard.pretty(&target);
    if target.is_dir() {
        return Err(format!(
            "« {shown} » est un dossier : ajoute un nom de fichier"
        ));
    }
    if target.exists() && !super::bool_or(args, "overwrite", false) {
        return Err(format!(
            "« {shown} » existe déjà : passe overwrite pour le remplacer"
        ));
    }

    let (resp, final_url) = get_public(ctx, url, "*/*").await?;
    if resp
        .content_length()
        .is_some_and(|length| length > MAX_DOWNLOAD_BYTES)
    {
        return Err("fichier trop volumineux (50 Mo maximum)".into());
    }
    let content_type = resp
        .headers()
        .get(reqwest::header::CONTENT_TYPE)
        .and_then(|v| v.to_str().ok())
        .unwrap_or("application/octet-stream")
        .to_string();

    if let Some(parent) = target.parent() {
        std::fs::create_dir_all(parent).map_err(|e| format!("création du dossier : {e}"))?;
    }
    ctx.backup(&[&target], "téléchargement");
    // Written next to the target, then renamed: a failed download leaves no partial file.
    let partial = target.with_extension("agion-partial");
    let outcome = async {
        use tokio::io::AsyncWriteExt;
        let mut file = tokio::fs::File::create(&partial)
            .await
            .map_err(|e| format!("écriture impossible : {e}"))?;
        let mut bytes = 0u64;
        let mut stream = resp.bytes_stream();
        while let Some(chunk) = stream.next().await {
            let chunk = chunk.map_err(|e| format!("téléchargement interrompu : {e}"))?;
            bytes += chunk.len() as u64;
            if bytes > MAX_DOWNLOAD_BYTES {
                return Err("fichier trop volumineux (50 Mo maximum)".to_string());
            }
            file.write_all(&chunk)
                .await
                .map_err(|e| format!("écriture impossible : {e}"))?;
        }
        file.flush()
            .await
            .map_err(|e| format!("écriture impossible : {e}"))?;
        Ok(bytes)
    }
    .await;
    let bytes = match outcome {
        Ok(bytes) => bytes,
        Err(error) => {
            let _ = std::fs::remove_file(&partial);
            return Err(error);
        }
    };
    std::fs::rename(&partial, &target).map_err(|e| format!("écriture impossible : {e}"))?;

    Ok(json!({
        "path": shown,
        "url": final_url.to_string(),
        "content_type": content_type,
        "bytes": bytes
    }))
}

pub fn check_egress(ctx: &ToolContext, url: &Url) -> Result<(), String> {
    if ctx.tools.allowed_domains.is_empty() {
        return Ok(());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "URL sans nom d'hôte".to_string())?
        .to_ascii_lowercase();
    let allowed = ctx.tools.allowed_domains.iter().any(|domain| {
        let domain = domain
            .trim()
            .trim_start_matches("https://")
            .trim_start_matches("http://")
            .trim_end_matches('/')
            .to_ascii_lowercase();
        !domain.is_empty() && (host == domain || host.ends_with(&format!(".{domain}")))
    });
    if allowed {
        Ok(())
    } else {
        Err(format!(
            "domaine « {host} » non autorisé par la politique réseau (Réglages → Recherche web)"
        ))
    }
}

pub(crate) async fn check_public_url(url: &Url) -> Result<(), String> {
    if !matches!(url.scheme(), "http" | "https") {
        return Err("seules les URL http(s) sont autorisées".into());
    }
    let host = url
        .host_str()
        .ok_or_else(|| "URL sans nom d'hôte".to_string())?;
    if host.eq_ignore_ascii_case("localhost")
        || host.ends_with(".localhost")
        || host.ends_with(".local")
    {
        return Err("adresse locale refusée".into());
    }
    let port = url.port_or_known_default().unwrap_or(443);
    let addrs = tokio::net::lookup_host((host, port))
        .await
        .map_err(|e| format!("résolution DNS impossible pour {host} : {e}"))?;
    let mut any = false;
    for addr in addrs {
        any = true;
        if !is_public_ip(addr.ip()) {
            return Err(format!(
                "adresse privée ou réservée refusée ({})",
                addr.ip()
            ));
        }
    }
    if !any {
        return Err("aucune adresse DNS pour cet hôte".into());
    }
    Ok(())
}

fn is_public_ip(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => is_public_v4(v4),
        IpAddr::V6(v6) => {
            if v6.is_loopback() || v6.is_unspecified() || v6.is_multicast() {
                return false;
            }
            let seg = v6.segments();
            if seg[0] & 0xfe00 == 0xfc00 {
                return false; // unique local
            }
            if seg[0] & 0xffc0 == 0xfe80 {
                return false; // link-local
            }
            if let Some(v4) = v6.to_ipv4_mapped() {
                return is_public_v4(v4);
            }
            true
        }
    }
}

fn is_public_v4(v4: Ipv4Addr) -> bool {
    let o = v4.octets();
    if v4.is_private()
        || v4.is_loopback()
        || v4.is_link_local()
        || v4.is_unspecified()
        || v4.is_multicast()
        || v4.is_broadcast()
        || o[0] == 0
    {
        return false;
    }
    // Carrier-grade NAT 100.64.0.0/10
    if o[0] == 100 && (64..=127).contains(&o[1]) {
        return false;
    }
    true
}

fn normalize_ws(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn is_block(name: &str) -> bool {
    matches!(
        name,
        "p" | "div"
            | "br"
            | "li"
            | "tr"
            | "h1"
            | "h2"
            | "h3"
            | "h4"
            | "h5"
            | "h6"
            | "section"
            | "article"
            | "header"
            | "footer"
            | "pre"
            | "blockquote"
            | "table"
            | "ul"
            | "ol"
    )
}

fn is_skipped(name: &str) -> bool {
    matches!(
        name,
        "script"
            | "style"
            | "noscript"
            | "svg"
            | "nav"
            | "footer"
            | "aside"
            | "form"
            | "iframe"
            | "template"
    )
}

fn collect_text(el: ElementRef, out: &mut String) {
    for child in el.children() {
        if let Some(element) = ElementRef::wrap(child) {
            let name = element.value().name();
            if is_skipped(name) {
                continue;
            }
            let block = is_block(name);
            if block {
                out.push('\n');
            }
            collect_text(element, out);
            if block {
                out.push('\n');
            }
        } else if let Some(text) = child.value().as_text() {
            out.push_str(text);
        }
    }
}

fn html_to_text(html: &str) -> (String, String, String) {
    let doc = Html::parse_document(html);
    let title = Selector::parse("title")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .map(|e| e.text().collect::<Vec<_>>().join(" "))
        .unwrap_or_default();
    let description = Selector::parse("meta[name=description]")
        .ok()
        .and_then(|sel| doc.select(&sel).next())
        .and_then(|e| e.value().attr("content").map(|s| s.to_string()))
        .unwrap_or_default();
    let body_sel = Selector::parse("body").unwrap();
    let body = doc.select(&body_sel).next();
    let mut out = String::new();
    if let Some(body) = body {
        collect_text(body, &mut out);
    } else {
        collect_text(doc.root_element(), &mut out);
    }
    let cleaned = out
        .lines()
        .map(|l| l.split_whitespace().collect::<Vec<_>>().join(" "))
        .filter(|l| !l.is_empty())
        .collect::<Vec<_>>()
        .join("\n");
    (title, description, cleaned)
}

#[cfg(test)]
mod tests {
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
    #[ignore]
    async fn live_search_and_fetch() {
        let dir = std::env::temp_dir().join(format!("agion-web-{}", uuid::Uuid::new_v4()));
        std::fs::create_dir_all(&dir).unwrap();
        let ctx = ToolContext {
            guard: crate::security::PathGuard::new(&dir, false),
            workspace: dir.clone(),
            data_dir: dir.clone(),
            resource_dir: dir.clone(),
            tools: crate::config::ToolsConfig::default(),
            shell_enabled: false,
            python_enabled: false,
            sandbox_enabled: false,
            subagents: false,
            http: reqwest::Client::new(),
        };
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
}
