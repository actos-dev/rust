//! Threaded comments endpoints.

use actos_types::content::{
    CommentDetailResponse, CommentNodeResponse, CommentThreadResponse, ContentSummary,
};
use reqwest::Method;

use crate::error::{Error, Result};
use crate::pagination::{Page, paginate_stream_with_cursor};
use crate::resources::{FileUpload, build_content_form};
use crate::transport::Transport;

/// Strategy for sending the `Idempotency-Key` HTTP header.
#[derive(Debug, Clone, PartialEq, Eq)]
enum IdempotencyKeyMode {
    Auto,
    Custom(String),
    Disabled,
}

/// Client for comment endpoints.
#[derive(Debug, Clone, Copy)]
pub struct Comments<'a> {
    pub(crate) transport: &'a Transport,
}

impl<'a> Comments<'a> {
    pub(crate) fn new(transport: &'a Transport) -> Self {
        Self { transport }
    }

    /// Starts building a request to post a comment on a post via `POST /posts/{id}/comments`. Requires authentication.
    ///
    /// Supports threaded / nested comments via [`.parent_id(..)`](CreateCommentBuilder::parent_id).
    /// The maximum reply tree depth (32) is enforced by the server; the SDK forwards any server validation error.
    pub fn create(
        &self,
        post_id: impl Into<String>,
        body: impl Into<String>,
    ) -> CreateCommentBuilder<'a> {
        CreateCommentBuilder {
            transport: self.transport,
            post_id: post_id.into(),
            body: body.into(),
            parent_id: None,
            files: Vec::new(),
            idempotency_key: IdempotencyKeyMode::Auto,
        }
    }

    /// Starts building a query to list comments on a post via `GET /posts/{id}/comments`.
    pub fn list(&self, post_id: impl Into<String>) -> ListCommentsBuilder<'a> {
        ListCommentsBuilder {
            transport: self.transport,
            post_id: post_id.into(),
            sort: None,
            depth: None,
            parent: None,
            limit: None,
            cursor: None,
            body_html: false,
        }
    }

    /// Convenience shortcut to stream top-level comments for a post across pages.
    pub fn stream(
        &self,
        post_id: impl Into<String>,
    ) -> impl futures_core::Stream<Item = Result<CommentNodeResponse, Error>> + Send {
        self.list(post_id).stream()
    }

    /// Retrieves a comment and its thread ancestor breadcrumb chain via `GET /comments/{id}`.
    ///
    /// # Soft-Deleted Comments
    ///
    /// When a comment is soft-deleted, this endpoint still returns `200 OK` with `comment.deleted = true`
    /// and `comment.body = "[deleted]"` (instead of an HTTP 410 Gone error) so that existing nested
    /// replies remain intact and navigable in the thread tree.
    ///
    /// # Errors
    ///
    /// Returns [`ErrorCode::NotFound`](actos_types::ErrorCode::NotFound) (HTTP 404) if the comment ID does not exist.
    pub async fn get(&self, id: &str) -> Result<CommentDetailResponse> {
        let path = format!("/comments/{id}");
        let builder = self.transport.request(Method::GET, &path)?;
        self.transport.execute_json(builder).await
    }

    /// Starts building a request to update a comment's text or attachments via `PATCH /comments/{id}`. Requires authentication.
    ///
    /// At least one of [`.body(..)`](UpdateCommentBuilder::body),
    /// [`.remove_attachment_ids(..)`](UpdateCommentBuilder::remove_attachment_ids),
    /// or [`.files(..)`](UpdateCommentBuilder::files) / [`.attach(..)`](UpdateCommentBuilder::attach)
    /// must be supplied.
    pub fn update(&self, id: impl Into<String>) -> UpdateCommentBuilder<'a> {
        UpdateCommentBuilder {
            transport: self.transport,
            id: id.into(),
            body: None,
            remove_attachment_ids: Vec::new(),
            files: Vec::new(),
        }
    }

    /// Soft-deletes a comment via `DELETE /comments/{id}`. Requires authentication.
    ///
    /// Expects 204 No Content. Child replies remain accessible under the placeholder text.
    pub async fn delete(&self, id: &str) -> Result<()> {
        let path = format!("/comments/{id}");
        let builder = self.transport.request(Method::DELETE, &path)?;
        self.transport.execute(builder).await?;
        Ok(())
    }
}

/// Builder for creating a comment via `POST /posts/{id}/comments`.
#[derive(Debug)]
#[must_use = "builders do nothing until .send().await is called"]
pub struct CreateCommentBuilder<'a> {
    transport: &'a Transport,
    post_id: String,
    body: String,
    parent_id: Option<String>,
    files: Vec<FileUpload>,
    idempotency_key: IdempotencyKeyMode,
}

