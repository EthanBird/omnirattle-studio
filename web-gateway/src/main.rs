use app::{build_axum_router, global_context};
use tokio::net::TcpListener;

#[tokio::main]
async fn main() {
    let bind_addr = std::env::var("OMNIRATTLE_BIND").unwrap_or_else(|_| "0.0.0.0:8787".into());
    let cors_origin = std::env::var("OMNIRATTLE_CORS_ORIGIN")
        .unwrap_or_else(|_| "* (Dynamic Origin Reflection)".into());
    let ctx = global_context();
    let router = build_axum_router(ctx);

    println!("================================================================");
    println!("  OmniRattle Agent Server v3.0 (Headless REST + SSE API)");
    println!("  API Endpoint        : http://{bind_addr}/api/health");
    println!("  CORS Allowed Origin : {cors_origin}");
    println!("  Standalone Frontend : Run `pnpm dev` in ./frontend (port 5173)");
    println!("================================================================");

    let listener = TcpListener::bind(&bind_addr)
        .await
        .expect("Failed binding OmniRattle Agent API port");
    laravel::axum::serve(listener, router)
        .await
        .expect("OmniRattle Agent API server exited unexpectedly");
}
