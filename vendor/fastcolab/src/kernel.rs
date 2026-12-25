//! Plain Python execution using Jupyter's default WebSocket protocol.
use crate::remote::{Session, decode};
use anyhow::{Context, Result, anyhow, bail, ensure};
use chrono::{Local, Utc};
use serde_json::{Value, json};
use std::io::{self, IsTerminal, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::path::PathBuf;
use std::time::{Duration, Instant};
use tungstenite::{Message, WebSocket, client::IntoClientRequest, stream::MaybeTlsStream};
use uuid::Uuid;

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;
// Owned only by the interactive loop. Drop the connection on any failure,
// backend switch, credential change, or prolonged inactivity.
pub struct Link {
    key: (String, String, String, String),
    socket: Socket,
    used: Instant,
}

impl Drop for Link {
    fn drop(&mut self) {
        let _ = self.socket.close(None);
    }
}
const SETUP: &str = "import os, warnings; warnings.filterwarnings('ignore', message='To exit: use'); os.makedirs('/content', exist_ok=True); os.chdir('/content')";

#[derive(clap::Args)]
pub struct Options {
    #[arg(short, long)]
    pub session: Option<String>,
    #[arg(short, long, conflicts_with = "code")]
    pub file: Option<PathBuf>,
    #[arg(long)]
    pub code: Option<String>,
    #[arg(long)]
    output_image: Option<PathBuf>,
    #[arg(long, default_value = "30")]
    timeout: f64,
    #[arg(long)]
    env: Vec<String>,
}

fn connect(session: &Session, kid: &str, sid: &str) -> Result<Socket> {
    let mut url = session.base.clone();
    let scheme = if url.scheme() == "https" { "wss" } else { "ws" };
    let origin = url.origin().ascii_serialization();
    url.set_scheme(scheme)
        .map_err(|_| anyhow!("Invalid runtime scheme"))?;
    url.path_segments_mut()
        .map_err(|_| anyhow!("Invalid runtime path"))?
        .pop_if_empty()
        .extend(["api", "kernels", kid, "channels"]);
    url.query_pairs_mut()
        .append_pair("session_id", sid)
        .append_pair("token", session.token)
        .append_pair("colab-runtime-proxy-token", session.token);
    let mut req = url
        .as_str()
        .into_client_request()
        .map_err(|_| anyhow!("Invalid WebSocket URL"))?;
    let headers = req.headers_mut();
    headers.insert("X-Colab-Client-Agent", "colab-cli".parse()?);
    headers.insert(
        "X-Colab-Runtime-Proxy-Token",
        session.token.parse().context("Invalid runtime header")?,
    );
    headers.insert("Origin", origin.parse()?);
    let addresses = (
        url.host_str()
            .context("No runtime host")?
            .trim_matches(['[', ']']),
        url.port_or_known_default().unwrap(),
    )
        .to_socket_addrs()?;
    let tcp = addresses
        .filter_map(|addr| TcpStream::connect_timeout(&addr, Duration::from_secs(15)).ok())
        .next()
        .context("Could not connect to the kernel. If a proxy is required, use --upstream.")?;
    tcp.set_nodelay(true)?;
    tcp.set_read_timeout(Some(Duration::from_secs(30)))?;
    tcp.set_write_timeout(Some(Duration::from_secs(30)))?;
    let (socket, _) = tungstenite::client_tls(req, tcp).map_err(|e| match e {
        tungstenite::HandshakeError::Failure(tungstenite::Error::Http(res)) => anyhow!(
            "Kernel handshake returned HTTP {}. Refresh with 'fastcolab sessions'.",
            res.status()
        ),
        _ => {
            anyhow!("WebSocket connection failed. Check your network or run 'fastcolab sessions'.")
        }
    })?;
    Ok(socket)
}

fn parse_frame(bytes: &[u8]) -> Result<Value> {
    // Jupyter binary framing: count followed by big-endian segment offsets.
    let word = |i: usize| -> Result<usize> {
        Ok(u32::from_be_bytes(
            bytes
                .get(i..i + 4)
                .context("Short Jupyter frame")?
                .try_into()?,
        ) as usize)
    };
    let count = word(0)?;
    ensure!(
        count > 0 && count < bytes.len() / 4,
        "Invalid Jupyter segment count"
    );
    let start = word(4)?;
    let end = if count > 1 { word(8)? } else { bytes.len() };
    ensure!(start >= 4 * (count + 1), "Invalid Jupyter offset");
    Ok(serde_json::from_slice(
        bytes.get(start..end).context("Invalid Jupyter data")?,
    )?)
}

fn wait(socket: &mut Socket, deadline: Option<Instant>) -> Result<Value> {
    loop {
        let remaining = match deadline {
            Some(end) => Some(
                end.checked_duration_since(Instant::now())
                    .filter(|v| !v.is_zero())
                    .context("Kernel idle timeout")?,
            ),
            None => None,
        };
        match socket.get_ref() {
            MaybeTlsStream::Plain(tcp) => tcp.set_read_timeout(remaining)?,
            MaybeTlsStream::Rustls(tls) => tls.sock.set_read_timeout(remaining)?,
            _ => bail!("Unsupported TLS stream"),
        }
        match socket.read() {
            Ok(Message::Text(text)) => return Ok(serde_json::from_str(&text)?),
            Ok(Message::Binary(bytes)) => return parse_frame(&bytes),
            Ok(Message::Close(_)) => bail!("Kernel disconnected before replying"),
            Ok(_) => continue,
            Err(tungstenite::Error::Io(e))
                if matches!(
                    e.kind(),
                    io::ErrorKind::WouldBlock | io::ErrorKind::TimedOut
                ) =>
            {
                bail!("Kernel idle timeout. Increase --timeout for longer silences.")
            }
            Err(_) => bail!("Kernel connection lost. No command was retried."),
        }
    }
}

fn render(out: &Value, opts: &Options) -> Result<i32> {
    match out["output_type"].as_str() {
        Some("stream") => {
            let text = out["text"].as_str().unwrap_or("");
            if out["name"] == "stderr" {
                eprint!("{text}");
                io::stderr().flush()?;
            } else {
                print!("{text}");
                io::stdout().flush()?;
            }
        }
        Some("display_data" | "execute_result") => {
            let data = &out["data"];
            if let Some(text) = data["text/plain"]
                .as_str()
                .or_else(|| data["text/html"].as_str())
            {
                println!("{text}");
            }
            for ext in ["png", "jpeg"] {
                if let Some(text) = data[format!("image/{ext}")].as_str() {
                    let path = opts.output_image.clone().unwrap_or_else(|| {
                        std::env::temp_dir().join(format!("fastcolab-{}.{ext}", Uuid::new_v4()))
                    });
                    std::fs::write(&path, decode(text)?)?;
                    println!("\n[Image saved to: {}]", path.display());
                    break;
                }
            }
        }
        Some("error") => {
            let name = out["ename"].as_str().unwrap_or("Error");
            let value = out["evalue"].as_str().unwrap_or("").trim();
            if name == "SystemExit" {
                if value.is_empty() || value == "None" {
                    return Ok(0);
                }
                if let Ok(code) = value.parse() {
                    return Ok(code);
                }
                eprintln!("{value}");
            } else if let Some(tb) = out["traceback"].as_array().filter(|t| !t.is_empty()) {
                for s in tb.iter().filter_map(Value::as_str) {
                    eprintln!("{s}");
                }
            } else {
                eprintln!("{name}: {value}");
            }
            return Ok(1);
        }
        _ => {}
    }
    Ok(0)
}

fn execute(
    socket: &mut Socket,
    sid: &str,
    code: &str,
    timeout: Option<Duration>,
    opts: &Options,
) -> Result<(i32, Vec<Value>)> {
    let id = Uuid::new_v4().to_string();
    let request = json!({"header":{"msg_id":id,"msg_type":"execute_request","session":sid,"version":"5.3","username":"","date":Utc::now().to_rfc3339()},
        "metadata":{},"channel":"shell","parent_header":{},"buffers":[],
        "content":{"code":code,"silent":false,"store_history":true,"user_expressions":{},"allow_stdin":false,"stop_on_error":true}});
    socket
        .send(Message::Text(request.to_string().into()))
        .map_err(|_| anyhow!("Kernel send failed. Execution was not retried."))?;
    let mut outputs = Vec::new();
    let mut reply = None;
    let mut idle = false;
    let mut rc = 0;
    let next_deadline = || timeout.and_then(|t| Instant::now().checked_add(t));
    let mut deadline = next_deadline();
    while !idle || reply.is_none() {
        let mut msg = wait(socket, deadline)?;
        let kind = msg["header"]["msg_type"]
            .as_str()
            .or(msg["msg_type"].as_str())
            .unwrap_or("")
            .to_owned();
        let mut content = msg["content"].take();
        if kind == "status"
            && matches!(
                content["execution_state"].as_str(),
                Some("dead" | "restarting")
            )
        {
            bail!("Kernel stopped during execution");
        }
        if msg["parent_header"]["msg_id"] != id {
            continue;
        }
        deadline = next_deadline();
        match kind.as_str() {
            "status" if content["execution_state"] == "idle" => idle = true,
            "execute_reply" => reply = Some(content),
            "clear_output" => outputs.clear(),
            "display_data" | "execute_result" | "stream" | "error" | "update_display_data" => {
                ensure!(content.is_object(), "Invalid kernel output");
                content["output_type"] = json!(if kind == "update_display_data" {
                    "display_data"
                } else {
                    &kind
                });
                let status = render(&content, opts)?;
                if status != 0 {
                    rc = status;
                }
                outputs.push(content);
            }
            _ => {}
        }
    }
    let mut reply = reply.unwrap();
    if reply["status"] == "error" && !outputs.iter().any(|v| v["output_type"] == "error") {
        reply["output_type"] = json!("error");
        rc = render(&reply, opts)?;
        outputs.push(reply);
    } else if reply["status"] != "ok" && reply["status"] != "error" {
        bail!("Kernel execution aborted");
    }
    Ok((rc, outputs))
}

fn env_prelude(vars: &[String]) -> Result<String> {
    let mut prelude = String::new();
    if !vars.is_empty() {
        prelude.push_str("import os\n");
    }
    for pair in vars {
        let (key, value) = pair.split_once('=').context("Expected --env KEY=VALUE")?;
        ensure!(
            !key.is_empty()
                && key.bytes().enumerate().all(|(i, b)| b == b'_'
                    || b.is_ascii_alphabetic()
                    || (i > 0 && b.is_ascii_digit())),
            "Invalid --env key"
        );
        prelude.push_str(&format!("os.environ[{}] = {}\n", json!(key), json!(value)));
    }
    Ok(prelude)
}

pub fn run(session: &Session, opts: &Options, cache: &mut Option<Link>) -> Result<i32> {
    let prelude = env_prelude(&opts.env)?;
    let timeout = if opts.timeout == 0.0 {
        None
    } else {
        Some(Duration::try_from_secs_f64(opts.timeout).context("Invalid timeout")?)
    };
    let code = if let Some(path) = &opts.file {
        std::fs::read_to_string(path).context("Cannot read UTF-8 script")?
    } else if let Some(code) = &opts.code {
        code.clone()
    } else {
        ensure!(
            !io::stdin().is_terminal(),
            "Pipe Python code or provide -f PATH or --code TEXT."
        );
        let mut s = String::new();
        io::stdin().read_to_string(&mut s)?;
        s
    };
    if code.trim().is_empty() {
        return Ok(0);
    }
    let source_code = code.trim_start_matches('\u{feff}');
    let code = prelude + source_code;
    let state = session.state;
    let name = session.name;
    let kid = match state["kernel_id"].as_str() {
        Some(id) => id.to_owned(),
        None => session.start_kernel()?,
    };
    let sid = state["session_id"]
        .as_str()
        .map(str::to_owned)
        .unwrap_or_else(|| Uuid::new_v4().to_string());
    if state["kernel_id"] != kid || state["session_id"] != sid {
        session.store.update(name, state, |s| {
            ensure!(
                s["kernel_id"] == state["kernel_id"] && s["session_id"] == state["session_id"],
                "Another command started a kernel"
            );
            s["kernel_id"] = json!(kid);
            s["session_id"] = json!(sid);
            Ok(())
        })?;
    }
    let key = (
        session.base.to_string(),
        kid.clone(),
        sid.clone(),
        session.token.to_owned(),
    );
    let mut link = match cache
        .take()
        .filter(|c| c.key == key && c.used.elapsed() < Duration::from_secs(45))
    {
        Some(link) => link,
        None => Link {
            key,
            socket: connect(session, &kid, &sid)?,
            used: Instant::now(),
        },
    };
    let (setup_rc, _) = execute(
        &mut link.socket,
        &sid,
        SETUP,
        Some(Duration::from_secs(60)),
        opts,
    )?;
    ensure!(setup_rc == 0, "Kernel initialization failed");
    let source = opts
        .file
        .as_ref()
        .map(|p| p.to_string_lossy().into_owned())
        .unwrap_or_else(|| "stdin".to_owned());
    let running = json!(format!("exec({source})"));
    let last = json!([
        source,
        null,
        Local::now().format("%Y-%m-%d %H:%M:%S").to_string()
    ]);
    // A brief execution needs one atomic commit. If the kernel takes longer,
    // publish BUSY as well. The scoped timer cannot outlive this command.
    let (result, marked) = std::thread::scope(|scope| {
        let (done, rx) = std::sync::mpsc::channel::<()>();
        let marker = scope.spawn(|| -> Result<bool> {
            let rx = rx;
            if !matches!(
                rx.recv_timeout(Duration::from_millis(100)),
                Err(std::sync::mpsc::RecvTimeoutError::Timeout)
            ) {
                return Ok(false);
            }
            session.store.update(name, state, |s| {
                ensure!(
                    s["kernel_id"] == kid && s["session_id"] == sid,
                    "Kernel changed during execution"
                );
                s["running"] = running.clone();
                s["last_execution"] = last.clone();
                Ok(())
            })?;
            Ok(true)
        });
        let result = execute(&mut link.socket, &sid, &code, timeout, opts);
        drop(done);
        (result, marker.join().expect("status writer panicked"))
    });
    let marked = marked.context("Failed to update running status. The code may have executed.")?;
    let cleanup = session.store.update(name, state, |s| {
        if s["kernel_id"] == kid && s["session_id"] == sid {
            if marked && s["last_execution"] == last && s["running"] == running {
                s["running"] = Value::Null;
            } else if !marked
                && s["last_execution"] == state["last_execution"]
                && s["running"] == state["running"]
            {
                s["last_execution"] = last.clone();
                s["running"] = Value::Null;
            }
        }
        Ok(())
    });
    let (rc, outputs) = result?;
    cleanup.context("Code ran, but could not clear the running flag")?;
    session
        .store
        .event(
            name,
            "execution",
            json!({"code":source_code,"outputs":outputs,"cell_index":null,"cell_id":null}),
        )
        .context("Code ran, but could not write the history")?;
    link.used = Instant::now();
    *cache = Some(link);
    Ok(rc)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn binary_messages() {
        let mut buf = vec![0, 0, 0, 2, 0, 0, 0, 12, 0, 0, 0, 19];
        buf.extend_from_slice(br#"{"a":4}buffer"#);
        assert_eq!(parse_frame(&buf).unwrap()["a"], 4);
        assert!(parse_frame(&buf[..11]).is_err());
    }
    #[test]
    fn env_values_are_quoted() {
        assert!(env_prelude(&["BAD-KEY=0".into()]).is_err());
        assert_eq!(
            env_prelude(&["X=a\"=\n".into()]).unwrap(),
            "import os\nos.environ[\"X\"] = \"a\\\"=\\n\"\n"
        );
    }
}
