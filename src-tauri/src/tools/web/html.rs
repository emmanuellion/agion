//! Turns a web page into text.

use super::*;

pub(super) fn normalize_ws(input: &str) -> String {
    input.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub(super) fn is_block(name: &str) -> bool {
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

pub(super) fn is_skipped(name: &str) -> bool {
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

pub(super) fn collect_text(el: ElementRef, out: &mut String) {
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

pub(super) fn html_to_text(html: &str) -> (String, String, String) {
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
