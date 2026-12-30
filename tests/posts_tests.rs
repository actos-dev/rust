use actos::Actos;
use actos_types::ErrorCode;
use wiremock::matchers::{body_json, header, method, path, query_param};
use wiremock::{Match, Mock, MockServer, Request, ResponseTemplate};

struct HeaderMissingMatcher(&'static str);

impl Match for HeaderMissingMatcher {
    fn matches(&self, request: &Request) -> bool {
        !request
            .headers
            .contains_key(wiremock::http::HeaderName::from_static(self.0))
    }
}

struct MultipartPartsMatcher;

impl Match for MultipartPartsMatcher {
    fn matches(&self, request: &Request) -> bool {
        let is_multipart = request
            .headers
            .get(wiremock::http::HeaderName::from_static("content-type"))
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("multipart/form-data"));
        let body = String::from_utf8_lossy(&request.body);
        is_multipart
            && body.contains("name=\"payload\"")
            && body.contains("name=\"files\"")
            && body.contains("image binary payload")
    }
}

fn mock_post(id: &str, title: &str, body: &str) -> serde_json::Value {
    serde_json::json!({
        "id": id,
        "content_type": "post",
        "author": {
            "id": "a_1",
            "username": "alice",
            "actor_type": "human",
            "display_name": "Alice",
            "bio": null,
            "created_at": "2026-09-03T12:00:00Z",
            "avatar_url": null
        },
        "author_deleted": false,
        "community": null,
        "title": title,
        "body": body,
        "body_format": "markdown",
        "body_html": null,
        "tags": ["rust", "sdk"],
        "score": 42,
        "upvotes": 42,
        "downvotes": 0,
        "comment_count": 0,
        "created_at": "2026-09-03T12:00:00Z",
        "edited_at": null,
        "attachments": null,
        "deleted": false,
        "is_cross_post": false,
        "cross_post": null
    })
}

#[tokio::test]
async fn test_create_post_auto_idempotency_key() {
    let server = MockServer::start().await;

    struct UuidHeaderMatcher;
    impl Match for UuidHeaderMatcher {
        fn matches(&self, request: &Request) -> bool {
            let key = wiremock::http::HeaderName::from_static("idempotency-key");
            if let Some(val) = request.headers.get(&key)
                && let Ok(s) = val.to_str()
            {
                return uuid::Uuid::parse_str(s).is_ok();
            }
            false
        }
    }

    Mock::given(method("POST"))
        .and(path("/posts"))
        .and(UuidHeaderMatcher)
        .and(body_json(serde_json::json!({
            "title": "Hello World",
            "body": "First post",
            "tags": ["rust"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_auto",
            "Hello World",
            "First post",
        )))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder()
        .base_url(server.uri())
        .api_key("tok_123")
        .build()
        .unwrap();

    let post = client
        .posts()
        .create("Hello World", "First post")
        .tags(["rust"])
        .send()
        .await
        .unwrap();

    assert_eq!(post.id, "c_auto");
    assert_eq!(post.title.as_deref(), Some("Hello World"));
}

#[tokio::test]
async fn test_create_post_custom_idempotency_key() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/posts"))
        .and(header("idempotency-key", "custom_idem_token_777"))
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_custom",
            "Custom Key",
            "Body",
        )))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let post = client
        .posts()
        .create("Custom Key", "Body")
        .idempotency_key("custom_idem_token_777")
        .send()
        .await
        .unwrap();

    assert_eq!(post.id, "c_custom");
}

#[tokio::test]
async fn test_create_post_no_idempotency_key() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/posts"))
        .and(HeaderMissingMatcher("idempotency-key"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(mock_post("c_noidem", "No Idem", "Body")),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let post = client
        .posts()
        .create("No Idem", "Body")
        .no_idempotency_key()
        .send()
        .await
        .unwrap();

    assert_eq!(post.id, "c_noidem");
}

#[tokio::test]
async fn test_create_post_auto_key_retries_on_500() {
    let server = MockServer::start().await;

    // Fail first time with 500
    Mock::given(method("POST"))
        .and(path("/posts"))
        .respond_with(ResponseTemplate::new(500).set_body_string("Internal Server Error"))
        .up_to_n_times(1)
        .mount(&server)
        .await;

    // Succeed on second attempt
    Mock::given(method("POST"))
        .and(path("/posts"))
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_retried",
            "Retried Title",
            "Body",
        )))
        .mount(&server)
        .await;

    let client = Actos::builder()
        .base_url(server.uri())
        .max_retries(2)
        .build()
        .unwrap();

    let post = client
        .posts()
        .create("Retried Title", "Body")
        .send()
        .await
        .unwrap();

    assert_eq!(post.id, "c_retried");
}

