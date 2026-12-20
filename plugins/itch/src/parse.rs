//! Pure parsing of itch.io responses, tested natively.

use scraper::{Html, Selector};
use serde::Deserialize;

/// A game from the RSS feed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FeedGame {
    pub id: String,
    pub title: String,
    pub author: String,
    pub cover: Option<String>,
    pub page: String,
    pub platforms: Vec<String>,
}

/// An upload (downloadable file) from a game's download page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub id: String,
    pub name: String,
    pub size: Option<u64>,
    pub platforms: Vec<String>,
}

#[derive(Deserialize)]
struct Rss {
    channel: Channel,
}

#[derive(Deserialize)]
struct Channel {
    #[serde(default)]
    item: Vec<Item>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Item {
    link: String,
    plain_title: Option<String>,
    title: Option<String>,
    imageurl: Option<String>,
    price: Option<String>,
}

fn is_free(price: Option<&str>) -> bool {
    price.is_none_or(|p| p.chars().filter(char::is_ascii_digit).all(|c| c == '0'))
}

/// `https://kobato-games.itch.io/x` → `kobato-games`.
fn author_of(link: &str) -> String {
    let host = link.split_once("://").map_or(link, |(_, r)| r).split('/').next().unwrap_or_default();
    host.strip_suffix(".itch.io").unwrap_or(host).to_string()
}

/// Platform names (`windows`, `osx`, `linux`, `android`) whose tag holds `yes`, in feed order.
fn platforms_of(item_xml: &str) -> Vec<String> {
    let mut out = Vec::new();
    let Some(start) = item_xml.find("<platforms>") else { return out };
    let rest = &item_xml[start + "<platforms>".len()..];
    let body = rest.split("</platforms>").next().unwrap_or_default();
    let mut reader = quick_xml::Reader::from_str(body);
    let mut current: Option<String> = None;
    loop {
        match reader.read_event() {
            Ok(quick_xml::events::Event::Start(e)) => current = Some(e.name().as_ref().to_string()),
            Ok(quick_xml::events::Event::Text(t)) => {
                if let Some(name) = current.take()
                    && AsRef::<str>::as_ref(&t).trim().eq_ignore_ascii_case("yes")
                {
                    out.push(name);
                }
            }
            Ok(quick_xml::events::Event::Eof) | Err(_) => break,
            _ => {}
        }
    }
    out
}

/// Free games of an itch.io RSS feed; paid items are skipped.
pub fn parse_feed(xml: &str) -> Result<Vec<FeedGame>, String> {
    let rss: Rss = quick_xml::de::from_str(xml).map_err(|e| format!("bad itch feed: {e}"))?;
    let item_xmls: Vec<&str> = xml.split("<item>").skip(1).collect();
    let mut games = Vec::new();
    for (i, item) in rss.channel.item.into_iter().enumerate() {
        if !is_free(item.price.as_deref()) {
            continue;
        }
        let title = item.plain_title.or(item.title).unwrap_or_else(|| item.link.clone());
        games.push(FeedGame {
            id: item.link.clone(),
            title,
            author: author_of(&item.link),
            cover: item.imageurl.filter(|u| !u.is_empty()),
            page: item.link,
            platforms: item_xmls.get(i).map(|x| platforms_of(x)).unwrap_or_default(),
        });
    }
    Ok(games)
}

fn selector(css: &str) -> Selector {
    Selector::parse(css).unwrap_or_else(|_| unreachable!("static selector {css}"))
}

/// The page's `csrf_token` (from `<meta name="csrf_token">` or a form input).
pub fn parse_csrf(html: &str) -> Option<String> {
    let doc = Html::parse_document(html);
    let sel = selector("meta[name=csrf_token], input[name=csrf_token]");
    doc.select(&sel).find_map(|e| e.value().attr("value").or_else(|| e.value().attr("content")).map(str::to_string))
}

fn platform_from_title(title: &str) -> Option<&'static str> {
    let t = title.to_ascii_lowercase();
    if t.contains("windows") {
        Some("windows")
    } else if t.contains("mac") || t.contains("osx") {
        Some("osx")
    } else if t.contains("linux") {
        Some("linux")
    } else if t.contains("android") {
        Some("android")
    } else {
        None
    }
}

/// Uploads listed on a game's download page.
pub fn parse_uploads(html: &str) -> Vec<Upload> {
    let doc = Html::parse_document(html);
    let (upload, button, name, size, icon) = (
        selector(".upload"),
        selector(".download_btn"),
        selector(".upload_name .name"),
        selector(".file_size"),
        selector(".download_platforms .icon"),
    );
    doc.select(&upload)
        .filter_map(|u| {
            let id = u.select(&button).find_map(|b| b.value().attr("data-upload_id"))?.to_string();
            let name = u
                .select(&name)
                .next()
                .map(|n| n.value().attr("title").map(str::to_string).unwrap_or_else(|| n.text().collect()))?;
            let size = u.select(&size).next().and_then(|s| parse_size(&s.text().collect::<String>()));
            let mut platforms: Vec<String> = Vec::new();
            for p in u.select(&icon).filter_map(|i| i.value().attr("title").and_then(platform_from_title)) {
                if !platforms.iter().any(|x| x == p) {
                    platforms.push(p.to_string());
                }
            }
            Some(Upload { id, name, size, platforms })
        })
        .collect()
}

