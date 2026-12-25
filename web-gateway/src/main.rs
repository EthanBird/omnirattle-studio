use app::{build_axum_router, embedded, global_context};
use std::net::UdpSocket;
use std::time::Duration;
use tokio::net::TcpListener;

fn detect_primary_lan_ip() -> Option<String> {
    // Probe private RFC1918 LAN targets first so virtual TUN adapters (e.g. 198.18.0.1) are skipped
    for target in ["192.168.1.1:80", "10.0.0.1:80", "172.16.0.1:80", "8.8.8.8:80"] {
        if let Ok(sock) = UdpSocket::bind("0.0.0.0:0") {
            if sock.connect(target).is_ok() {
                if let Ok(addr) = sock.local_addr() {
                    let s = addr.ip().to_string();
                    if !addr.ip().is_loopback()
                        && !s.starts_with("198.18.")
                        && !s.starts_with("169.254.")
                    {
                        return Some(s);
                    }
                }
            }
        }
    }
    None
}

fn open_system_browser(url: &str) {
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        let _ = std::process::Command::new("cmd")
            .args(["/C", "start", "", url])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn();
    }
    #[cfg(target_os = "macos")]
    {
        let _ = std::process::Command::new("open").arg(url).spawn();
    }
    #[cfg(all(unix, not(target_os = "macos")))]
    {
        let has_gui = std::env::var_os("DISPLAY").is_some()
            || std::env::var_os("WAYLAND_DISPLAY").is_some();
        if has_gui {
            let _ = std::process::Command::new("xdg-open").arg(url).spawn();
        }
    }
}

fn print_help() {
    println!("OmniRattle Studio v{}", env!("CARGO_PKG_VERSION"));
    println!("All-in-One Verifiable 3D & Multi-Domain AI Agent Studio (Single Executable)\n");
    println!("USAGE:");
    println!("  omnirattle-studio [OPTIONS]\n");
    println!("OPTIONS:");
    println!("  -p, --port <PORT>      Listen port on 0.0.0.0 (default: 8787)");
    println!("  -b, --bind <HOST:PORT> Custom bind address (default: 0.0.0.0:8787 or $OMNIRATTLE_BIND)");
    println!("      --no-open          Do not automatically launch the web browser on startup");
    println!("      --headless         Alias for --no-open");
    println!("  -h, --help             Print help");
    println!("  -V, --version          Print version");
}

#[tokio::main]
async fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let mut bind_addr =
        std::env::var("OMNIRATTLE_BIND").unwrap_or_else(|_| "0.0.0.0:8787".into());
    let mut no_open = std::env::var("OMNIRATTLE_NO_BROWSER")
        .map(|v| v == "1" || v.eq_ignore_ascii_case("true"))
        .unwrap_or(false)
        || std::env::var_os("CI").is_some();

    let mut i = 0;
    while i < args.len() {
        match args[i].as_str() {
            "-h" | "--help" => {
                print_help();
                return;
            }
            "-V" | "--version" => {
                println!("omnirattle-studio {}", env!("CARGO_PKG_VERSION"));
                return;
            }
            "--no-open" | "--headless" => {
                no_open = true;
            }
            "-p" | "--port" => {
                if let Some(port) = args.get(i + 1) {
                    bind_addr = format!("0.0.0.0:{}", port.trim());
                    i += 1;
                }
            }
            "-b" | "--bind" => {
                if let Some(addr) = args.get(i + 1) {
                    bind_addr = addr.trim().to_string();
                    i += 1;
                }
            }
            _ => {}
        }
        i += 1;
    }

    let ctx = global_context();
    let router = build_axum_router(ctx);

    let listener = TcpListener::bind(&bind_addr)
        .await
        .unwrap_or_else(|e| panic!("Failed binding OmniRattle Studio on {bind_addr}: {e}"));
    let local_sock = listener.local_addr().expect("listener local_addr");
    let port = local_sock.port();

    let local_host = if local_sock.ip().is_unspecified() || local_sock.ip().is_loopback() {
        "localhost".to_string()
    } else {
        local_sock.ip().to_string()
    };
    let local_url = format!("http://{local_host}:{port}");
    let lan_url = detect_primary_lan_ip().map(|ip| format!("http://{ip}:{port}"));

    println!("================================================================");
    println!(
        "  OmniRattle Studio v{} (Single-Binary All-in-One Edition)",
        env!("CARGO_PKG_VERSION")
    );
    println!("  Local Studio URL    : {local_url}");
    if let Some(ref lan) = lan_url {
        println!("  LAN Network URL     : {lan}");
    }
    println!(
        "  Embedded Web UI     : {}",
        if embedded::has_embedded_frontend() {
            "Active (React + Three.js PBR bundled)"
        } else {
            "Headless API Only"
        }
    );
    println!("  Health Endpoint     : {local_url}/api/health");
    println!("================================================================");

    if !no_open && embedded::has_embedded_frontend() {
        let open_target = local_url.clone();
        tokio::spawn(async move {
            tokio::time::sleep(Duration::from_millis(180)).await;
            println!("  -> Opening browser at {open_target} ...");
            open_system_browser(&open_target);
        });
    }

    laravel::axum::serve(listener, router)
        .await
        .expect("OmniRattle Studio server exited unexpectedly");
}
