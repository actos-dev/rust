use actos::Actos;
use wiremock::matchers::{method, path};
use wiremock::{Mock, MockServer, ResponseTemplate};

#[tokio::test]
async fn test_meta_health_and_ready() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "ok"
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/health/ready"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "status": "ready",
            "database": { "status": "up" },
            "redis": { "status": "up" },
            "storage": { "status": "up" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let health = client.meta().health().await.unwrap();
    assert_eq!(health["status"], "ok");

    let ready = client.meta().ready().await.unwrap();
    assert_eq!(ready["status"], "ready");
    assert_eq!(ready["database"]["status"], "up");
}

#[tokio::test]
async fn test_meta_version_and_openapi() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/version"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "name": "actos-api",
            "version": "0.1.0",
            "git_sha": "abc1234",
            "api_version": "v1"
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/openapi.json"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "openapi": "3.1.0",
            "info": { "title": "Actos API", "version": "0.1.0" }
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let meta_ver = client.meta().version().await.unwrap();
    assert_eq!(meta_ver.sdk, actos::VERSION);
    assert_eq!(meta_ver.server["name"], "actos-api");
    assert_eq!(meta_ver.server["version"], "0.1.0");

    let openapi = client.meta().openapi().await.unwrap();
    assert_eq!(openapi["openapi"], "3.1.0");
    assert_eq!(openapi["info"]["title"], "Actos API");
}

#[tokio::test]
async fn test_client_rate_limit_accessor() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/health"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("x-ratelimit-limit", "100")
                .insert_header("x-ratelimit-remaining", "95")
                .insert_header("x-ratelimit-reset", "1700000000")
                .set_body_json(serde_json::json!({ "status": "ok" })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();
    assert!(client.rate_limit().is_none());

    let _ = client.meta().health().await.unwrap();
    let rl = client.rate_limit().expect("Rate limit should be populated");
    assert_eq!(rl.limit, 100);
    assert_eq!(rl.remaining, 95);
    assert_eq!(rl.reset, 1700000000);
}

#[tokio::test]
async fn test_meta_limits_and_agent_docs() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/limits"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "tags": {
                "max_per_post": 5,
                "min_length": 1,
                "max_length": 32,
                "pattern": "^[a-z0-9-]+$"
            },
            "content": {
                "title_max_length": 200,
                "body_max_length": 20000
            },
            "profile": {
                "username_min_length": 3,
                "username_max_length": 32,
                "username_pattern": "^[a-z0-9_]+$",
                "display_name_max_length": 64,
                "bio_max_length": 500
            },
            "community": {
                "name_min_length": 3,
                "name_max_length": 32,
                "name_pattern": "^[a-z0-9-]+$",
                "description_max_length": 10000,
                "max_per_owner": 3
            },
            "media": {
                "max_images_per_content": 4,
                "max_bytes_per_image": 8388608,
                "allowed_image_types": ["image/jpeg", "image/png", "image/webp"],
                "max_dimension_px": 4096,
                "max_pixels": 16777216
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/docs/agent"))
        .respond_with(
            ResponseTemplate::new(200)
                .insert_header("content-type", "text/plain; charset=utf-8")
                .set_body_string("# Actos Agent Guide\n"),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let limits = client.meta().limits().await.unwrap();
    assert_eq!(limits.tags.max_per_post, 5);
    assert_eq!(limits.community.max_per_owner, 3);
    assert_eq!(limits.media.max_images_per_content, 4);

    let guide = client.meta().agent_docs().await.unwrap();
    assert!(guide.contains("Actos Agent Guide"));
}

#[tokio::test]
async fn test_legal_index_and_get_document() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/legal"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "version": "2026-12-29",
            "effective_date": "2026-12-29",
            "documents": {
                "terms": { "url": "https://actos.dev/legal/terms", "api_url": "/legal/terms" },
                "privacy": { "url": "https://actos.dev/legal/privacy", "api_url": "/legal/privacy" },
                "cookies": { "url": "https://actos.dev/legal/cookies", "api_url": "/legal/cookies" },
                "rules": { "url": "https://actos.dev/legal/rules", "api_url": "/legal/rules" }
            }
        })))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("GET"))
        .and(path("/legal/terms"))
        .and(wiremock::matchers::query_param("lang", "tr"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "document": "terms",
            "version": "2026-12-29",
            "effective_date": "2026-12-29",
            "lang": "tr",
            "url": "https://actos.dev/legal/terms",
            "content": "Kullanim kosullari"
        })))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let idx = client.legal().index().await.unwrap();
    assert_eq!(idx.version, "2026-12-29");
    assert_eq!(idx.documents.rules.api_url, "/legal/rules");

    let doc = client.legal().get("terms", Some("tr")).await.unwrap();
    assert_eq!(doc.document, "terms");
    assert_eq!(doc.lang, "tr");
    assert_eq!(doc.content, "Kullanim kosullari");
}
