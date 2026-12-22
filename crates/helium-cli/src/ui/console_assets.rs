use rust_embed::Embed;

#[derive(Embed)]
#[folder = "../../console/.output/public"]
struct ConsoleAssets;

const FALLBACK_HTML: &str = r#"<!DOCTYPE html>
<html lang="pt-BR">
<head><meta charset="UTF-8" /><title>Console de Revisão Helium</title></head>
<body style="font-family:system-ui,sans-serif;background:#0f172a;color:#e2e8f0;padding:40px">
  <h1>Console de Revisão Helium</h1>
  <p>Bundle estático da interface ainda não gerado. Execute <code>cd console &amp;&amp; npm install &amp;&amp; npm run generate</code> e recompile o <code>helium-cli</code>.</p>
</body>
</html>"#;

pub struct StaticAssetResponse {
    pub status: u16,
    pub content_type: &'static str,
    pub cache_control: &'static str,
    pub body: Vec<u8>,
}

/// Resolve an embedded Nuxt static SPA/PWA asset (with SPA fallback to `index.html`).
pub fn resolve_console_asset(path: &str) -> Option<StaticAssetResponse> {
    if path.starts_with("/api/") || path == "/api" {
        return None;
    }

    let trimmed = path.trim_start_matches('/');
    let key = if trimmed.is_empty() {
        "index.html"
    } else {
        trimmed
    };

    if let Some(file) = ConsoleAssets::get(key) {
        return Some(StaticAssetResponse {
            status: 200,
            content_type: content_type_for(key),
            cache_control: cache_control_for(key),
            body: file.data.into_owned(),
        });
    }

    // Do not SPA-fallback missing static files with an explicit extension (e.g. missing .js/.css)
    let looks_like_file = key
        .rsplit('/')
        .next()
        .is_some_and(|seg| seg.contains('.') && !seg.ends_with(".html"));
    if looks_like_file {
        return None;
    }

    let index_bytes = ConsoleAssets::get("index.html")
        .or_else(|| ConsoleAssets::get("200.html"))
        .map(|f| f.data.into_owned())
        .unwrap_or_else(|| FALLBACK_HTML.as_bytes().to_vec());

    Some(StaticAssetResponse {
        status: 200,
        content_type: "text/html; charset=utf-8",
        cache_control: "no-store",
        body: index_bytes,
    })
}

fn content_type_for(path: &str) -> &'static str {
    let ext = path.rsplit('.').next().unwrap_or("").to_ascii_lowercase();
    match ext.as_str() {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "application/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" => "application/json; charset=utf-8",
        "webmanifest" => "application/manifest+json; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "woff" => "font/woff",
        "txt" | "md" => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn cache_control_for(path: &str) -> &'static str {
    if path.starts_with("_nuxt/") {
        "public, max-age=31536000, immutable"
    } else {
        "no-store"
    }
}