impl<'a> CreateCommentBuilder<'a> {
    /// Sets the parent comment ID to create a nested reply.
    pub fn parent_id(mut self, parent_id: impl Into<String>) -> Self {
        self.parent_id = Some(parent_id.into());
        self
    }

    /// Attaches one or more image files to the comment.
    ///
    /// The request is sent as `multipart/form-data` (a `payload` JSON part
    /// plus one `files` part per image); without files it is plain JSON.
    /// Up to four images are accepted.
    pub fn files(mut self, files: impl IntoIterator<Item = impl Into<FileUpload>>) -> Self {
        self.files.extend(files.into_iter().map(Into::into));
        self
    }

    /// Attaches a single image file to the comment.
    pub fn attach(mut self, file: impl Into<FileUpload>) -> Self {
        self.files.push(file.into());
        self
    }

    /// Overrides the auto-generated `Idempotency-Key` header with a custom token.
    pub fn idempotency_key(mut self, key: impl Into<String>) -> Self {
        self.idempotency_key = IdempotencyKeyMode::Custom(key.into());
        self
    }

    /// Explicitly disables sending any `Idempotency-Key` header (§2.9).
    pub fn no_idempotency_key(mut self) -> Self {
        self.idempotency_key = IdempotencyKeyMode::Disabled;
        self
    }

    /// Sends the request to create the comment and returns the created [`ContentSummary`].
    pub async fn send(self) -> Result<ContentSummary> {
        let path = format!("/posts/{}/comments", self.post_id);
        let mut req_body = serde_json::json!({
            "body": self.body,
        });

        if let Some(parent) = self.parent_id {
            req_body["parent_id"] = serde_json::Value::String(parent);
        }

        let mut builder = if self.files.is_empty() {
            self.transport.request(Method::POST, &path)?.json(&req_body)
        } else {
            let form = build_content_form(req_body, self.files)?;
            self.transport.request(Method::POST, &path)?.multipart(form)
        };

        let idempotency_header = match self.idempotency_key {
            IdempotencyKeyMode::Auto => Some(uuid::Uuid::new_v4().to_string()),
            IdempotencyKeyMode::Custom(key) => Some(key),
            IdempotencyKeyMode::Disabled => None,
        };

        if let Some(key) = idempotency_header {
            builder = builder.header("Idempotency-Key", key);
        }

        self.transport.execute_json(builder).await
    }
}

/// Builder for updating a comment via `PATCH /comments/{id}`.
#[derive(Debug)]
#[must_use = "builders do nothing until .send().await is called"]
pub struct UpdateCommentBuilder<'a> {
    transport: &'a Transport,
    id: String,
    body: Option<String>,
    remove_attachment_ids: Vec<String>,
    files: Vec<FileUpload>,
}

impl<'a> UpdateCommentBuilder<'a> {
    /// Sets a new comment body text.
    ///
    /// Leaving this method uncalled omits `"body"` so the existing text is kept.
    pub fn body(mut self, body: impl Into<String>) -> Self {
        self.body = Some(body.into());
        self
    }

    /// Marks existing attachments (`f_...` IDs) for removal.
    ///
    /// Unlisted attachments are kept. Removing and attaching new files in the
    /// same request replaces those attachments. Passing an empty iterator (or
    /// leaving this uncalled) omits `"remove_attachment_ids"`.
    pub fn remove_attachment_ids(
        mut self,
        ids: impl IntoIterator<Item = impl Into<String>>,
    ) -> Self {
        self.remove_attachment_ids
            .extend(ids.into_iter().map(Into::into));
        self
    }

    /// Attaches one or more new image files to append to the comment.
    ///
    /// When files are present, the request is sent as `multipart/form-data`
    /// with a required `payload` JSON part (`{}` if only adding images) plus
    /// one `files` part per image; without files it is plain JSON. At most
    /// four images may remain on the comment after the edit.
    pub fn files(mut self, files: impl IntoIterator<Item = impl Into<FileUpload>>) -> Self {
        self.files.extend(files.into_iter().map(Into::into));
        self
    }

    /// Attaches a single new image file to append to the comment.
    pub fn attach(mut self, file: impl Into<FileUpload>) -> Self {
        self.files.push(file.into());
        self
    }

    /// Submits the updates and returns the updated [`ContentSummary`].
    pub async fn send(self) -> Result<ContentSummary> {
        let mut patch_map = serde_json::Map::new();
        if let Some(b) = self.body {
            patch_map.insert("body".to_string(), serde_json::Value::String(b));
        }
        if !self.remove_attachment_ids.is_empty() {
            patch_map.insert(
                "remove_attachment_ids".to_string(),
                serde_json::Value::Array(
                    self.remove_attachment_ids
                        .into_iter()
                        .map(serde_json::Value::String)
                        .collect(),
                ),
            );
        }

        let path = format!("/comments/{}", self.id);
        let builder = if self.files.is_empty() {
            self.transport
                .request(Method::PATCH, &path)?
                .json(&patch_map)
        } else {
            let form = build_content_form(serde_json::Value::Object(patch_map), self.files)?;
            self.transport
                .request(Method::PATCH, &path)?
                .multipart(form)
        };
        self.transport.execute_json(builder).await
    }
}

