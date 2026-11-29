use super::animation::Animation;
use std::{io::Read, net::IpAddr, sync::Arc, time::Duration};
use ureq::unversioned::{
    resolver::{DefaultResolver, ResolvedSocketAddrs, Resolver},
    transport::{DefaultConnector, NextTimeout},
};
use url::Url;

const DOWNLOAD_LIMIT: usize = 2 * 1024 * 1024;
pub enum Preview {
    Card(String, String),
    Gif(Arc<[u8]>, eframe::egui::ColorImage),
    GifLink,
}

#[derive(Debug)]
struct PublicResolver;
fn public(ip: IpAddr) -> bool {
    let routable = ip_network::IpNetwork::from(ip).is_global() && !ip.is_multicast();
    match ip {
        IpAddr::V4(_) => routable,
        IpAddr::V6(ip) => {
            let [first, second, ..] = ip.segments();
            routable
                && first & 0xe000 == 0x2000
                && first != 0x2002
                && !(first == 0x2001 && (second < 0x200 || second == 0xdb8))
        }
    }
}
impl Resolver for PublicResolver {
    fn resolve(
        &self,
        uri: &ureq::http::Uri,
        cfg: &ureq::config::Config,
        timeout: NextTimeout,
    ) -> Result<ResolvedSocketAddrs, ureq::Error> {
        let addresses = DefaultResolver::default().resolve(uri, cfg, timeout)?;
        if addresses.iter().all(|a| public(a.ip())) {
            Ok(addresses)
        } else {
            Err(ureq::Error::HostNotFound)
        }
    }
}
fn valid(url: &Url) -> bool {
    matches!(url.scheme(), "http" | "https")
        && url.host().is_some()
        && url.username().is_empty()
        && url.password().is_none()
        && url.port().is_none()
        && url.as_str().len() <= 2048
}
pub fn load(link: &str, gif: bool) -> Option<Preview> {
    let config = ureq::Agent::config_builder()
        .proxy(None)
        .user_agent(concat!(
            "Gewnabber/",
            env!("CARGO_PKG_VERSION"),
            " (+https://github.com/tomengland/gewnabber)"
        ))
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(5)))
        .build();
    let agent = ureq::Agent::with_parts(config, DefaultConnector::default(), PublicResolver);
    let mut url = Url::parse(link).ok()?;
    for _ in 0..4 {
        if !valid(&url) {
            return None;
        }
        let mut res = agent
            .get(url.as_str())
            .header("Accept-Encoding", "identity")
            .call()
            .ok()?;
        if res.status().is_redirection() {
            url = url
                .join(res.headers().get("location")?.to_str().ok()?)
                .ok()?;
            continue;
        }
        if !res.status().is_success() {
            return None;
        }
        let mime = res
            .headers()
            .get("content-type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("")
            .split(';')
            .next()?
            .trim()
            .to_ascii_lowercase();
        let mut reader = res.body_mut().as_reader();
        let mut head = [0; 6];
        reader.read_exact(&mut head).ok()?;
        let mut data = head.to_vec();
        if &head == b"GIF89a" || &head == b"GIF87a" {
            if !gif {
                return Some(Preview::GifLink);
            }
            reader
                .take((DOWNLOAD_LIMIT - 5) as u64)
                .read_to_end(&mut data)
                .ok()?;
            if data.len() > DOWNLOAD_LIMIT {
                return None;
            }
            let data: Arc<[u8]> = data.into();
            let (poster, _) = Animation::new(data.clone())?.frame()?;
            return Some(Preview::Gif(data, poster));
        }
        if gif || !matches!(mime.as_str(), "text/html" | "application/xhtml+xml") {
            return None;
        }
        return read_card(reader, data);
    }
    None
}
fn read_card(mut reader: impl Read, mut data: Vec<u8>) -> Option<Preview> {
    for limit in [48 * 1024, 192 * 1024, 512 * 1024] {
        let remaining = limit - data.len();
        let read = reader
            .by_ref()
            .take(remaining as u64)
            .read_to_end(&mut data)
            .ok()?;
        if let Some(preview) = card(&String::from_utf8_lossy(&data)) {
            return Some(preview);
        }
        if read < remaining {
            break;
        }
    }
    None
}

fn clean(s: &str, limit: usize) -> String {
    s.split_whitespace()
        .collect::<Vec<_>>()
        .join(" ")
        .chars()
        .take(limit)
        .collect()
}
fn card(html: &str) -> Option<Preview> {
    let doc = scraper::Html::parse_document(html);
    let mut title = String::new();
    let mut desc = String::new();
    let mut fallback = String::new();
    for el in doc.select(&scraper::Selector::parse("head meta,head title").ok()?) {
        if el.value().name() == "title" {
            fallback = clean(&el.text().collect::<String>(), 128);
        } else if let Some(content) = el.attr("content") {
            match el
                .attr("property")
                .or_else(|| el.attr("name"))
                .unwrap_or("")
                .to_ascii_lowercase()
                .as_str()
            {
                "og:title" => title = clean(content, 128),
                "og:description" => desc = clean(content, 192),
                "description" if desc.is_empty() => desc = clean(content, 192),
                _ => {}
            }
        }
    }
    if title.is_empty() {
        title = fallback;
    }
    (!title.is_empty()).then_some(Preview::Card(title, desc))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn late_title_with_bounded_download() {
        for (offset, expected) in [(250_000, true), (525_000, false)] {
            let html = format!(
                "<html><head><!--{}--><title>Fleet news</title>",
                " ".repeat(offset)
            );
            let mut input = std::io::Cursor::new(html.as_bytes());
            let result = read_card(&mut input, Vec::new());
            assert_eq!(
                matches!(result, Some(Preview::Card(t, _)) if t == "Fleet news"),
                expected
            );
            assert!(input.position() <= 512 * 1024);
        }
    }

    #[test]
    #[ignore = "manual network diagnostic with GEWNABBER_TEST_URL"]
    fn check_live_card() {
        let url = std::env::var("GEWNABBER_TEST_URL").unwrap();
        let Some(Preview::Card(title, _)) = load(&url, false) else {
            panic!("No card returned");
        };
        println!("{title}");
    }

    #[test]
    fn preview_destinations_and_metadata() {
        for address in [
            "127.0.0.1",
            "10.0.0.1",
            "169.254.169.254",
            "100.64.1.2",
            "::1",
            "::ffff:127.0.0.1",
            "fc00::1",
            "2002::1",
        ] {
            assert!(!public(address.parse().unwrap()), "{address}");
        }
        assert!(public("1.1.1.1".parse().unwrap()));
        assert!(!valid(
            &Url::parse("https://pilot:password@example.org").unwrap()
        ));
        assert!(
            matches!(card("<title>Fallback</title><meta content='Fleet &amp; Friends' property='og:title'><meta name='description' content=' Join  up '>"),Some(Preview::Card(t,d)) if t == "Fleet & Friends" && d == "Join up")
        );
    }
}