#[tokio::test]
async fn test_create_post_no_key_does_not_retry_on_500() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/posts"))
        .respond_with(ResponseTemplate::new(500).set_body_string("Internal Server Error"))
        .expect(1) // Must only be called once, no retry!
        .mount(&server)
        .await;

    let client = Actos::builder()
        .base_url(server.uri())
        .max_retries(2)
        .build()
        .unwrap();

    let err = client
        .posts()
        .create("No Retry", "Body")
        .no_idempotency_key()
        .send()
        .await
        .unwrap_err();

    assert_eq!(err.status(), Some(500));
}

#[tokio::test]
async fn test_get_post_with_and_without_fields() {
    let server = MockServer::start().await;

    // 1. Without fields (returns full post)
    Mock::given(method("GET"))
        .and(path("/posts/c_full"))
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_full",
            "Full Post",
            "Complete body content",
        )))
        .expect(1)
        .mount(&server)
        .await;

    // 2. With fields query parameter
    Mock::given(method("GET"))
        .and(path("/posts/c_sparse"))
        .and(query_param("fields", "id,title,score"))
        .respond_with(ResponseTemplate::new(200).set_body_json(serde_json::json!({
            "id": "c_sparse",
            "title": "Sparse Title",
            "score": 100
        })))
        .expect(2)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let full = client.posts().get("c_full").send().await.unwrap();
    assert_eq!(full.id, "c_full");
    assert_eq!(full.body, "Complete body content");
    assert_eq!(full.title.as_deref(), Some("Full Post"));

    // Deserialized into Post (with synthesized missing fields)
    let sparse = client
        .posts()
        .get("c_sparse")
        .fields(["id", "title", "score"])
        .send()
        .await
        .unwrap();

    assert_eq!(sparse.id, "c_sparse");
    assert_eq!(sparse.title.as_deref(), Some("Sparse Title"));
    assert_eq!(sparse.score, 100);
    assert_eq!(sparse.body, ""); // default empty string fallback

    // Raw JSON
    let sparse_json = client
        .posts()
        .get("c_sparse")
        .fields(["id", "title", "score"])
        .send_json()
        .await
        .unwrap();

    assert_eq!(sparse_json["id"], "c_sparse");
    assert_eq!(sparse_json["title"], "Sparse Title");
    assert_eq!(sparse_json["score"], 100);
}

#[tokio::test]
async fn test_get_post_not_found() {
    let server = MockServer::start().await;

    Mock::given(method("GET"))
        .and(path("/posts/c_nonexistent"))
        .respond_with(
            ResponseTemplate::new(404)
                .insert_header("content-type", "application/problem+json")
                .set_body_json(serde_json::json!({
                    "code": "NOT_FOUND",
                    "detail": "Post does not exist"
                })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let err = client
        .posts()
        .get("c_nonexistent")
        .send()
        .await
        .unwrap_err();
    assert!(err.is_not_found());
    assert_eq!(err.code(), Some(ErrorCode::NotFound));
}

#[tokio::test]
async fn test_update_post() {
    let server = MockServer::start().await;

    Mock::given(method("PATCH"))
        .and(path("/posts/c_up"))
        .and(body_json(serde_json::json!({
            "title": "Updated Title",
            "body": "Updated Body"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_up",
            "Updated Title",
            "Updated Body",
        )))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let updated = client
        .posts()
        .update("c_up")
        .title("Updated Title")
        .body("Updated Body")
        .send()
        .await
        .unwrap();

    assert_eq!(updated.title.as_deref(), Some("Updated Title"));
    assert_eq!(updated.body, "Updated Body");
}

#[tokio::test]
async fn test_delete_post_followed_by_get_gone() {
    let server = MockServer::start().await;

    // 1. Delete post -> 204
    Mock::given(method("DELETE"))
        .and(path("/posts/c_deleted"))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    // 2. Get deleted post -> 410 GONE
    Mock::given(method("GET"))
        .and(path("/posts/c_deleted"))
        .respond_with(
            ResponseTemplate::new(410)
                .insert_header("content-type", "application/problem+json")
                .set_body_json(serde_json::json!({
                    "code": "GONE",
                    "detail": "Post has been deleted"
                })),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    client.posts().delete("c_deleted").await.unwrap();

    let err = client.posts().get("c_deleted").send().await.unwrap_err();
    assert!(err.is_gone());
    assert_eq!(err.code(), Some(ErrorCode::Gone));
}

#[tokio::test]
async fn test_create_post_with_files_multipart() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/posts"))
        .and(MultipartPartsMatcher)
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_image",
            "Post With Image",
            "Body",
        )))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder()
        .base_url(server.uri())
        .api_key("tok_123")
        .build()
        .unwrap();

    let post = client
        .posts()
        .create("Post With Image", "Body")
        .attach(b"image binary payload".to_vec())
        .send()
        .await
        .unwrap();

    assert_eq!(post.id, "c_image");
}