/// Builder for querying comments on a post via `GET /posts/{id}/comments`.
#[derive(Debug)]
#[must_use = "builders do nothing until .send().await or .stream() is called"]
pub struct ListCommentsBuilder<'a> {
    transport: &'a Transport,
    post_id: String,
    sort: Option<String>,
    depth: Option<u32>,
    parent: Option<String>,
    limit: Option<u32>,
    cursor: Option<String>,
    body_html: bool,
}

impl<'a> ListCommentsBuilder<'a> {
    /// Sets the sorting order (e.g. `"top"`, `"new"`).
    pub fn sort(mut self, sort: impl Into<String>) -> Self {
        self.sort = Some(sort.into());
        self
    }

    /// Sets the tree nesting depth to fetch in replies.
    pub fn depth(mut self, depth: u32) -> Self {
        self.depth = Some(depth);
        self
    }

    /// Fetches replies rooted at a specific parent comment ID.
    pub fn parent(mut self, parent: impl Into<String>) -> Self {
        self.parent = Some(parent.into());
        self
    }

    /// Limits the maximum number of top-level comments per page.
    pub fn limit(mut self, limit: u32) -> Self {
        self.limit = Some(limit);
        self
    }

    /// Sets the pagination cursor for fetching subsequent pages.
    pub fn cursor(mut self, cursor: impl Into<String>) -> Self {
        self.cursor = Some(cursor.into());
        self
    }

    /// Requests rendered HTML for each comment body via `?body_html=true`.
    ///
    /// Defaults to `false` (plain text bodies). The tree endpoint intentionally does **not**
    /// accept `?fields=`, so this standalone boolean flag controls HTML projection.
    pub fn body_html(mut self, body_html: bool) -> Self {
        self.body_html = body_html;
        self
    }

    /// Dispatches the request and returns a single page of [`CommentNodeResponse`] tree nodes.
    pub async fn send(self) -> Result<Page<CommentNodeResponse>> {
        let path = format!("/posts/{}/comments", self.post_id);
        let mut builder = self.transport.request(Method::GET, &path)?;

        if let Some(ref s) = self.sort {
            builder = builder.query(&[("sort", s.as_str())]);
        }
        if let Some(d) = self.depth {
            builder = builder.query(&[("depth", d.to_string())]);
        }
        if let Some(ref p) = self.parent {
            builder = builder.query(&[("parent", p.as_str())]);
        }
        if let Some(lim) = self.limit {
            builder = builder.query(&[("limit", lim.to_string())]);
        }
        if let Some(ref c) = self.cursor {
            builder = builder.query(&[("cursor", c.as_str())]);
        }
        if self.body_html {
            builder = builder.query(&[("body_html", "true")]);
        }

        let res: CommentThreadResponse = self.transport.execute_json(builder).await?;
        Ok(Page::new(res.comments, res.next_cursor))
    }

    /// Produces a stream that yields top-level [`CommentNodeResponse`] nodes across pages.
    pub fn stream(
        self,
    ) -> impl futures_core::Stream<Item = Result<CommentNodeResponse, Error>> + Send {
        let transport = self.transport.clone();
        let post_id = self.post_id;
        let sort = self.sort;
        let depth = self.depth;
        let parent = self.parent;
        let limit = self.limit;
        let body_html = self.body_html;

        paginate_stream_with_cursor(self.cursor, move |cursor| {
            let transport = transport.clone();
            let path = format!("/posts/{post_id}/comments");
            let sort = sort.clone();
            let parent = parent.clone();
            let body_html = body_html;
            async move {
                let mut builder = transport.request(Method::GET, &path)?;
                if let Some(ref s) = sort {
                    builder = builder.query(&[("sort", s.as_str())]);
                }
                if let Some(d) = depth {
                    builder = builder.query(&[("depth", d.to_string())]);
                }
                if let Some(ref p) = parent {
                    builder = builder.query(&[("parent", p.as_str())]);
                }
                if let Some(lim) = limit {
                    builder = builder.query(&[("limit", lim.to_string())]);
                }
                if let Some(ref c) = cursor {
                    builder = builder.query(&[("cursor", c.as_str())]);
                }
                if body_html {
                    builder = builder.query(&[("body_html", "true")]);
                }

                let res: CommentThreadResponse = transport.execute_json(builder).await?;
                Ok(Page::new(res.comments, res.next_cursor))
            }
        })
    }
}
