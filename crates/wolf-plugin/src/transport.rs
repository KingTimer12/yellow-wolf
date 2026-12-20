use std::time::Duration;

const MAX_BODY: u64 = 16 * 1024 * 1024;

/// A request from a plugin, after the host's scheme and host checks.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpRequest {
    pub method: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub body: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HttpResponse {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// Sends plugin requests; swapped for a fake in tests.
pub trait Transport: Send {
    fn send(&mut self, req: HttpRequest) -> Result<HttpResponse, String>;
}

/// Real transport: one agent (and cookie jar) per plugin, no redirects, 16 MiB bodies.
pub struct UreqTransport {
    agent: ureq::Agent,
}

impl Default for UreqTransport {
    fn default() -> Self {
        Self::new()
    }
}

impl UreqTransport {
    pub fn new() -> Self {
        let agent = ureq::Agent::config_builder()
            .max_redirects(0)
            .max_redirects_will_error(false)
            .http_status_as_error(false)
            .timeout_global(Some(Duration::from_secs(60)))
            .build()
            .into();
        Self { agent }
    }
}

impl Transport for UreqTransport {
    fn send(&mut self, req: HttpRequest) -> Result<HttpResponse, String> {
        let mut builder = ureq::http::Request::builder().method(req.method.as_str()).uri(req.url.as_str());
        for (k, v) in &req.headers {
            builder = builder.header(k.as_str(), v.as_str());
        }
        let result = match req.body {
            Some(body) => self.agent.run(builder.body(body).map_err(|e| e.to_string())?),
            None => self.agent.run(builder.body(()).map_err(|e| e.to_string())?),
        };
        let mut resp = result.map_err(|e| format!("{e}"))?;
        let status = resp.status().as_u16();
        let headers = resp
            .headers()
            .iter()
            .map(|(k, v)| (k.as_str().to_string(), String::from_utf8_lossy(v.as_bytes()).into_owned()))
            .collect();
        let body = resp.body_mut().with_config().limit(MAX_BODY).read_to_vec().map_err(|e| format!("{e}"))?;
        Ok(HttpResponse { status, headers, body })
    }
}