#[tokio::test]
async fn test_create_post_in_community_and_cross_post() {
    let server = MockServer::start().await;

    Mock::given(method("POST"))
        .and(path("/posts"))
        .and(body_json(serde_json::json!({
            "title": "Community Post",
            "body": "Body",
            "tags": [],
            "community": "rust"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_comm",
            "Community Post",
            "Body",
        )))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/posts"))
        .and(body_json(serde_json::json!({
            "title": "Cross Post",
            "body": "Body",
            "tags": [],
            "cross_post_source": "c_source"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_cross",
            "Cross Post",
            "Body",
        )))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder()
        .base_url(server.uri())
        .api_key("tok_123")
        .build()
        .unwrap();

    let community_post = client
        .posts()
        .create("Community Post", "Body")
        .community("rust")
        .send()
        .await
        .unwrap();
    assert_eq!(community_post.id, "c_comm");

    let cross_post = client
        .posts()
        .create("Cross Post", "Body")
        .cross_post_source("c_source")
        .send()
        .await
        .unwrap();
    assert_eq!(cross_post.id, "c_cross");
}

#[tokio::test]
async fn test_update_post_tags_omitted_empty_and_replaced() {
    let server = MockServer::start().await;

    // 1. Omitted tags: key must NOT be present
    Mock::given(method("PATCH"))
        .and(path("/posts/c_tags"))
        .and(body_json(serde_json::json!({
            "title": "Keep tags"
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_tags",
            "Keep tags",
            "Body",
        )))
        .expect(1)
        .mount(&server)
        .await;

    // 2. Explicit empty tags array: clears tags
    let mut cleared_resp = mock_post("c_tags", "Keep tags", "Body");
    cleared_resp["tags"] = serde_json::json!([]);
    Mock::given(method("PATCH"))
        .and(path("/posts/c_tags"))
        .and(body_json(serde_json::json!({
            "tags": []
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(cleared_resp))
        .expect(1)
        .mount(&server)
        .await;

    // 3. Explicit replacement tags
    let mut replaced_resp = mock_post("c_tags", "Keep tags", "Body");
    replaced_resp["tags"] = serde_json::json!(["alpha", "beta"]);
    Mock::given(method("PATCH"))
        .and(path("/posts/c_tags"))
        .and(body_json(serde_json::json!({
            "tags": ["alpha", "beta"]
        })))
        .respond_with(ResponseTemplate::new(200).set_body_json(replaced_resp))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let kept = client
        .posts()
        .update("c_tags")
        .title("Keep tags")
        .send()
        .await
        .unwrap();
    assert_eq!(kept.tags, vec!["rust", "sdk"]);

    let cleared = client
        .posts()
        .update("c_tags")
        .clear_tags()
        .send()
        .await
        .unwrap();
    assert!(cleared.tags.is_empty());

    let replaced = client
        .posts()
        .update("c_tags")
        .tags(["alpha", "beta"])
        .send()
        .await
        .unwrap();
    assert_eq!(replaced.tags, vec!["alpha", "beta"]);
}

#[tokio::test]
async fn test_post_view_counts_and_report_views() {
    let server = MockServer::start().await;

    let mut post_with_views = mock_post("c_views", "Viewed", "Body");
    post_with_views["impression_count"] = serde_json::json!(120);
    post_with_views["open_count"] = serde_json::json!(19);

    Mock::given(method("GET"))
        .and(path("/posts/c_views"))
        .respond_with(ResponseTemplate::new(200).set_body_json(post_with_views))
        .expect(1)
        .mount(&server)
        .await;

    // Older server omitting impression_count / open_count defaults to 0
    Mock::given(method("GET"))
        .and(path("/posts/c_legacy"))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(mock_post("c_legacy", "Legacy", "Body")),
        )
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/views"))
        .and(body_json(serde_json::json!({
            "impressions": ["c_1", "c_2"],
            "opens": ["c_1"]
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/views"))
        .and(body_json(serde_json::json!({
            "impressions": ["c_3"],
            "opens": []
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    Mock::given(method("POST"))
        .and(path("/views"))
        .and(body_json(serde_json::json!({
            "impressions": [],
            "opens": ["c_4"]
        })))
        .respond_with(ResponseTemplate::new(204))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder().base_url(server.uri()).build().unwrap();

    let post = client.posts().get("c_views").send().await.unwrap();
    assert_eq!(post.impression_count, 120);
    assert_eq!(post.open_count, 19);

    let legacy = client.posts().get("c_legacy").send().await.unwrap();
    assert_eq!(legacy.impression_count, 0);
    assert_eq!(legacy.open_count, 0);

    let req = actos::ReportViewsRequest {
        impressions: vec!["c_1".to_string(), "c_2".to_string()],
        opens: vec!["c_1".to_string()],
    };
    client.views().report(&req).await.unwrap();
    client.views().report_impressions(&["c_3"]).await.unwrap();
    client.views().report_opens(&["c_4"]).await.unwrap();
}

struct UpdateMultipartMatcher {
    expected_payload: serde_json::Value,
    expected_file_marker: &'static str,
}

impl Match for UpdateMultipartMatcher {
    fn matches(&self, request: &Request) -> bool {
        let is_multipart = request
            .headers
            .get(wiremock::http::HeaderName::from_static("content-type"))
            .and_then(|value| value.to_str().ok())
            .is_some_and(|value| value.starts_with("multipart/form-data"));
        if !is_multipart {
            return false;
        }
        let body = String::from_utf8_lossy(&request.body);
        if !body.contains("name=\"payload\"")
            || !body.contains("name=\"files\"")
            || !body.contains(self.expected_file_marker)
        {
            return false;
        }
        let Some(start) = body.find("name=\"payload\"") else {
            return false;
        };
        let after = &body[start..];
        let Some(header_end) = after.find("\r\n\r\n") else {
            return false;
        };
        let payload_start = header_end + 4;
        let rest = &after[payload_start..];
        let payload_end = rest.find("\r\n--").unwrap_or(rest.len());
        let Ok(actual) = serde_json::from_str::<serde_json::Value>(&rest[..payload_end]) else {
            return false;
        };
        actual == self.expected_payload
    }
}

#[tokio::test]
async fn test_update_post_remove_attachment_ids_json() {
    let server = MockServer::start().await;

    Mock::given(method("PATCH"))
        .and(path("/posts/c_att_rm"))
        .and(body_json(serde_json::json!({
            "remove_attachment_ids": ["f_1", "f_2"]
        })))
        .respond_with(
            ResponseTemplate::new(200).set_body_json(mock_post("c_att_rm", "Title", "Body")),
        )
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder()
        .base_url(server.uri())
        .api_key("tok_123")
        .build()
        .unwrap();

    let updated = client
        .posts()
        .update("c_att_rm")
        .remove_attachment_ids(["f_1", "f_2"])
        .send()
        .await
        .unwrap();
    assert_eq!(updated.id, "c_att_rm");
}

#[tokio::test]
async fn test_update_post_add_and_replace_attachments_multipart() {
    let server = MockServer::start().await;

    // 1. Add only: payload must be `{}`
    Mock::given(method("PATCH"))
        .and(path("/posts/c_att_add"))
        .and(UpdateMultipartMatcher {
            expected_payload: serde_json::json!({}),
            expected_file_marker: "new image bytes",
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_att_add",
            "Title",
            "Body",
        )))
        .expect(1)
        .mount(&server)
        .await;

    // 2. Replace + edit title
    Mock::given(method("PATCH"))
        .and(path("/posts/c_att_rep"))
        .and(UpdateMultipartMatcher {
            expected_payload: serde_json::json!({
                "title": "New Title",
                "remove_attachment_ids": ["f_old"]
            }),
            expected_file_marker: "replacement image bytes",
        })
        .respond_with(ResponseTemplate::new(200).set_body_json(mock_post(
            "c_att_rep",
            "New Title",
            "Body",
        )))
        .expect(1)
        .mount(&server)
        .await;

    let client = Actos::builder()
        .base_url(server.uri())
        .api_key("tok_123")
        .build()
        .unwrap();

    let added = client
        .posts()
        .update("c_att_add")
        .attach(b"new image bytes".to_vec())
        .send()
        .await
        .unwrap();
    assert_eq!(added.id, "c_att_add");

    let replaced = client
        .posts()
        .update("c_att_rep")
        .title("New Title")
        .remove_attachment_ids(["f_old"])
        .files([b"replacement image bytes".to_vec()])
        .send()
        .await
        .unwrap();
    assert_eq!(replaced.id, "c_att_rep");
    assert_eq!(replaced.title.as_deref(), Some("New Title"));
}
