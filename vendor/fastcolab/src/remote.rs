//! Native Jupyter contents operations for already-authorized runtimes.
use crate::local::{Store, fresh, quote};
use anyhow::{Context, Result, bail, ensure};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::path::Path;
use std::sync::LazyLock;
use std::time::Duration;
use url::Url;

// Reuse TLS connections in "shell". Never follow a redirect with a runtime token.
static HTTP: LazyLock<ureq::Agent> = LazyLock::new(|| {
    ureq::Agent::config_builder()
        .max_redirects(0)
        .http_status_as_error(false)
        .timeout_connect(Some(Duration::from_secs(30)))
        .timeout_recv_response(Some(Duration::from_secs(300)))
        .timeout_recv_body(Some(Duration::from_secs(300)))
        .build()
        .into()
});

pub struct Session<'a> {
    pub store: &'a Store,
    pub name: &'a str,
    pub state: &'a Value,
    pub base: Url,
    pub token: &'a str,
}

fn checked(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<ureq::Body> {
    // Transport errors may contain the complete request URI, including credentials.
    let response = response.map_err(|_| {
        anyhow::anyhow!("Runtime transport failed. Check network, proxy and TLS settings.")
    })?;
    let status = response.status();
    if matches!(status.as_u16(), 401 | 403) {
        bail!("HTTP {status}. Run 'fastcolab sessions' to refresh session credentials.");
    }
    ensure!(status.is_success(), "Runtime returned HTTP {status}");
    Ok(response.into_body())
}

fn response_json(mut body: ureq::Body) -> Result<Value> {
    body.with_config()
        .limit(1024 * 1024 * 1024)
        .read_json()
        .map_err(|_| anyhow::anyhow!("Failed to read runtime JSON (limit 1 GiB)"))
}

impl<'a> Session<'a> {
    pub fn new(store: &'a Store, name: &'a str, state: &'a Value) -> Option<Self> {
        if !fresh(state) || state["name"] != name || !state["endpoint"].is_string() {
            return None;
        }
        let base = Url::parse(state["url"].as_str()?).ok()?;
        let host = base.host_str()?;
        let google = base.scheme() == "https"
            && (host.ends_with(".colab.dev")
                || host.ends_with(".googleusercontent.com")
                || host == "colab.research.google.com");
        let loopback = base.scheme() == "http" && matches!(host, "127.0.0.1" | "[::1]");
        if (!google && !loopback)
            || !base.username().is_empty()
            || base.password().is_some()
            || base.query().is_some()
            || base.fragment().is_some()
        {
            return None;
        }
        Some(Self {
            store,
            name,
            state,
            base,
            token: state["token"].as_str()?,
        })
    }

    pub fn start_kernel(&self) -> Result<String> {
        let uri = format!("{}/api/kernels", self.base.as_str().trim_end_matches('/'));
        let res = HTTP
            .post(uri)
            .header("X-Colab-Client-Agent", "colab-cli")
            .header("X-Colab-Runtime-Proxy-Token", self.token)
            .header("Authorization", format!("Bearer {}", self.token))
            .send_json(json!({"name":"python3","path":null}));
        let kernel = response_json(checked(res)?)?;
        Ok(kernel["id"]
            .as_str()
            .context("Kernel start returned no id")?
            .to_owned())
    }

    fn uri(&self, path: &str, download: bool) -> Result<String> {
        ensure!(
            !path.split('/').any(|v| matches!(v, "." | "..")),
            "Specify the full runtime path without . or .. components"
        );
        let remote = quote(path.trim_matches('/'), true);
        let token = quote(self.token, false);
        let base = self.base.as_str().trim_end_matches('/');
        let extra = if download { "&content=1" } else { "" };
        Ok(format!(
            "{base}/api/contents/{remote}?authuser=0&colab-runtime-proxy-token={token}{extra}"
        ))
    }

    fn log(&self, event: Value) -> Result<()> {
        self.store
            .event(self.name, "file_operation", event)
            .context("Operation completed, but the history write failed")
    }

    pub fn list(&self, path: &str) -> Result<()> {
        let mut data = response_json(checked(HTTP.get(self.uri(path, false)?).call())?)?;
        if data["type"] == "directory" {
            let items = data["content"]
                .as_array_mut()
                .context("Expected directory contents")?;
            items.sort_by(|a, b| {
                let key = |x: &Value| x["type"] != "directory";
                key(a)
                    .cmp(&key(b))
                    .then_with(|| a["name"].as_str().cmp(&b["name"].as_str()))
            });
            for item in items {
                println!(
                    "{}{}",
                    item["name"].as_str().unwrap_or(""),
                    if item["type"] == "directory" { "/" } else { "" }
                );
            }
        } else {
            println!("{}", data["name"].as_str().context("Missing file name")?);
        }
        self.log(json!({"op":"ls","path":path}))
    }

    pub fn upload(&self, local: &Path, remote: &str) -> Result<()> {
        let bytes = std::fs::read(local).context("Cannot read upload file")?;
        let body = json!({"name":remote.rsplit('/').next(),"path":remote,"type":"file","format":"base64","content":STANDARD.encode(bytes),"chunk":1});
        checked(HTTP.put(self.uri(remote, false)?).send_json(body))?;
        self.log(json!({"op":"upload","remote":remote,"local":local}))?;
        println!("[colab] Uploaded '{}' to '{remote}'", local.display());
        Ok(())
    }

    pub fn download(&self, remote: &str, local: &Path) -> Result<()> {
        let data = response_json(checked(HTTP.get(self.uri(remote, true)?).call())?)?;
        ensure!(
            data["type"] != "directory",
            "Cannot download a directory: {remote}"
        );
        let content = data.get("content").context("Missing file contents")?;
        let bytes = match data["format"].as_str() {
            Some("base64") => decode(content.as_str().context("Expected base64 data")?)?,
            Some("json") => serde_json::to_vec_pretty(content)?,
            _ => content
                .as_str()
                .context("Expected a text file")?
                .as_bytes()
                .to_vec(),
        };
        std::fs::write(local, bytes).context("Cannot write download")?;
        self.log(json!({"op":"download","remote":remote,"local":local}))?;
        println!("[colab] Downloaded '{remote}' to '{}'", local.display());
        Ok(())
    }

    pub fn remove(&self, path: &str) -> Result<()> {
        ensure!(
            !path.trim_matches('/').is_empty(),
            "Refusing to delete the runtime root"
        );
        checked(HTTP.delete(self.uri(path, false)?).call())?;
        self.log(json!({"op":"rm","path":path}))?;
        println!("[colab] Deleted {path}");
        Ok(())
    }
}

pub fn decode(text: &str) -> Result<Vec<u8>> {
    let data: Vec<_> = text.bytes().filter(|c| !c.is_ascii_whitespace()).collect();
    Ok(STANDARD.decode(data)?)
}
