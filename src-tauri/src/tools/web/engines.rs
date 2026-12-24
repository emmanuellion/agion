//! Search engines behind web_search.

use super::*;

/// Bing's results as an RSS feed: no key, no page to take apart.
pub(super) async fn search_bing(query: &str, max: usize) -> Result<Vec<Value>, String> {
    let resp = http_client()?
        .get("https://www.bing.com/search")
        .query(&[("q", query), ("format", "rss")])
        .header("Accept-Language", "fr-FR,fr;q=0.9,en;q=0.7")
        .send()
        .await
        .map_err(|e| format!("Bing injoignable : {e}"))?;
    if !resp.status().is_success() {
        return Err(format!("Bing a répondu {}", resp.status()));
    }
    let mut results = parse_bing(&resp.text().await.map_err(|e| format!("lecture de la réponse : {e}"))?);
    results.truncate(max);
    Ok(results)
}

pub(super) fn parse_bing(rss: &str) -> Vec<Value> {
    let field = |item: &str, name: &str| {
        let text = item.split_once(&format!("<{name}>"))?.1.split_once(&format!("</{name}>"))?.0;
        // The HTML parser turns the entities back into characters.
        let text: String = Html::parse_fragment(text).root_element().text().collect();
        Some(normalize_ws(&text))
    };
    let mut out: Vec<Value> = rss
        .split("<item>")
        .skip(1)
        .filter_map(|item| {
            let url = field(item, "link").filter(|url| url.starts_with("http"))?;
            Some(json!({
                "title": field(item, "title")?,
                "url": url,
                "snippet": field(item, "description").unwrap_or_default()
            }))
        })
        .collect();
    dedup_result(&mut out);
    out
}

pub(super) async fn search_duckduckgo(query: &str, max: usize) -> Result<Vec<Value>, String> {
    let client = http_client()?;
    let url = "https://html.duckduckgo.com/html/";
    let resp = client
        .get(url)
        .query(&[("q", query), ("kl", "fr-fr")])
        .header("Accept-Language", "fr-FR,fr;q=0.9,en;q=0.7")
        .send()
        .await
        .map_err(|e| format!("DuckDuckGo injoignable : {e}"))?;
    let status = resp.status();
    if !status.is_success() {
        return Err(format!("DuckDuckGo a répondu {status}"));
    }
    let html = resp
        .text()
        .await
        .map_err(|e| format!("lecture de la réponse : {e}"))?;
    // Searches in quick succession get an anti-bot page (often status 202).
    if status.as_u16() == 202 || is_anti_bot(&html) {
        return Err("DuckDuckGo bloque un moment les recherches automatiques trop rapprochées".into());
    }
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
    results.truncate(max);
    Ok(results)
}

/// DuckDuckGo's challenge page asks to prove a human is searching.
pub(super) fn is_anti_bot(html: &str) -> bool {
    html.contains("anomaly-modal") || html.contains("anomaly.js") || html.contains("challenge-form")
}

pub(super) fn dedup_result(results: &mut Vec<Value>) {
    let mut seen = std::collections::HashSet::new();
    results.retain(|r| {
        let url = r["url"].as_str().unwrap_or_default().to_string();
        seen.insert(url)
    });
}

pub(super) fn clean_ddg_url(href: &str) -> String {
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

pub(super) fn parse_duckduckgo(html: &str) -> Vec<Value> {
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

pub(super) fn parse_duckduckgo_lite(html: &str) -> Vec<Value> {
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

pub(super) async fn search_brave(ctx: &ToolContext, query: &str, max: usize) -> Result<Vec<Value>, String> {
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

pub(super) async fn search_tavily(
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

pub(super) async fn search_searxng(ctx: &ToolContext, query: &str, max: usize) -> Result<Vec<Value>, String> {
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
