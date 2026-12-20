//! Test-only source plugin used by `wolf-plugin`'s host tests.

wit_bindgen::generate!({ path: "../wit", world: "source" });

use wolf::source::http::{Request, fetch};

struct TestSrc;

fn get(url: &str) -> Result<String, String> {
    let resp = fetch(&Request { method: "GET".into(), url: url.into(), headers: vec![], body: None })?;
    Ok(String::from_utf8_lossy(&resp.body).into_owned())
}

impl Guest for TestSrc {
    fn catalog(page: u32) -> Result<Vec<Game>, String> {
        let body = match page {
            0 => get("https://allowed.test/list")?,
            1 => get("https://other.test/")?,
            2 => {
                let mut n: u64 = 0;
                loop {
                    n = std::hint::black_box(n.wrapping_add(1));
                }
            }
            3 => get("http://allowed.test/")?,
            _ => {
                let headers = vec![("Host".to_string(), "evil.test".to_string())];
                let resp = fetch(&Request { method: "GET".into(), url: "https://allowed.test/".into(), headers, body: None })?;
                String::from_utf8_lossy(&resp.body).into_owned()
            }
        };
        Ok(vec![Game {
            id: "1".into(),
            title: body,
            author: "test".into(),
            cover: None,
            page: "https://allowed.test/1".into(),
            version: None,
            platforms: vec!["windows".into()],
        }])
    }

    fn files(_game_id: String) -> Result<Vec<File>, String> {
        Ok(vec![])
    }

    fn resolve(_game_id: String, _file_id: String) -> Result<Download, String> {
        Err("nope".into())
    }
}

export!(TestSrc);