/// `29 MB` → bytes (1024-based, rounded down).
pub fn parse_size(text: &str) -> Option<u64> {
    let mut parts = text.split_whitespace();
    let number: f64 = parts.next()?.replace(',', "").parse().ok()?;
    let mult = match parts.next()?.to_ascii_lowercase().as_str() {
        "b" | "byte" | "bytes" => 1u64,
        "kb" => 1 << 10,
        "mb" => 1 << 20,
        "gb" => 1 << 30,
        _ => return None,
    };
    Some((number * mult as f64) as u64)
}

/// The `url` field of an itch JSON reply.
pub fn json_url(json: &str) -> Option<String> {
    let v: serde_json::Value = serde_json::from_str(json).ok()?;
    v.get("url")?.as_str().map(str::to_string)
}

/// Form body carrying the csrf token.
pub fn form_body(csrf: &str) -> String {
    form_urlencoded::Serializer::new(String::new()).append_pair("csrf_token", csrf).finish()
}

#[cfg(test)]
mod tests {
    use super::*;

    const FEED: &str = include_str!("../tests/fixtures/feed.xml");
    const GAME: &str = include_str!("../tests/fixtures/game.html");
    const DOWNLOAD: &str = include_str!("../tests/fixtures/download.html");

    #[test]
    fn feed_lists_free_games() {
        let games = parse_feed(FEED).expect("feed parses");
        assert_eq!(games.len(), 3);
        let g = &games[0];
        assert_eq!(g.id, "https://bunnyden-studios.itch.io/kaiju-girlfriend");
        assert_eq!(g.page, g.id);
        assert_eq!(g.title, "Kaiju Girlfriend: That time I started dating a monster girl");
        assert_eq!(g.author, "bunnyden-studios");
        assert!(g.cover.as_deref().is_some_and(|c| c.starts_with("https://img.itch.zone/")));
        assert_eq!(g.platforms, vec!["windows".to_string()]);
    }

    #[test]
    fn feed_skips_paid_items() {
        let xml = r#"<?xml version="1.0"?><rss><channel><title>t</title>
            <item><guid>https://a.itch.io/paid</guid><title>P</title><plainTitle>Paid</plainTitle><price>$4.99</price><link>https://a.itch.io/paid</link><platforms><windows>yes</windows></platforms></item>
            <item><guid>https://b.itch.io/free</guid><title>F</title><plainTitle>Free</plainTitle><price>$0.00</price><link>https://b.itch.io/free</link><platforms><windows>yes</windows><linux>no</linux><osx>yes</osx></platforms></item>
            </channel></rss>"#;
        let games = parse_feed(xml).expect("parses");
        assert_eq!(games.len(), 1);
        assert_eq!(games[0].title, "Free");
        assert_eq!(games[0].cover, None);
        assert_eq!(games[0].platforms, vec!["windows".to_string(), "osx".to_string()]);
    }

    #[test]
    fn empty_feed_is_empty() {
        let xml = r#"<?xml version="1.0"?><rss><channel><title>t</title></channel></rss>"#;
        assert!(parse_feed(xml).expect("parses").is_empty());
    }

    #[test]
    fn csrf_from_game_page() {
        assert_eq!(parse_csrf(GAME).as_deref(), Some("game-token=="));
        assert_eq!(parse_csrf("<html></html>"), None);
    }

    #[test]
    fn uploads_from_download_page() {
        let ups = parse_uploads(DOWNLOAD);
        assert_eq!(ups.len(), 2);
        assert_eq!((ups[0].id.as_str(), ups[0].name.as_str()), ("9013385", "dungeon5min.zip"));
        assert_eq!(ups[0].size, Some(29 * 1024 * 1024));
        assert_eq!(ups[0].platforms, vec!["windows".to_string()]);
        assert_eq!((ups[1].id.as_str(), ups[1].name.as_str()), ("9013405", "Credits.txt"));
        assert_eq!(ups[1].size, Some(1228));
        assert!(ups[1].platforms.is_empty());
    }

    #[test]
    fn sizes_parse() {
        assert_eq!(parse_size("29 MB"), Some(29 * 1024 * 1024));
        assert_eq!(parse_size("1.2 kB"), Some(1228));
        assert_eq!(parse_size("3 GB"), Some(3 * 1024 * 1024 * 1024));
        assert_eq!(parse_size("512 bytes"), Some(512));
        assert_eq!(parse_size("lots"), None);
    }

    #[test]
    fn json_url_reads_escaped_url() {
        assert_eq!(json_url(r#"{"url":"https:\/\/a.itch.io\/x"}"#).as_deref(), Some("https://a.itch.io/x"));
        assert_eq!(json_url(r#"{"errors":["x"]}"#), None);
        assert_eq!(json_url("not json"), None);
    }

    #[test]
    fn form_body_encodes_token() {
        assert_eq!(form_body("a+b=="), "csrf_token=a%2Bb%3D%3D");
    }
}
