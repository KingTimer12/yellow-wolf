//! itch.io source plugin: free games tagged `wolf-rpg-editor`.
//!
//! Parsing lives in [`parse`] and is tested natively; the component glue below only exists
//! when built for WebAssembly.

pub mod parse;

#[cfg(target_family = "wasm")]
mod plugin {
    use crate::parse::{Upload, form_body, json_url, parse_csrf, parse_feed, parse_uploads};
    use std::collections::HashMap;
    use std::sync::Mutex;

    wit_bindgen::generate!({ path: "../wit", world: "source" });

    use wolf::source::http::{Request, fetch};

    const FEED: &str = "https://itch.io/games/free/tag-wolf-rpg-editor.xml";

    struct Cached {
        download_page: String,
        csrf: String,
        uploads: Vec<Upload>,
    }

    static CACHE: Mutex<Option<HashMap<String, Cached>>> = Mutex::new(None);

    fn send(method: &str, url: &str, headers: Vec<(String, String)>, body: Option<Vec<u8>>) -> Result<String, String> {
        let resp = fetch(&Request { method: method.into(), url: url.into(), headers, body })?;
        if !(200..300).contains(&resp.status) {
            return Err(format!("HTTP {} for {url}", resp.status));
        }
        Ok(String::from_utf8_lossy(&resp.body).into_owned())
    }

    fn post_form(url: &str, csrf: &str, referer: Option<&str>) -> Result<String, String> {
        let mut headers = vec![
            ("Content-Type".to_string(), "application/x-www-form-urlencoded".to_string()),
            ("X-Requested-With".to_string(), "XMLHttpRequest".to_string()),
        ];
        if let Some(r) = referer {
            headers.push(("Referer".into(), r.into()));
        }
        send("POST", url, headers, Some(form_body(csrf).into_bytes()))
    }

    fn game_url(game_id: &str) -> &str {
        game_id.trim_end_matches('/')
    }

    fn load_files(game_id: &str) -> Result<Vec<Upload>, String> {
        let game = game_url(game_id);
        if !game.starts_with("https://") {
            return Err(format!("not an itch.io game url: {game_id}"));
        }
        let page = send("GET", game, vec![], None)?;
        let csrf = parse_csrf(&page).ok_or("no csrf token on the game page")?;
        let reply = post_form(&format!("{game}/download_url"), &csrf, Some(game))?;
        let download_page = json_url(&reply).ok_or("paid or unavailable game: itch gave no download page")?;
        let html = send("GET", &download_page, vec![], None)?;
        let csrf = parse_csrf(&html).unwrap_or(csrf);
        let uploads = parse_uploads(&html);
        let mut cache = CACHE.lock().map_err(|_| "cache poisoned")?;
        cache
            .get_or_insert_with(HashMap::new)
            .insert(game.to_string(), Cached { download_page, csrf, uploads: uploads.clone() });
        Ok(uploads)
    }

    struct Itch;

    impl Guest for Itch {
        fn catalog(page: u32) -> Result<Vec<Game>, String> {
            let xml = send("GET", &format!("{FEED}?page={}", page.saturating_add(1)), vec![], None)?;
            Ok(parse_feed(&xml)?
                .into_iter()
                .map(|g| Game {
                    id: g.id,
                    title: g.title,
                    author: g.author,
                    cover: g.cover,
                    page: g.page,
                    version: None,
                    platforms: g.platforms,
                })
                .collect())
        }

        fn files(game_id: String) -> Result<Vec<File>, String> {
            Ok(load_files(&game_id)?
                .into_iter()
                .map(|u| File { id: u.id, name: u.name, size: u.size, platforms: u.platforms })
                .collect())
        }

        fn resolve(game_id: String, file_id: String) -> Result<Download, String> {
            let game = game_url(&game_id).to_string();
            let cached = CACHE.lock().map_err(|_| "cache poisoned")?.as_ref().is_some_and(|c| c.contains_key(&game));
            if !cached {
                load_files(&game)?;
            }
            let (download_page, csrf, name) = {
                let cache = CACHE.lock().map_err(|_| "cache poisoned")?;
                let c = cache.as_ref().and_then(|c| c.get(&game)).ok_or("game not loaded")?;
                let name = c.uploads.iter().find(|u| u.id == file_id).map(|u| u.name.clone());
                (c.download_page.clone(), c.csrf.clone(), name)
            };
            let name = name.ok_or_else(|| format!("no file {file_id} for {game}"))?;
            let reply = post_form(&format!("{game}/file/{file_id}"), &csrf, Some(&download_page))?;
            let url = json_url(&reply).ok_or_else(|| format!("itch gave no download url: {reply}"))?;
            Ok(Download { url, file_name: name, headers: vec![] })
        }
    }

    export!(Itch);
}
