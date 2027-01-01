//! HTTP clients and the rules on which addresses may be reached.

use super::*;

pub(super) fn http_client() -> Result<reqwest::Client, String> {
    client(false)
}

/// `public_only` connects only to the public addresses of a name, so a DNS
/// answer that changes after check_public_url (rebinding) cannot reach the
/// local network. Search providers keep the system resolver: a SearXNG
/// instance may be local on purpose.
pub(super) fn client(public_only: bool) -> Result<reqwest::Client, String> {
    let mut builder = reqwest::Client::builder()
        .user_agent(USER_AGENT)
        .timeout(std::time::Duration::from_secs(25))
        .redirect(reqwest::redirect::Policy::none());
    // Behind a proxy the resolver would also resolve the proxy, often private;
    // the proxy resolves the target, so only check_public_url's pre-check holds.
    if public_only && !proxy_configured(|name| std::env::var(name).ok()) {
        builder = builder.dns_resolver(std::sync::Arc::new(PublicResolver));
    }
    builder.build().map_err(|e| format!("client HTTP : {e}"))
}

/// Whether reqwest will use a proxy from the environment (the variables it reads).
pub(super) fn proxy_configured(var: impl Fn(&str) -> Option<String>) -> bool {
    [
        "HTTP_PROXY",
        "http_proxy",
        "HTTPS_PROXY",
        "https_proxy",
        "ALL_PROXY",
        "all_proxy",
    ]
    .iter()
    .any(|name| var(name).is_some_and(|value| !value.trim().is_empty()))
}

/// Resolver that drops every non-public address.
pub(super) struct PublicResolver;

impl reqwest::dns::Resolve for PublicResolver {
    fn resolve(&self, name: reqwest::dns::Name) -> reqwest::dns::Resolving {
        Box::pin(async move {
            let addrs: Vec<std::net::SocketAddr> = tokio::net::lookup_host((name.as_str(), 0))
                .await?
                .filter(|addr| is_public_ip(addr.ip()))
                .collect();
            if addrs.is_empty() {
                return Err(
                    format!("adresse privée ou réservée refusée ({})", name.as_str()).into(),
                );
            }
            Ok(Box::new(addrs.into_iter()) as reqwest::dns::Addrs)
        })
    }
}

/// GET that follows redirects by hand, so every hop goes through the egress
/// policy and the private-address check.
pub(super) async fn get_public(
    ctx: &ToolContext,
    url: Url,
    accept: &str,
) -> Result<(reqwest::Response, Url), String> {
    let (resp, url) = follow_redirects(ctx, url, accept).await?;
    if !resp.status().is_success() {
        return Err(format!("le serveur a répondu {}", resp.status()));
    }
    Ok((resp, url))
}

/// The first answer that is not a redirect, every hop checked by check_target.
pub(crate) async fn follow_redirects(
    ctx: &ToolContext,
    mut url: Url,
    accept: &str,
) -> Result<(reqwest::Response, Url), String> {
    for _ in 0..5 {
        check_target(ctx, &url).await?;
        // A local server started by the agent is reached through loopback on purpose.
        let resp = client(agent_server_port(&url).is_none())?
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
        return Ok((resp, url));
    }
    Err("trop de redirections".into())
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
            "domaine « {host} » non autorisé par la politique réseau (Réglages → Web, avec les réglages avancés)"
        ))
    }
}

/// Where fetch_url and browse may go: public addresses within the domain
/// policy, or a local server started by the agent in the background.
pub(crate) async fn check_target(ctx: &ToolContext, url: &Url) -> Result<(), String> {
    if let Some(port) = agent_server_port(url) {
        match super::super::shell::jobs::local_ports().get(&port) {
            Some(false) => return Ok(()),
            // AppContainer network isolation: nothing outside reaches it.
            Some(true) => {
                return Err(format!(
                    "le serveur du port {port} tourne dans le bac à sable, qui l'isole du réseau : il n'est pas joignable. Dis à l'utilisateur de désactiver « Sandbox pour Python et le shell » dans Réglages > Dossiers et autorisations pour tester un serveur local."
                ))
            }
            None => {}
        }
        return Err(format!(
            "adresse locale refusée : seul un serveur lancé par run_command avec background=true est accessible, et aucun ne tourne sur le port {port}"
        ));
    }
    check_egress(ctx, url)?;
    check_public_url(url).await
}

/// Port of a loopback http URL (localhost, 127.0.0.1, [::1]).
pub(crate) fn agent_server_port(url: &Url) -> Option<u16> {
    if url.scheme() != "http" && url.scheme() != "https" {
        return None;
    }
    let loopback = match url.host()? {
        url::Host::Domain(name) => name.eq_ignore_ascii_case("localhost"),
        url::Host::Ipv4(ip) => ip.is_loopback(),
        url::Host::Ipv6(ip) => ip.is_loopback(),
    };
    loopback.then(|| url.port_or_known_default()).flatten()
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

pub(super) fn is_public_ip(ip: IpAddr) -> bool {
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

pub(super) fn is_public_v4(v4: Ipv4Addr) -> bool {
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
